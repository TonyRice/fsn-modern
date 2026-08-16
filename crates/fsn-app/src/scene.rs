//! Turns a scanned filesystem subtree into the classic fsn "TreeV" scene: a
//! tidy tree of rectangular directory pedestals receding into the distance,
//! each bearing a grid of file blocks, joined parent-to-child by glowing branch
//! connectors. Clicking any directory pedestal re-roots the view there.

use std::path::PathBuf;

use bevy::picking::events::{Click, Pointer};
use bevy::prelude::*;
use fsn_core::{FsTree, Scanner};
use fsn_layout::{layout_tree, PlacedNode, TreeLayout, TreeParams, Vec3 as LVec3};

use crate::camera::OrbitCam;
use crate::themes::{category_index, ThemeData, Themes, CATEGORY_COUNT};
use crate::ui::SearchDirty;

/// How many levels below the root a re-root scan descends. Kept shallow so the
/// tree reads as a navigable corridor rather than an unreadable thicket — the
/// user drills deeper by clicking a pedestal to re-root there (as fsn does).
pub const SCAN_MAX_DEPTH: usize = 4;
/// Hard cap on directories walked per scan (breadth-first, so shallow levels
/// fill first). Bounds both scan time and how wide the tree can fan.
pub const SCAN_DIR_BUDGET: usize = 64;

/// Cap on total file blocks spawned across the whole tree. Beyond this we stop
/// spawning blocks (pedestals still render) so a giant tree can't melt the GPU.
const MAX_TOTAL_BLOCKS: usize = 6000;

/// Only draw per-file name labels when the whole scene has at most this many
/// blocks; past it the labels overlap into unreadable soup (use hover instead).
const LABEL_BLOCK_LIMIT: usize = 60;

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

/// The most recently scanned subtree and its computed layout, cached so a theme
/// change can rebuild the scene instantly without re-scanning or re-laying-out.
#[derive(Resource, Default)]
pub struct CurrentScene {
    pub tree: Option<FsTree>,
    pub layout: Option<TreeLayout>,
}

/// Set when the scene needs rebuilding (new scan arrived, or theme changed).
#[derive(Resource, Default)]
pub struct SceneDirty(pub bool);

/// Axis-aligned bounds of the current tree, for the floor grid and camera.
#[derive(Resource, Default)]
pub struct SceneBounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl SceneBounds {
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }
}

/// Marks the ground plane so its color can track the active theme.
#[derive(Component)]
pub struct GroundPlane;

/// Unit meshes shared by every pedestal/block/connector. Each instance is sized
/// via its `Transform` scale, so the whole scene needs only one mesh no matter
/// how many files a tree holds.
#[derive(Resource)]
pub struct SceneMeshes {
    /// Unit cube (1×1×1) for pedestals, file blocks, and connectors.
    pub cube: Handle<Mesh>,
}

impl SceneMeshes {
    pub fn new(meshes: &mut Assets<Mesh>) -> Self {
        Self {
            cube: meshes.add(Cuboid::new(1.0, 1.0, 1.0)),
        }
    }
}

/// Which directory is currently rooted, and the generation tag of the scan
/// we're waiting for. Results with a stale generation are ignored.
#[derive(Resource)]
pub struct Nav {
    pub current: PathBuf,
    pub generation: u64,
}

/// Layout tuning, held as a resource so it can be tweaked at runtime later.
#[derive(Resource, Default)]
pub struct LayoutConfig(pub TreeParams);

/// Stack of directories visited, so "up"/"back" navigation can unwind.
#[derive(Resource, Default)]
pub struct NavHistory {
    pub stack: Vec<PathBuf>,
}

/// Tags every entity belonging to the currently rendered tree, so we can clear
/// the scene wholesale when navigating or re-theming.
#[derive(Component)]
pub struct SceneEntity;

/// A directory pedestal — the click-to-re-root target. Carries its own path.
#[derive(Component)]
pub struct DirPedestal(pub PathBuf);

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
    /// One material per age bucket (see [`crate::themes::age_colors`]).
    pub age: Vec<Handle<StandardMaterial>>,
    pub dim: Handle<StandardMaterial>,
}

fn to_vec3(v: LVec3) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

