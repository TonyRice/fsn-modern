//! Data-driven theming.
//!
//! Each theme is a RON document describing every color, the material model
//! (flat/unlit for the retro look vs. PBR for the modern ones), and the
//! lighting rig. The built-in themes are embedded at compile time with
//! `include_str!` so the binary is self-contained, yet they remain plain data
//! files anyone can copy and tweak.

use std::time::SystemTime;

use bevy::prelude::*;
use serde::Deserialize;

/// A `(r, g, b)` triple in sRGB space, as written in the RON files.
type Rgb = (f32, f32, f32);

/// Number of file categories (code, image, doc, archive, media, other).
pub const CATEGORY_COUNT: usize = 6;

/// Number of file-age buckets (see [`AGE_LABELS`]).
pub const AGE_COUNT: usize = 7;

/// Age-bucket colors, transcribed from SGI fsn's app-defaults (`fileColor0..6`):
/// red → orange → yellow → teal → blue → purple → maroon, newest to oldest.
pub const AGE_COLORS: [Rgb; AGE_COUNT] = [
    (1.00, 0.00, 0.00), // #ff0000  ≤ 1 wk
    (1.00, 0.518, 0.00), // #ff8400 ≤ 2 wk
    (1.00, 0.988, 0.00), // #fffc00 ≤ 1 mo
    (0.125, 0.627, 0.596), // #20a098 ≤ 3 mo
    (0.00, 0.278, 1.00), // #0047ff ≤ 6 mo
    (0.659, 0.00, 1.00), // #a800ff ≤ 1 yr
    (0.604, 0.149, 0.404), // #9a2667 > 1 yr
];

/// Upper bounds (days) for age buckets 0..5; bucket 6 is everything older.
/// Transcribed from fsn's `fileAge0..5`.
pub const AGE_THRESHOLD_DAYS: [u64; 6] = [7, 14, 31, 92, 182, 365];

/// Legend labels for the age buckets, matching fsn's `color0..6` labels.
pub const AGE_LABELS: [&str; AGE_COUNT] = [
    "1 wk", "2 wk", "1 mo", "3 mo", "6 mo", "1 yr", "> 1 yr",
];

/// Map a file's modified time to an age-bucket index (0 newest .. 6 oldest).
/// Files with no known mtime fall in the oldest bucket.
pub fn age_index(modified: Option<SystemTime>, now: SystemTime) -> usize {
    let Some(m) = modified else {
        return AGE_COUNT - 1;
    };
    let days = now
        .duration_since(m)
        .map(|d| d.as_secs() / 86_400)
        .unwrap_or(0); // mtime in the future → treat as brand new
    AGE_THRESHOLD_DAYS
        .iter()
        .position(|&t| days <= t)
        .unwrap_or(AGE_COUNT - 1)
}

/// The seven age-bucket colors as Bevy `Color`s, in bucket order.
pub fn age_colors() -> [Color; AGE_COUNT] {
    AGE_COLORS.map(col)
}

/// How file blocks are colored: by extension category, or by modification age
/// (the authentic fsn scheme).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ColorMode {
    Type,
    Age,
}

/// The active file-coloring mode, toggled from the UI panel.
#[derive(Resource, Clone, Copy)]
pub struct ColorModeState(pub ColorMode);

/// Per-category block colors.
#[derive(Deserialize, Clone, Debug)]
pub struct Categories {
    pub code: Rgb,
    pub image: Rgb,
    pub doc: Rgb,
    pub archive: Rgb,
    pub media: Rgb,
    pub other: Rgb,
}

impl Categories {
    /// In fixed order matching [`category_index`].
    fn to_array(&self) -> [Rgb; CATEGORY_COUNT] {
        [
            self.code,
            self.image,
            self.doc,
            self.archive,
            self.media,
            self.other,
        ]
    }
}

