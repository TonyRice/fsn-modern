//! `fsn` — a modern, native recreation of SGI's `fsn` filesystem navigator.
//!
//! Milestone 3: render a real directory. Pass a path as the first argument
//! (defaults to the current working directory); the app scans it on a
//! background thread and builds a 3D scene — a platform bearing one block per
//! file, ringed by child-directory platforms joined with walkways.

mod camera;
mod scene;
mod screenshot;
mod themes;
mod ui;

use std::path::PathBuf;

use bevy::picking::mesh_picking::MeshPickingPlugin;
use bevy::prelude::*;
use fsn_core::Scanner;

use camera::{orbit_camera, OrbitCam};
use scene::{
    apply_theme_env, autonav_system, draw_floor_grid, intake_scans, key_nav, rebuild_scene,
    request_tree, theme_input, AutoNav, CurrentScene, GroundPlane, LayoutConfig, Nav, NavHistory,
    ScanBridge, SceneBounds, SceneDirty, SceneMaterials, SceneMeshes,
};
use themes::{ColorMode, ColorModeState, Themes};
use ui::UiPlugin;

fn main() {
    let root = resolve_root();

    // Age coloring is the authentic fsn default under the Retro theme (index 2);
    // the modern themes default to coloring by file type.
    let themes = Themes::load_builtin();
    let color_mode = if themes.current == 2 {
        ColorMode::Age
    } else {
        ColorMode::Type
    };

    let mut app = App::new();
    app.add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: format!("fsn-modern — {}", root.display()),
                ..default()
            }),
            ..default()
        }))
        .add_plugins(MeshPickingPlugin)
        .add_plugins(UiPlugin)
        .insert_resource(ClearColor(Color::srgb(0.02, 0.03, 0.05)))
        .insert_resource(LayoutConfig::default())
        .insert_resource(NavHistory::default())
        .insert_resource(OrbitCam::default())
        .insert_resource(CurrentScene::default())
        .insert_resource(SceneBounds::default())
        .insert_resource(SceneDirty::default())
        .insert_resource(SceneMaterials::default())
        .insert_resource(ColorModeState(color_mode))
        .insert_resource(themes)
        .insert_resource(Nav {
            current: root.clone(),
            generation: 0,
        })
        .insert_resource(RootPath(root))
        .add_plugins(screenshot::ScreenshotPlugin)
        .add_systems(Startup, setup)
        .add_systems(
            Update,
            (
                intake_scans,
                theme_input,
                rebuild_scene,
                apply_theme_env,
                draw_floor_grid,
                orbit_camera,
                key_nav,
            ),
        );

    // Headless verification hook (enabled only when FSN_AUTONAV is set).
    if let Some(autonav) = AutoNav::from_env() {
        app.insert_resource(autonav)
            .add_systems(Update, autonav_system);
    }

    app.run();
}

/// The directory to open, from argv[1] or the current working directory.
#[derive(Resource, Clone)]
struct RootPath(PathBuf);

fn resolve_root() -> PathBuf {
    std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Spawn the stage (ground, light, camera) and kick off the first scan.
fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    root: Res<RootPath>,
    nav: Res<Nav>,
    themes: Res<Themes>,
) {
    // Ground plane. Tagged so its color follows the active theme; the initial
    // color is applied on the first frame by `apply_theme_env`.
    commands.spawn((
        Mesh3d(meshes.add(Plane3d::default().mesh().size(4000.0, 4000.0))),
        MeshMaterial3d(materials.add(themes.current().ground_color())),
        Transform::from_xyz(0.0, -0.2, 0.0),
        GroundPlane,
    ));

    // Sun.
    commands.spawn((
        DirectionalLight {
            illuminance: 9_000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_xyz(12.0, 24.0, 10.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    // Camera looking down at the origin where the root platform will appear.
    // A soft ambient fill (now a per-camera component in Bevy 0.19) keeps
    // shadowed faces from going pure black.
    commands.spawn((
        Camera3d::default(),
        Transform::from_xyz(0.0, 22.0, 34.0).looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::Y),
        AmbientLight {
            color: Color::srgb(0.6, 0.7, 0.9),
            brightness: 220.0,
            ..default()
        },
    ));

    // Shared unit meshes reused by every platform/block/walkway.
    commands.insert_resource(SceneMeshes::new(&mut meshes));

    // Start the background worker and request the root subtree.
    let scanner = Scanner::new();
    let bridge = ScanBridge(scanner);
    request_tree(&bridge, root.0.clone(), nav.generation);
    commands.insert_resource(bridge);
}