/// Request a subtree scan with the standard TreeV bounds.
pub fn request_tree(bridge: &ScanBridge, path: PathBuf, generation: u64) {
    bridge
        .0
        .request(path, generation, SCAN_MAX_DEPTH, SCAN_DIR_BUDGET);
}

/// Drain finished scans matching the current navigation generation. Lays the
/// subtree out, caches tree+layout, updates bounds, frames the camera, and
/// flags the scene for rebuild. Cheap when idle.
pub fn intake_scans(
    bridge: Res<ScanBridge>,
    nav: Res<Nav>,
    cfg: Res<LayoutConfig>,
    mut current: ResMut<CurrentScene>,
    mut bounds: ResMut<SceneBounds>,
    mut dirty: ResMut<SceneDirty>,
    mut orbit: ResMut<OrbitCam>,
) {
    for result in bridge.0.poll() {
        if result.generation != nav.generation {
            continue; // stale — user navigated away before this finished
        }
        match result.result {
            Ok(tree) => {
                let layout = layout_tree(&tree, &cfg.0);
                bounds.min = to_vec3(layout.min);
                bounds.max = to_vec3(layout.max);
                frame_camera(&mut orbit, &bounds);
                current.tree = Some(tree);
                current.layout = Some(layout);
                dirty.0 = true;
            }
            Err(err) => warn!("scan of {} failed: {}", result.path.display(), err),
        }
    }
}

/// Aim the orbit camera down the +Z corridor and pull back far enough to frame
/// the whole tree — the low, receding view from the film.
fn frame_camera(orbit: &mut OrbitCam, bounds: &SceneBounds) {
    let size = bounds.max - bounds.min;
    let center = bounds.center();
    // Fit the wider of breadth (X) and depth (Z) in view, with a little air.
    let span = size.x.max(size.z).max(1.0);
    orbit.frame_tree(Vec3::new(center.x, 0.0, center.z), (span * 0.62 + 14.0).clamp(22.0, 260.0));
}

/// Rebuild the scene when a new scan arrives or the theme changes. Single place
/// scene entities are spawned, so scans and theme switches share one path.
#[allow(clippy::too_many_arguments)]
pub fn rebuild_scene(
    mut commands: Commands,
    mut dirty: ResMut<SceneDirty>,
    themes: Res<Themes>,
    current: Res<CurrentScene>,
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

    let Some(layout) = &current.layout else {
        return;
    };

    for e in &existing {
        commands.entity(e).despawn();
    }

    build_scene(
        &mut commands,
        &shared,
        &mut materials,
        &mut scene_mats,
        layout,
        themes.current(),
    );

    // New blocks were spawned with their category material; re-apply any active
    // search filter to them.
    search_dirty.0 = true;
}