/// Map a file extension to a category index (see [`Categories::to_array`]).
pub fn category_index(ext: Option<&str>) -> usize {
    match ext {
        Some(
            "rs" | "js" | "ts" | "tsx" | "jsx" | "py" | "c" | "cpp" | "cc" | "h" | "hpp" | "go"
            | "java" | "rb" | "cs" | "sh" | "toml" | "json" | "yaml" | "yml" | "lua" | "php",
        ) => 0,
        Some("png" | "jpg" | "jpeg" | "gif" | "bmp" | "svg" | "webp" | "ico" | "tiff") => 1,
        Some("md" | "txt" | "pdf" | "doc" | "docx" | "rtf" | "odt" | "tex" | "csv") => 2,
        Some("zip" | "gz" | "tar" | "7z" | "rar" | "xz" | "zst" | "bz2") => 3,
        Some("mp3" | "wav" | "flac" | "ogg" | "mp4" | "mkv" | "mov" | "avi" | "webm") => 4,
        _ => 5,
    }
}

/// A fully-specified theme, deserialized from a RON file.
#[derive(Deserialize, Clone, Debug)]
pub struct ThemeData {
    pub name: String,
    pub clear: Rgb,
    pub ground: Rgb,
    pub platform: Rgb,
    pub subdir: Rgb,
    pub walkway: Rgb,
    /// Color of the floor grid lines (the iconic fsn red mesh).
    pub grid: Rgb,
    /// Muted color that search filters non-matching blocks to.
    pub dim: Rgb,
    pub categories: Categories,
    /// Retro themes render blocks unlit (flat SGI look); modern ones use PBR.
    pub unlit: bool,
    pub metallic: f32,
    pub roughness: f32,
    pub ambient: Rgb,
    pub ambient_brightness: f32,
    pub sun_illuminance: f32,
}

impl ThemeData {
    /// A `StandardMaterial` for a solid-colored surface, honoring the theme's
    /// material model.
    pub fn material(&self, color: Color) -> StandardMaterial {
        StandardMaterial {
            base_color: color,
            unlit: self.unlit,
            metallic: self.metallic,
            perceptual_roughness: self.roughness,
            ..default()
        }
    }

    pub fn clear_color(&self) -> Color {
        col(self.clear)
    }
    pub fn ground_color(&self) -> Color {
        col(self.ground)
    }
    pub fn platform_color(&self) -> Color {
        col(self.platform)
    }
    pub fn subdir_color(&self) -> Color {
        col(self.subdir)
    }
    pub fn walkway_color(&self) -> Color {
        col(self.walkway)
    }
    pub fn grid_color(&self) -> Color {
        col(self.grid)
    }
    pub fn dim_color(&self) -> Color {
        col(self.dim)
    }
    pub fn ambient_color(&self) -> Color {
        col(self.ambient)
    }

    /// The six category colors in fixed index order — build one shared material
    /// per entry instead of one per file.
    pub fn category_colors(&self) -> [Color; CATEGORY_COUNT] {
        self.categories.to_array().map(col)
    }
}

fn col((r, g, b): Rgb) -> Color {
    Color::srgb(r, g, b)
}

/// All loaded themes plus the active index. Held as a Bevy resource.
#[derive(Resource)]
pub struct Themes {
    pub list: Vec<ThemeData>,
    pub current: usize,
}

impl Themes {
    /// Parse the three embedded built-in themes. Panics on a malformed built-in
    /// (they're compiled in, so a parse failure is a build-time bug we want loud).
    pub fn load_builtin() -> Self {
        let sources = [
            include_str!("../assets/themes/modern-dark.ron"),
            include_str!("../assets/themes/modern-light.ron"),
            include_str!("../assets/themes/retro.ron"),
            include_str!("../assets/themes/grass.ron"),
        ];
        let list: Vec<ThemeData> = sources
            .iter()
            .map(|s| ron::from_str::<ThemeData>(s).expect("built-in theme failed to parse"))
            .collect();
        // Allow selecting the starting theme (used for verification screenshots).
        let current = std::env::var("FSN_THEME")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|&i| i < list.len())
            .unwrap_or(0);
        Self { list, current }
    }

    pub fn current(&self) -> &ThemeData {
        &self.list[self.current]
    }

    /// Advance to the next theme, wrapping around.
    pub fn cycle(&mut self) {
        self.current = (self.current + 1) % self.list.len();
    }
}
