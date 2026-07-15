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
            yaw: 0.6,
            pitch: 0.55,
            radius: 42.0,
            target_focus: Vec3::ZERO,
            target_radius: 42.0,
        }
    }
}

impl OrbitCam {
    /// Begin a "fly into" animation: jump the view to `from_pos` up close, then
    /// ease back out to an overview of the (recentered) directory at the origin.
    pub fn fly_from(&mut self, from_pos: Vec3) {
        self.focus = from_pos;
        self.radius = (self.target_radius * 0.35).max(7.0);
        self.target_focus = Vec3::ZERO;
    }

    /// Begin a gentle "zoom out" used when navigating up to a parent.
    pub fn fly_out(&mut self) {
        self.radius = (self.target_radius * 1.8).min(200.0);
        self.target_focus = Vec3::ZERO;
    }
}

const MIN_PITCH: f32 = 0.09;
const MAX_PITCH: f32 = 1.52;
const ORBIT_SENS: f32 = 0.006;
const ZOOM_SENS: f32 = 0.12;
const EASE: f32 = 0.16;

/// Apply input, ease toward targets, and write the camera transform.
pub fn orbit_camera(
    mut orbit: ResMut<OrbitCam>,
    buttons: Res<ButtonInput<MouseButton>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    mut cam: Query<&mut Transform, With<Camera3d>>,
) {
    // --- Input ---
    if buttons.pressed(MouseButton::Left) || buttons.pressed(MouseButton::Right) {
        orbit.yaw -= motion.delta.x * ORBIT_SENS;
        orbit.pitch = (orbit.pitch + motion.delta.y * ORBIT_SENS).clamp(MIN_PITCH, MAX_PITCH);
    }
    if scroll.delta.y != 0.0 {
        orbit.target_radius = (orbit.target_radius * (1.0 - scroll.delta.y * ZOOM_SENS)).clamp(5.0, 200.0);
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
