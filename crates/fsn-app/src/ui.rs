//! egui overlay: breadcrumb path, live search box, theme switcher, entry
//! counts, and a hover tooltip. Also the systems that apply the search filter
//! to the 3D blocks and track which block is hovered.

use std::time::SystemTime;

use bevy::picking::events::{Out, Over, Pointer};
use bevy::prelude::*;
use bevy_egui::{egui, EguiContexts, EguiPlugin, EguiPrimaryContextPass};

use crate::scene::{FileInfo, Nav, SceneMaterials};
use crate::themes::Themes;

/// The current search text, plus whether it still needs applying to the scene.
#[derive(Resource, Default)]
pub struct SearchState {
    pub query: String,
}

/// Set when the search filter must be re-applied (query edited, or scene rebuilt).
#[derive(Resource, Default)]
pub struct SearchDirty(pub bool);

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
            .init_resource::<HoveredFile>()
            .add_systems(EguiPrimaryContextPass, ui_panel)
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

/// Re-color blocks by whether their name matches the search query.
fn apply_search(
    mut search_dirty: ResMut<SearchDirty>,
    search: Res<SearchState>,
    scene_mats: Res<SceneMaterials>,
    mut blocks: Query<(&FileInfo, &mut MeshMaterial3d<StandardMaterial>)>,
) {
    if !search_dirty.0 {
        return;
    }
    if scene_mats.category.is_empty() {
        return; // no scene built yet
    }
    search_dirty.0 = false;

    let q = search.query.to_lowercase();
    for (info, mut mat) in &mut blocks {
        let matched = q.is_empty() || info.name_lower.contains(&q);
        mat.0 = if matched {
            scene_mats.category[info.category].clone()
        } else {
            scene_mats.dim.clone()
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