/// Spawn the whole TreeV scene from a computed [`TreeLayout`], colored by
/// `theme`. Every mesh is the one shared unit cube sized via `Transform` scale,
/// and materials are shared per category, so asset count is O(1) in file count
/// and block count is capped by [`MAX_TOTAL_BLOCKS`].
fn build_scene(
    commands: &mut Commands,
    shared: &SceneMeshes,
    materials: &mut Assets<StandardMaterial>,
    scene_mats: &mut SceneMaterials,
    layout: &TreeLayout,
    theme: &ThemeData,
) {
    // --- Shared materials for the whole tree ---
    let platform_mat = materials.add(theme.material(theme.platform_color()));
    // The root (current directory) pedestal gets a distinct tint so it stands
    // out as "you are here," the way fsn highlights the active node.
    let root_mat = materials.add(theme.material(theme.subdir_color()));
    // A glowing marker pole rises from the root, fsn's "you are here" spotlight
    // (spotlightColor #fffee2). Emissive so it reads as a beam even in PBR.
    let marker_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(1.0, 0.996, 0.886),
        emissive: LinearRgba::rgb(2.2, 2.15, 1.7),
        unlit: theme.unlit,
        ..default()
    });
    // Connectors glow: emissive so they read as bright branch lines even in PBR.
    let glow = theme.walkway_color().to_linear();
    let connector_mat = materials.add(StandardMaterial {
        base_color: theme.walkway_color(),
        emissive: LinearRgba::rgb(glow.red * 6.0, glow.green * 6.0, glow.blue * 6.0),
        unlit: theme.unlit,
        ..default()
    });
    let category_mats: Vec<Handle<StandardMaterial>> = theme
        .category_colors()
        .into_iter()
        .map(|c| materials.add(theme.material(c)))
        .collect();
    debug_assert_eq!(category_mats.len(), CATEGORY_COUNT);
    // Age-bucket materials (authentic fsn colors) live alongside the category
    // ones; the active color mode picks which set the coloring system applies.
    let age_mats: Vec<Handle<StandardMaterial>> = crate::themes::age_colors()
        .into_iter()
        .map(|c| materials.add(theme.material(c)))
        .collect();
    let dim_mat = materials.add(theme.material(theme.dim_color()));
    scene_mats.category = category_mats.clone();
    scene_mats.age = age_mats;
    scene_mats.dim = dim_mat;

    // Total block count decides whether per-file labels stay readable.
    let total_blocks: usize = layout.nodes.iter().map(|n| n.files.len()).sum();
    let label_files = total_blocks <= LABEL_BLOCK_LIMIT;
    let mut blocks_spawned = 0usize;

    for (idx, node) in layout.nodes.iter().enumerate() {
        let ped_mat = if node.parent.is_none() {
            root_mat.clone()
        } else {
            platform_mat.clone()
        };
        spawn_pedestal(commands, shared, ped_mat, node);

        // Marker pole on the current directory (the root of this view).
        if node.parent.is_none() {
            spawn_marker_pole(commands, shared, marker_mat.clone(), node);
        }

        // Connector from this node up to its parent.
        if let Some((from, to)) = layout.connector(idx) {
            spawn_connector(commands, shared, connector_mat.clone(), to_vec3(from), to_vec3(to));
        }

        // File blocks on this pedestal (respecting the global cap).
        for file in &node.files {
            if blocks_spawned >= MAX_TOTAL_BLOCKS {
                break;
            }
            blocks_spawned += 1;
            let category = category_index(file.ext.as_deref());
            let pos = to_vec3(file.position) + Vec3::new(0.0, file.height * 0.5, 0.0);
            let mut block = commands.spawn((
                Mesh3d(shared.cube.clone()),
                MeshMaterial3d(category_mats[category].clone()),
                Transform::from_translation(pos).with_scale(Vec3::new(
                    file.footprint,
                    file.height,
                    file.footprint,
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
                    // Block entity sits at its center; lift to just above its top.
                    text: file.name.clone(),
                    y_offset: file.height * 0.5 + 0.1,
                    is_dir: false,
                });
            }
        }
    }

    if blocks_spawned >= MAX_TOTAL_BLOCKS && total_blocks > blocks_spawned {
        warn!(
            "tree has {} files; showing first {} (LOD cap)",
            total_blocks, blocks_spawned
        );
    }
    info!(
        "built TreeV scene: {} dirs, {} blocks",
        layout.nodes.len(),
        blocks_spawned
    );
}

/// Spawn one rectangular directory pedestal. The root (depth 0) is not a
/// navigation target — everything below it re-roots the view when clicked.
fn spawn_pedestal(
    commands: &mut Commands,
    shared: &SceneMeshes,
    material: Handle<StandardMaterial>,
    node: &PlacedNode,
) {
    let mut ped = commands.spawn((
        Mesh3d(shared.cube.clone()),
        MeshMaterial3d(material),
        Transform::from_translation(to_vec3(node.center)).with_scale(Vec3::new(
            node.half_x * 2.0,
            node.thickness,
            node.half_z * 2.0,
        )),
        SceneEntity,
        WorldLabel {
            // Pedestal entity sits at y=0; lift to just above its top face.
            text: node.name.clone(),
            y_offset: node.thickness * 0.5 + 0.15,
            is_dir: true,
        },
    ));
    if node.parent.is_some() {
        ped.insert(DirPedestal(node.path.clone()))
            .observe(navigate_into_dir);
    }
}

/// A tall glowing marker pole rising from the current directory's pedestal —
/// fsn's "you are here" spotlight beam.
fn spawn_marker_pole(
    commands: &mut Commands,
    shared: &SceneMeshes,
    material: Handle<StandardMaterial>,
    node: &PlacedNode,
) {
    const HEIGHT: f32 = 11.0;
    let base = node.top_y();
    commands.spawn((
        Mesh3d(shared.cube.clone()),
        MeshMaterial3d(material),
        Transform::from_translation(Vec3::new(
            node.center.x,
            base + HEIGHT * 0.5,
            node.center.z,
        ))
        .with_scale(Vec3::new(0.22, HEIGHT, 0.22)),
        SceneEntity,
    ));
}

