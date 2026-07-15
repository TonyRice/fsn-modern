//! Turns filesystem scan results into a 3D scene: platform, file blocks, child
//! directory platforms, and walkways.

use std::path::PathBuf;

use bevy::picking::events::{Click, Pointer};
use bevy::prelude::*;
use fsn_core::{DirNode, Scanner};
use fsn_layout::{layout, LayoutParams, LayoutResult, Vec3 as LVec3};

use crate::camera::OrbitCam;
use crate::themes::{category_index, ThemeData, Themes, CATEGORY_COUNT};
use crate::ui::SearchDirty;

/// Cap on how many file blocks are spawned for one directory. Beyond this we
/// stop (and log the drop) so a directory with 100k files can't spawn 100k
/// entities. Refined into proper LOD/aggregation later if needed.
const MAX_VISIBLE_BLOCKS: usize = 4000;

/// Only draw per-file name labels when a directory has at most this many files;
/// beyond it the labels would overlap into unreadable soup (use hover instead).
const LABEL_FILE_LIMIT: usize = 48;

/// A world-anchored text label, projected to the screen and drawn by the egui
/// overlay. `y_offset` lifts the label above the entity it names.
#[derive(Component)]
pub struct WorldLabel {
    pub text: String,
    pub y_offset: f32,
    /// Directory labels are drawn a touch larger/brighter than file labels.
    pub is_dir: bool,
}

/// Bevy resource wrapping the background [`Scanner`] worker.
#[derive(Resource)]
pub struct ScanBridge(pub Scanner);

/// The most recently scanned directory, cached so a theme change can rebuild
/// the scene instantly without touching the filesystem again.
#[derive(Resource, Default)]
pub struct CurrentScene {
    pub node: Option<DirNode>,
}

/// Set when the scene needs rebuilding (new scan arrived, or theme changed).
#[derive(Resource, Default)]
pub struct SceneDirty(pub bool);

/// Marks the ground plane so its color can track the active theme.
#[derive(Component)]
pub struct GroundPlane;

/// Unit meshes shared by every platform/block/walkway. Each instance is sized
/// via its `Transform` scale, so the whole scene needs only two meshes no
/// matter how many files a directory holds.
#[derive(Resource)]
pub struct SceneMeshes {
    /// Unit cube (1×1×1) for file blocks and walkways.
    pub cube: Handle<Mesh>,
    /// Unit cylinder (radius 1, height 1) for platforms.
    pub cylinder: Handle<Mesh>,
}

impl SceneMeshes {
    pub fn new(meshes: &mut Assets<Mesh>) -> Self {
        Self {
            cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
            cylinder: meshes.add(Cylinder::new(1.0, 1.0)),
        }
    }
}

/// Which directory is currently displayed, and the generation tag of the scan
/// we're waiting for. Results with a stale generation are ignored.
#[derive(Resource)]
pub struct Nav {
    pub current: PathBuf,
    pub generation: u64,
}

/// Layout tuning, held as a resource so it can be tweaked at runtime later.
#[derive(Resource, Default)]
pub struct LayoutConfig(pub LayoutParams);

/// Stack of directories visited, so "up"/"back" navigation can unwind.
#[derive(Resource, Default)]
pub struct NavHistory {
    pub stack: Vec<PathBuf>,
}

/// Tags every entity belonging to the currently rendered directory, so we can
/// clear the scene wholesale when navigating.
#[derive(Component)]
pub struct SceneEntity;

/// Marks the current directory's platform.
#[derive(Component)]
pub struct PlatformOf;

/// A child directory platform — the click-to-navigate target.
#[derive(Component)]
pub struct SubdirOf(pub PathBuf);

/// Per-block file metadata, used by search (name match) and hover (tooltip).
#[derive(Component)]
pub struct FileInfo {
    pub name: String,
    pub name_lower: String,
    pub size: u64,
    pub modified: Option<std::time::SystemTime>,
    pub category: usize,
}

/// Shared block materials for the active theme: one opaque material per file
/// category, plus a single "dimmed" material search swaps non-matching blocks
/// to. Rebuilt whenever the scene is (new scan or theme change).
#[derive(Resource, Default)]
pub struct SceneMaterials {
    pub category: Vec<Handle<StandardMaterial>>,
    pub dim: Handle<StandardMaterial>,
}

