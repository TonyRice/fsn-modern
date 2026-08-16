//! egui overlay: breadcrumb path, live search box, theme switcher, entry
//! counts, and a hover tooltip. Also the systems that apply the search filter
//! to the 3D blocks and track which block is hovered.

use std::time::SystemTime;

use bevy::picking::events::{Out, Over, Pointer};
use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts, EguiPlugin, EguiPrimaryContextPass};

use crate::scene::{FileInfo, Nav, SceneMaterials, WorldLabel};
use crate::themes::{
    age_index, ColorMode, ColorModeState, Themes, AGE_COLORS, AGE_COUNT, AGE_LABELS,
};

/// The current search text, plus whether it still needs applying to the scene.
#[derive(Resource, Default)]
pub struct SearchState {
    pub query: String,
}

/// Set when the search filter must be re-applied (query edited, or scene rebuilt).
#[derive(Resource, Default)]
pub struct SearchDirty(pub bool);

/// Whether egui currently wants keyboard input (e.g. the search box is focused),
/// so the camera can suppress WASD movement while the user is typing. Updated by
/// the UI each frame, read by the camera.
#[derive(Resource, Default)]
pub struct EguiFocus {
    pub keyboard: bool,
}

/// Info about the file block currently under the cursor, for the tooltip.
#[derive(Resource, Default)]
pub struct HoveredFile(pub Option<HoverInfo>);

pub struct HoverInfo {
    pub name: String,
    pub size: u64,
    pub modified: Option<SystemTime>,
}

/// Wires up egui and all UI-related systems/observers.
pub struct UiPlugin;

impl Plugin for UiPlugin {
    fn build(&self, app: &mut App) {
        // Optional starting query, for headless verification of the filter.
        let query = std::env::var("FSN_SEARCH").unwrap_or_default();
        let dirty = !query.is_empty();

        app.add_plugins(EguiPlugin::default())
            .insert_resource(SearchState { query })
            .insert_resource(SearchDirty(dirty))
            .init_resource::<EguiFocus>()
            .init_resource::<HoveredFile>()
            .add_systems(EguiPrimaryContextPass, (ui_panel, draw_labels))
            .add_systems(Update, apply_search)
            .add_observer(on_hover_over)
            .add_observer(on_hover_out);
    }
}

/// Draw the overlay panel.
fn ui_panel(
    mut contexts: EguiContexts,
    mut search: ResMut<SearchState>,
    mut search_dirty: ResMut<SearchDirty>,
    mut themes: ResMut<Themes>,
    mut egui_focus: ResMut<EguiFocus>,
    mut color_mode: ResMut<ColorModeState>,
    nav: Res<Nav>,
    hovered: Res<HoveredFile>,
    files: Query<&FileInfo>,
) -> Result {
    let query_lower = search.query.to_lowercase();
    let total = files.iter().count();
    let matched = if query_lower.is_empty() {
        total
    } else {
        files
            .iter()
            .filter(|f| f.name_lower.contains(&query_lower))
            .count()
    };
    let names: Vec<String> = themes.list.iter().map(|t| t.name.clone()).collect();
    let current = themes.current;

    // Let the camera know whether to swallow WASD (search box focused, etc.).
    egui_focus.keyboard = contexts.ctx_mut()?.egui_wants_keyboard_input();

    egui::Window::new("fsn")
        .default_pos([12.0, 12.0])
        .resizable(false)
        .show(contexts.ctx_mut()?, |ui| {
            ui.label(egui::RichText::new(nav.current.display().to_string()).monospace());
            ui.separator();

            ui.horizontal(|ui| {
                ui.label("Search:");
                let resp = ui.text_edit_singleline(&mut search.query);
                if resp.changed() {
                    search_dirty.0 = true;
                }
                if ui.button("✕").clicked() && !search.query.is_empty() {
                    search.query.clear();
                    search_dirty.0 = true;
                }
            });
            if search.query.is_empty() {
                ui.label(format!("{total} files"));
            } else {
                ui.label(format!("{matched} / {total} match"));
            }

            ui.separator();
            ui.horizontal(|ui| {
                ui.label("Theme:");
                for (i, name) in names.iter().enumerate() {
                    if ui.selectable_label(i == current, name).clicked() {
                        themes.current = i;
                    }
                }
            });

            ui.horizontal(|ui| {
                ui.label("Color:");
                if ui
                    .selectable_label(color_mode.0 == ColorMode::Age, "Age")
                    .clicked()
                {
                    color_mode.0 = ColorMode::Age;
                    search_dirty.0 = true;
                }
                if ui
                    .selectable_label(color_mode.0 == ColorMode::Type, "Type")
                    .clicked()
                {
                    color_mode.0 = ColorMode::Type;
                    search_dirty.0 = true;
                }
            });
            // Age legend, shown only in age-coloring mode (fsn's `ages:` strip).
            if color_mode.0 == ColorMode::Age {
                ui.horizontal_wrapped(|ui| {
                    ui.label("ages:");
                    for i in 0..AGE_COUNT {
                        let (r, g, b) = AGE_COLORS[i];
                        let c = egui::Color32::from_rgb(
                            (r * 255.0) as u8,
                            (g * 255.0) as u8,
                            (b * 255.0) as u8,
                        );
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
                        ui.painter().rect_filled(rect, 2.0, c);
                        ui.label(AGE_LABELS[i]);
                    }
                });
            }

            ui.separator();
            match &hovered.0 {
                Some(info) => {
                    ui.label(egui::RichText::new(&info.name).strong());
                    ui.label(human_size(info.size));
                    if let Some(t) = info.modified {
                        ui.label(format!("modified {}", rel_time(t)));
                    }
                }
                None => {
                    ui.weak("hover a file for details");
                }
            }
        });

    Ok(())
}