/// A thin glowing beam bridging two pedestals' facing edges (both at the same
/// top-face height), built from the shared unit cube.
fn spawn_connector(
    commands: &mut Commands,
    shared: &SceneMeshes,
    material: Handle<StandardMaterial>,
    from: Vec3,
    to: Vec3,
) {
    let delta = to - from;
    let len = delta.length().max(0.05);
    let mid = (from + to) * 0.5;
    // The cube's long axis is +X; rotate it to face along the segment in XZ.
    let angle = (-delta.z).atan2(delta.x);
    commands.spawn((
        Mesh3d(shared.cube.clone()),
        MeshMaterial3d(material),
        Transform {
            translation: Vec3::new(mid.x, mid.y + 0.05, mid.z),
            rotation: Quat::from_rotation_y(angle),
            scale: Vec3::new(len, 0.14, 0.22),
        },
        SceneEntity,
    ));
}

/// Cycle themes with the `T` key.
pub fn theme_input(keys: Res<ButtonInput<KeyCode>>, mut themes: ResMut<Themes>) {
    if keys.just_pressed(KeyCode::KeyT) {
        themes.cycle();
        info!("theme -> {}", themes.current().name);
    }
}

/// Push the active theme into the world environment (background, ambient, sun,
/// ground). Scene meshes are handled by [`rebuild_scene`], which also reacts to
/// theme changes.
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
            // Unlit in the retro theme keeps the floor a deep, even red instead
            // of a washed-out lit gradient across its huge extent.
            mat.unlit = t.unlit;
        }
    }
}

/// Draw the iconic fsn floor grid under the tree, sized to the scene bounds and
/// colored by the active theme. Uses gizmos so it costs no entities.
pub fn draw_floor_grid(mut gizmos: Gizmos, bounds: Res<SceneBounds>, themes: Res<Themes>) {
    let center = bounds.center();
    let size = bounds.max - bounds.min;
    // Grid cells are ~4 units; pad the tree extent so the floor runs past it.
    const CELL: f32 = 4.0;
    let cells_x = ((size.x / CELL).ceil() as u32 + 8).clamp(12, 400);
    let cells_z = ((size.z / CELL).ceil() as u32 + 8).clamp(12, 400);
    let iso = Isometry3d::new(
        Vec3::new(center.x, 0.0, center.z),
        Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
    );
    gizmos
        .grid(iso, UVec2::new(cells_x, cells_z), Vec2::splat(CELL), themes.current().grid_color())
        .outer_edges();
}

/// Observer: clicking a directory pedestal re-roots the view at that directory.
pub fn navigate_into_dir(
    click: On<Pointer<Click>>,
    pedestals: Query<&DirPedestal>,
    mut nav: ResMut<Nav>,
    mut history: ResMut<NavHistory>,
    mut orbit: ResMut<OrbitCam>,
    bridge: Res<ScanBridge>,
) {
    let Ok(pedestal) = pedestals.get(click.event().entity) else {
        return;
    };
    enter_dir(&mut nav, &mut history, &mut orbit, &bridge, pedestal.0.clone());
}

/// Shared "re-root at a directory" transition, used by the click observer and
/// the headless auto-navigation verification hook.
pub fn enter_dir(
    nav: &mut Nav,
    history: &mut NavHistory,
    orbit: &mut OrbitCam,
    bridge: &ScanBridge,
    dest: PathBuf,
) {
    if dest == nav.current {
        return;
    }
    history.stack.push(nav.current.clone());
    nav.current = dest.clone();
    nav.generation += 1;
    orbit.pre_navigate();
    request_tree(bridge, dest, nav.generation);
    info!("re-rooting at {}", nav.current.display());
}

/// Headless verification hook: after `trigger` frames, re-root into the first
/// child directory exactly as a click would. Enabled by `FSN_AUTONAV`.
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
    pedestals: Query<&DirPedestal>,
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
    if let Some(pedestal) = pedestals.iter().next() {
        enter_dir(&mut nav, &mut history, &mut orbit, &bridge, pedestal.0.clone());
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
            orbit.pre_navigate();
            request_tree(&bridge, dest, nav.generation);
            info!("navigating up to {}", nav.current.display());
        }
    }
}
