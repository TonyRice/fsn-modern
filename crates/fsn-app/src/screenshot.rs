//! Headless screenshot support for verification.
//!
//! When the `FSN_SCREENSHOT` environment variable names a PNG path, the app
//! renders for a short warm-up, captures the framebuffer via Bevy's own GPU
//! screenshot API (which — unlike GDI `CopyFromScreen` — actually reads the
//! Vulkan swapchain), writes the file, and exits. This gives us ground-truth
//! visual verification of each milestone without a human at the keyboard.

use bevy::prelude::*;
use bevy::render::view::screenshot::{save_to_disk, Screenshot};

/// Path to write the screenshot to, plus a frame counter.
#[derive(Resource)]
pub struct ScreenshotPlan {
    pub path: String,
    warmup: u32,
    frame: u32,
    requested: bool,
    /// Wall-clock seconds at which the screenshot was requested. We exit a fixed
    /// duration later — time-based, not frame-based, because in a release build
    /// frames fly by far faster than the async GPU readback + file write.
    requested_at: Option<f32>,
}

impl ScreenshotPlan {
    pub fn from_env() -> Option<Self> {
        std::env::var("FSN_SCREENSHOT").ok().map(|path| Self {
            path,
            // Warm-up frames before capture; longer when auto-navigating so the
            // new scene and camera fly have settled. Override via FSN_SHOT_WARMUP.
            warmup: std::env::var("FSN_SHOT_WARMUP")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(90),
            frame: 0,
            requested: false,
            requested_at: None,
        })
    }
}

/// Registers the screenshot driver only when `FSN_SCREENSHOT` is set.
pub struct ScreenshotPlugin;

impl Plugin for ScreenshotPlugin {
    fn build(&self, app: &mut App) {
        if let Some(plan) = ScreenshotPlan::from_env() {
            app.insert_resource(plan)
                .add_systems(Update, drive_screenshot);
        }
    }
}

fn drive_screenshot(
    mut plan: ResMut<ScreenshotPlan>,
    mut commands: Commands,
    mut exit: MessageWriter<AppExit>,
    time: Res<Time>,
) {
    plan.frame += 1;

    // Warm up so the async scan finishes and the scene is built.
    if !plan.requested && plan.frame >= plan.warmup {
        let path = plan.path.clone();
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path));
        plan.requested = true;
        plan.requested_at = Some(time.elapsed_secs());
        info!("screenshot requested -> {}", plan.path);
    }

    // Exit ~1.5s after requesting, giving the async readback + write time to
    // finish regardless of frame rate.
    if let Some(at) = plan.requested_at {
        if time.elapsed_secs() - at > 1.5 {
            exit.write(AppExit::Success);
        }
    }
}