/// Project each world-anchored label to the screen and paint it, fsn-style, so
/// each pedestal (and, when sparse enough, each file) shows its name pinned
/// right above the model.
///
/// Two tricks keep labels *attached* rather than floating: the label is anchored
/// at the object's projected screen position with only a tiny fixed pixel lift
/// (not a big world-space offset, which projects far up-screen at a low camera
/// angle), and its font shrinks with distance. Nearest-first, any label that
/// would overlap one already drawn is skipped, so dense clusters don't smear.
fn draw_labels(
    mut contexts: EguiContexts,
    camera: Query<(&Camera, &GlobalTransform)>,
    labels: Query<(&GlobalTransform, &WorldLabel)>,
    nav: Res<Nav>,
) -> Result {
    let Ok((cam, cam_tf)) = camera.single() else {
        return Ok(());
    };
    let ctx = contexts.ctx_mut()?;
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Background,
        egui::Id::new("fsn_labels"),
    ));
    let cam_pos = cam_tf.translation();

    // Gather on-screen candidates with their camera distance, so we can draw
    // nearest-first and let near labels win collisions. `anchor` is the model's
    // own projected top; the text is lifted a fixed few pixels above it with a
    // thin leader line drawn back down, so the label reads as pinned to the model.
    struct Cand<'a> {
        anchor: egui::Pos2,
        dist: f32,
        text: &'a str,
        is_dir: bool,
    }
    let mut cands: Vec<Cand> = Vec::new();
    for (gt, label) in &labels {
        let world = gt.translation() + Vec3::Y * label.y_offset;
        let Ok(vp) = cam.world_to_viewport(cam_tf, world) else {
            continue;
        };
        cands.push(Cand {
            // `world_to_viewport` already returns logical points (it scales by
            // the *logical* viewport rect), which is exactly egui's coordinate
            // space — do NOT divide by pixels_per_point or labels drift off
            // their models on any HiDPI/scaled display.
            anchor: egui::pos2(vp.x, vp.y),
            dist: world.distance(cam_pos),
            text: &label.text,
            is_dir: label.is_dir,
        });
    }
    cands.sort_by(|a, b| a.dist.total_cmp(&b.dist));

    let mut placed: Vec<egui::Rect> = Vec::new();
    for c in &cands {
        // Font shrinks with distance so far labels hug their (smaller) pedestals.
        let scale = (110.0 / c.dist).clamp(0.5, 1.0);
        let size = if c.is_dir { 15.0 } else { 12.0 } * scale;
        let lift = if c.is_dir { 15.0 } else { 11.0 } * scale;
        let font = egui::FontId::proportional(size);
        let color = if c.is_dir {
            egui::Color32::WHITE
        } else {
            egui::Color32::from_rgb(222, 226, 235)
        };

        // Text sits `lift` px above the model's projected top (its baseline).
        let text_pos = egui::pos2(c.anchor.x, c.anchor.y - lift);
        let galley = painter.layout_no_wrap(c.text.to_owned(), font.clone(), color);
        let sz = galley.size();
        let rect = egui::Rect::from_min_max(
            egui::pos2(text_pos.x - sz.x * 0.5 - 1.0, text_pos.y - sz.y - 1.0),
            egui::pos2(text_pos.x + sz.x * 0.5 + 1.0, text_pos.y + 1.0),
        );
        if placed.iter().any(|r| r.intersects(rect)) {
            continue; // would collide with a nearer label — skip
        }
        placed.push(rect);

        // Leader line from the model up to the label, so the tie is explicit.
        painter.line_segment(
            [c.anchor, egui::pos2(text_pos.x, text_pos.y - 1.0)],
            egui::Stroke::new(1.0, egui::Color32::from_white_alpha(90)),
        );
        // Dark outline so text stays readable over any theme/background.
        for off in [
            egui::vec2(-1.0, 0.0),
            egui::vec2(1.0, 0.0),
            egui::vec2(0.0, -1.0),
            egui::vec2(0.0, 1.0),
        ] {
            painter.text(
                text_pos + off,
                egui::Align2::CENTER_BOTTOM,
                c.text,
                font.clone(),
                egui::Color32::from_black_alpha(210),
            );
        }
        painter.text(text_pos, egui::Align2::CENTER_BOTTOM, c.text, font, color);
    }

    // The current directory's path, laid large on the ground just in front of
    // the root pedestal (which is always at the layout origin). The camera looks
    // down +Z, so −Z is toward the viewer.
    if let Ok(vp) = cam.world_to_viewport(cam_tf, Vec3::new(0.0, 0.05, -6.0)) {
        let pos = egui::pos2(vp.x, vp.y);
        let path = nav.current.display().to_string();
        let font = egui::FontId::proportional(26.0);
        for off in [
            egui::vec2(-1.5, 0.0),
            egui::vec2(1.5, 0.0),
            egui::vec2(0.0, -1.5),
            egui::vec2(0.0, 1.5),
        ] {
            painter.text(
                pos + off,
                egui::Align2::CENTER_CENTER,
                &path,
                font.clone(),
                egui::Color32::from_black_alpha(200),
            );
        }
        painter.text(
            pos,
            egui::Align2::CENTER_CENTER,
            &path,
            font,
            egui::Color32::from_rgb(240, 244, 250),
        );
    }
    Ok(())
}