fn to_vec3(v: LVec3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// Drain finished scans matching the current navigation generation, caching the
/// result and flagging the scene for rebuild. Cheap when idle.
pub fn intake_scans(
    bridge: Res<ScanBridge>,
    nav: Res<Nav>,
    cfg: Res<LayoutConfig>,
    mut current: ResMut<CurrentScene>,
    mut dirty: ResMut<SceneDirty>,
    mut orbit: ResMut<OrbitCam>,
) {
    for result in bridge.0.poll() {
        if result.generation != nav.generation {
            continue; // stale — user navigated away before this finished
        }
        match result.result {
            Ok(node) => {
                // Frame the camera to the new directory's platform size, so a
                // huge directory (large platform) isn't viewed from inside it.
                let radius = fsn_layout::platform_radius(node.children.len(), &cfg.0);
                orbit.target_radius = (radius * 1.9).clamp(18.0, 400.0);
                current.node = Some(node);
                dirty.0 = true;
            }
            Err(err) => warn!("scan of {} failed: {}", result.path.display(), err),
        }
    }
}

/// Rebuild the scene when a new scan arrives or the theme changes. This is the
/// single place scene entities are spawned, so scans and theme switches share
/// one code path.
#[allow(clippy::too_many_arguments)]
pub fn rebuild_scene(
    mut commands: Commands,
    mut dirty: ResMut<SceneDirty>,
    themes: Res<Themes>,
    current: Res<CurrentScene>,
    cfg: Res<LayoutConfig>,
    shared: Res<SceneMeshes>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut scene_mats: ResMut<SceneMaterials>,
    mut search_dirty: ResMut<SearchDirty>,
    existing: Query<Entity, With<SceneEntity>>,
) {
    if !dirty.0 && !themes.is_changed() {
        return;
    }
    dirty.0 = false;

    let Some(node) = &current.node else {
        return;
    };

    for e in &existing {
        commands.entity(e).despawn();
    }

    let plan = layout(node, &cfg.0);
    build_scene(
        &mut commands,
        &shared,
        &mut materials,
        &mut scene_mats,
        node,
        &plan,
        themes.current(),
    );

    // New blocks were spawned with their category material; re-apply any active
    // search filter to them.
    search_dirty.0 = true;
}

/// Spawn the scene for one laid-out directory, colored by `theme`.
///
/// Efficiency: every mesh is one of two shared unit meshes sized via its
/// `Transform` scale, and there are only a handful of shared materials (one per
/// file category plus platform/subdir/walkway). So asset count is O(1) in the
/// number of files, and entity count is capped by [`MAX_VISIBLE_BLOCKS`].
#[allow(clippy::too_many_arguments)]
fn build_scene(
    commands: &mut Commands,
    shared: &SceneMeshes,
    materials: &mut Assets<StandardMaterial>,
    scene_mats: &mut SceneMaterials,
    node: &DirNode,
    plan: &LayoutResult,
    theme: &ThemeData,
) {
    // --- Shared materials (one set for the whole directory) ---
    let platform_mat = materials.add(theme.material(theme.platform_color()));
    let subdir_mat = materials.add(theme.material(theme.subdir_color()));
    let walkway_mat = materials.add(theme.material(theme.walkway_color()));
    let category_mats: Vec<Handle<StandardMaterial>> = theme
        .category_colors()
        .into_iter()
        .map(|c| materials.add(theme.material(c)))
        .collect();
    debug_assert_eq!(category_mats.len(), CATEGORY_COUNT);

    // A single muted material search swaps non-matching blocks to.
    let dim_mat = materials.add(theme.material(theme.dim_color()));
    scene_mats.category = category_mats.clone();
    scene_mats.dim = dim_mat;

    // --- Parent platform (unit cylinder scaled to radius × thickness) ---
    commands.spawn((
        Mesh3d(shared.cylinder.clone()),
        MeshMaterial3d(platform_mat),
        Transform::from_translation(to_vec3(plan.platform_center)).with_scale(Vec3::new(
            plan.platform_radius,
            plan.platform_thickness,
            plan.platform_radius,
        )),
        SceneEntity,
        PlatformOf,
    ));

    // --- File blocks (capped) ---
    let total = plan.blocks.len();
    let shown = total.min(MAX_VISIBLE_BLOCKS);
    let label_files = shown <= LABEL_FILE_LIMIT;
    for (file, place) in node.files().zip(plan.blocks.iter()).take(shown) {
        let category = category_index(file.ext.as_deref());
        let mat = category_mats[category].clone();
        // `place.position` sits on the platform top; raise the unit cube so its
        // base rests there (the cube is centered on its origin), and scale it.
        let pos = to_vec3(place.position) + Vec3::new(0.0, place.height * 0.5, 0.0);
        let mut block = commands.spawn((
            Mesh3d(shared.cube.clone()),
            MeshMaterial3d(mat),
            Transform::from_translation(pos).with_scale(Vec3::new(
                place.footprint,
                place.height,
                place.footprint,
            )),
            SceneEntity,
            FileInfo {
                name: file.name.clone(),
                name_lower: file.name.to_lowercase(),
                size: file.size,
                modified: file.modified,
                category,
            },
        ));
        if label_files {
            block.insert(WorldLabel {
                text: file.name.clone(),
                y_offset: place.height * 0.5 + 0.5,
                is_dir: false,
            });
        }
    }
    if total > shown {
        warn!(
            "directory has {} files; showing first {} (LOD cap)",
            total, shown
        );
    }

    // --- Child directory platforms + walkways ---
    for (dir, place) in node.dirs().zip(plan.subdirs.iter()) {
        commands
            .spawn((
                Mesh3d(shared.cylinder.clone()),
                MeshMaterial3d(subdir_mat.clone()),
                Transform::from_translation(to_vec3(place.center)).with_scale(Vec3::new(
                    place.radius,
                    plan.platform_thickness,
                    place.radius,
                )),
                SceneEntity,
                SubdirOf(dir.path.clone()),
                WorldLabel {
                    text: dir.name.clone(),
                    y_offset: plan.platform_thickness * 0.5 + 1.2,
                    is_dir: true,
                },
            ))
            .observe(navigate_into_subdir);

        spawn_walkway(
            commands,
            shared,
            walkway_mat.clone(),
            to_vec3(plan.platform_center),
            to_vec3(place.center),
            plan.platform_radius,
            place.radius,
            plan.platform_thickness,
        );
    }
}

/// Cycle themes with the `T` key, and apply the active theme's environment
/// (background, ambient, sun, ground) whenever it changes.
pub fn theme_input(keys: Res<ButtonInput<KeyCode>>, mut themes: ResMut<Themes>) {
    if keys.just_pressed(KeyCode::KeyT) {
        themes.cycle();
        info!("theme -> {}", themes.current().name);
    }
}

/// Push the active theme into the world environment (not the scene meshes —
/// those are handled by [`rebuild_scene`], which also reacts to theme changes).
pub fn apply_theme_env(
    themes: Res<Themes>,
    mut clear: ResMut<ClearColor>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut ambient: Query<&mut AmbientLight>,
    mut sun: Query<&mut DirectionalLight>,
    ground: Query<&MeshMaterial3d<StandardMaterial>, With<GroundPlane>>,
) {
    if !themes.is_changed() {
        return;
    }
    let t = themes.current();
    clear.0 = t.clear_color();
    for mut a in &mut ambient {
        a.color = t.ambient_color();
        a.brightness = t.ambient_brightness;
    }
    for mut s in &mut sun {
        s.illuminance = t.sun_illuminance;
    }
    for handle in &ground {
        if let Some(mut mat) = materials.get_mut(&handle.0) {
            mat.base_color = t.ground_color();
        }
    }
}

/// Observer: clicking a child platform navigates into that directory.
///
/// Pushes the current directory onto the history stack, bumps the scan
/// generation (invalidating any in-flight scan), starts the camera fly-in from
/// the clicked platform's position, and requests the new directory's contents.
pub fn navigate_into_subdir(
    click: On<Pointer<Click>>,
    subdirs: Query<(&SubdirOf, &Transform)>,
    mut nav: ResMut<Nav>,
    mut history: ResMut<NavHistory>,
    mut orbit: ResMut<OrbitCam>,
    bridge: Res<ScanBridge>,
) {
    let Ok((subdir, tf)) = subdirs.get(click.event().entity) else {
        return;
    };
    enter_dir(
        &mut nav,
        &mut history,
        &mut orbit,
        &bridge,
        subdir.0.clone(),
        tf.translation,
    );
}

/// Shared "enter a child directory" transition, used by both the click observer
/// and the headless auto-navigation verification hook.
pub fn enter_dir(
    nav: &mut Nav,
    history: &mut NavHistory,
    orbit: &mut OrbitCam,
    bridge: &ScanBridge,
    dest: PathBuf,
    from_pos: Vec3,
) {
    history.stack.push(nav.current.clone());
    nav.current = dest.clone();
    nav.generation += 1;
    orbit.fly_from(from_pos);
    bridge.0.request(dest, nav.generation);
    info!("navigating into {}", nav.current.display());
}

/// Headless verification hook: after `trigger` frames, navigate into the first
/// available child directory exactly as a click would. Enabled by the
/// `FSN_AUTONAV` env var (its value overrides the trigger frame).
#[derive(Resource)]
pub struct AutoNav {
    frame: u32,
    trigger: u32,
    done: bool,
}

impl AutoNav {
    pub fn from_env() -> Option<Self> {
        std::env::var("FSN_AUTONAV").ok().map(|v| Self {
            frame: 0,
            trigger: v.parse().unwrap_or(45),
            done: false,
        })
    }
}

pub fn autonav_system(
    mut plan: ResMut<AutoNav>,
    subdirs: Query<(&SubdirOf, &Transform)>,
    mut nav: ResMut<Nav>,
    mut history: ResMut<NavHistory>,
    mut orbit: ResMut<OrbitCam>,
    bridge: Res<ScanBridge>,
) {
    if plan.done {
        return;
    }
    plan.frame += 1;
    if plan.frame < plan.trigger {
        return;
    }
    if let Some((subdir, tf)) = subdirs.iter().next() {
        let (dest, from) = (subdir.0.clone(), tf.translation);
        enter_dir(&mut nav, &mut history, &mut orbit, &bridge, dest, from);
        plan.done = true;
    }
}

/// Backspace navigates up: unwind the history stack, falling back to the
/// filesystem parent directory.
pub fn key_nav(
    keys: Res<ButtonInput<KeyCode>>,
    mut nav: ResMut<Nav>,
    mut history: ResMut<NavHistory>,
    mut orbit: ResMut<OrbitCam>,
    bridge: Res<ScanBridge>,
) {
    if !keys.just_pressed(KeyCode::Backspace) {
        return;
    }
    let dest = history
        .stack
        .pop()
        .or_else(|| nav.current.parent().map(|p| p.to_path_buf()));
    if let Some(dest) = dest {
        if dest != nav.current {
            nav.current = dest.clone();
            nav.generation += 1;
            orbit.fly_out();
            bridge.0.request(dest, nav.generation);
            info!("navigating up to {}", nav.current.display());
        }
    }
}

/// A thin slab bridging the gap between two platform rims, built from the
/// shared unit cube scaled to the gap length.
#[allow(clippy::too_many_arguments)]
fn spawn_walkway(
    commands: &mut Commands,
    shared: &SceneMeshes,
    material: Handle<StandardMaterial>,
    from: Vec3,
    to: Vec3,
    from_radius: f32,
    to_radius: f32,
    thickness: f32,
) {
    let delta = to - from;
    let dist = delta.length();
    let span = (dist - from_radius - to_radius).max(0.1);
    // Midpoint of the rim-to-rim gap.
    let dir = delta.normalize_or_zero();
    let start = from + dir * from_radius;
    let mid = start + dir * (span * 0.5);
    let mid = Vec3::new(mid.x, from.y + thickness * 0.5, mid.z);

    // Cube long axis is +X; rotate it to face the child in the XZ plane.
    let angle = (-delta.z).atan2(delta.x);
    commands.spawn((
        Mesh3d(shared.cube.clone()),
        MeshMaterial3d(material),
        Transform {
            translation: mid,
            rotation: Quat::from_rotation_y(angle),
            scale: Vec3::new(span, thickness * 0.4, 0.8),
        },
        SceneEntity,
    ));
}
