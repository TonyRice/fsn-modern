//! Orbit camera with smooth fly-to.
//!
//! The camera pose is fully derived from [`OrbitCam`] every frame:
//! - user input (drag to orbit, scroll to zoom) mutates it directly;
//! - navigation sets a `target_focus`/`target_radius` that the pose eases
//!   toward, producing the "fly" between directories.
//!
//! Because both input and animation write the same small state, they never
//! fight over the `Transform` the way two independent systems would.

use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll};
use bevy::prelude::*;

use crate::ui::EguiFocus;

/// Spherical-coordinate orbit state around a focus point.
#[derive(Resource)]
pub struct OrbitCam {
    pub focus: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub radius: f32,
    /// Eased-toward targets (set by navigation; radius also by scroll).
    pub target_focus: Vec3,
    pub target_radius: f32,
}

impl Default for OrbitCam {
    fn default() -> Self {
        Self {
            focus: Vec3::ZERO,
            // Looking down the +Z corridor from a low angle — the film's view.
            yaw: std::f32::consts::PI,
            pitch: 0.42,
            radius: 60.0,
            target_focus: Vec3::ZERO,
            target_radius: 60.0,
        }
    }
}

impl OrbitCam {
    /// Frame a whole tree: look down the +Z corridor from a low angle and pull
    /// back far enough to see it recede. `center`/`radius` come from the scene
    /// bounds. The pose eases toward this over the next frames.
    pub fn frame_tree(&mut self, center: Vec3, radius: f32) {
        self.target_focus = center;
        self.target_radius = radius;
        self.yaw = std::f32::consts::PI;
        self.pitch = 0.72;
    }

    /// A quick zoom-in punch just before a navigation, so the subsequent
    /// re-frame eases outward and the move reads as motion rather than a cut.
    pub fn pre_navigate(&mut self) {
        self.radius = (self.radius * 0.5).max(8.0);
    }
}

const MIN_PITCH: f32 = 0.09;
const MAX_PITCH: f32 = 1.52;
const ORBIT_SENS: f32 = 0.006;
const ZOOM_SENS: f32 = 0.12;
const EASE: f32 = 0.16;
/// WASD pan speed as a fraction of the current orbit radius, per second — so you
/// glide faster when zoomed out to an overview, slower when in close.
const MOVE_SPEED: f32 = 0.9;

/// Apply input (mouse orbit/zoom, WASD/QE pan), ease toward targets, and write
/// the camera transform.
#[allow(clippy::too_many_arguments)]
pub fn orbit_camera(
    mut orbit: ResMut<OrbitCam>,
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    egui_focus: Res<EguiFocus>,
    time: Res<Time>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    mut cam: Query<&mut Transform, With<Camera3d>>,
) {
    // --- Mouse input ---
    if buttons.pressed(MouseButton::Left) || buttons.pressed(MouseButton::Right) {
        orbit.yaw -= motion.delta.x * ORBIT_SENS;
        orbit.pitch = (orbit.pitch + motion.delta.y * ORBIT_SENS).clamp(MIN_PITCH, MAX_PITCH);
    }
    if scroll.delta.y != 0.0 {
        orbit.target_radius = (orbit.target_radius * (1.0 - scroll.delta.y * ZOOM_SENS)).clamp(5.0, 200.0);
    }

    // --- WASD/QE free movement of the focus point (skip while typing) ---
    if !egui_focus.keyboard {
        // Ground-plane forward (into the scene) and right, from the current yaw.
        let yaw = orbit.yaw;
        let forward = Vec3::new(-yaw.sin(), 0.0, -yaw.cos());
        let right = Vec3::new(yaw.cos(), 0.0, -yaw.sin());
        let mut mv = Vec3::ZERO;
        if keys.pressed(KeyCode::KeyW) {
            mv += forward;
        }
        if keys.pressed(KeyCode::KeyS) {
            mv -= forward;
        }
        if keys.pressed(KeyCode::KeyD) {
            mv += right;
        }
        if keys.pressed(KeyCode::KeyA) {
            mv -= right;
        }
        if keys.pressed(KeyCode::KeyE) || keys.pressed(KeyCode::Space) {
            mv += Vec3::Y;
        }
        if keys.pressed(KeyCode::KeyQ) {
            mv -= Vec3::Y;
        }
        if mv != Vec3::ZERO {
            let step = mv.normalize()
                * (orbit.radius * MOVE_SPEED).max(6.0)
                * time.delta_secs();
            // Move focus and its eased target together so panning stays crisp.
            orbit.target_focus += step;
            orbit.focus += step;
        }
    }

    // --- Ease focus + radius toward targets ---
    orbit.focus = orbit.focus.lerp(orbit.target_focus, EASE);
    orbit.radius += (orbit.target_radius - orbit.radius) * EASE;

    // --- Derive transform from spherical coords ---
    let (yaw, pitch, radius, focus) = (orbit.yaw, orbit.pitch, orbit.radius, orbit.focus);
    let offset = Vec3::new(
        radius * pitch.cos() * yaw.sin(),
        radius * pitch.sin(),
        radius * pitch.cos() * yaw.cos(),
    );
    if let Ok(mut t) = cam.single_mut() {
        *t = Transform::from_translation(focus + offset).looking_at(focus, Vec3::Y);
    }
}