/// Re-color blocks by the active color mode (type vs. age), dimming any that
/// don't match the search query. Runs whenever the scene rebuilds, the search
/// changes, or the color mode is toggled (all set `search_dirty`).
fn apply_search(
    mut search_dirty: ResMut<SearchDirty>,
    search: Res<SearchState>,
    color_mode: Res<ColorModeState>,
    scene_mats: Res<SceneMaterials>,
    mut blocks: Query<(&FileInfo, &mut MeshMaterial3d<StandardMaterial>)>,
) {
    if !search_dirty.0 {
        return;
    }
    if scene_mats.category.is_empty() || scene_mats.age.is_empty() {
        return; // no scene built yet
    }
    search_dirty.0 = false;

    let q = search.query.to_lowercase();
    let now = SystemTime::now();
    for (info, mut mat) in &mut blocks {
        let matched = q.is_empty() || info.name_lower.contains(&q);
        mat.0 = if !matched {
            scene_mats.dim.clone()
        } else {
            match color_mode.0 {
                ColorMode::Type => scene_mats.category[info.category].clone(),
                ColorMode::Age => scene_mats.age[age_index(info.modified, now)].clone(),
            }
        };
    }
}

fn on_hover_over(
    over: On<Pointer<Over>>,
    files: Query<&FileInfo>,
    mut hovered: ResMut<HoveredFile>,
) {
    if let Ok(info) = files.get(over.event().entity) {
        hovered.0 = Some(HoverInfo {
            name: info.name.clone(),
            size: info.size,
            modified: info.modified,
        });
    }
}

fn on_hover_out(out: On<Pointer<Out>>, files: Query<&FileInfo>, mut hovered: ResMut<HoveredFile>) {
    // Clear only if the cursor left a file block (not some other entity).
    if files.get(out.event().entity).is_ok() {
        hovered.0 = None;
    }
}

fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

fn rel_time(t: SystemTime) -> String {
    match t.elapsed() {
        Ok(d) => {
            let s = d.as_secs();
            if s < 60 {
                format!("{s}s ago")
            } else if s < 3600 {
                format!("{}m ago", s / 60)
            } else if s < 86_400 {
                format!("{}h ago", s / 3600)
            } else {
                format!("{}d ago", s / 86_400)
            }
        }
        Err(_) => "just now".to_string(),
    }
}
