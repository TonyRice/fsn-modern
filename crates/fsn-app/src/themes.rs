//! Data-driven theming.
//!
//! Each theme is a RON document describing every color, the material model
//! (flat/unlit for the retro look vs. PBR for the modern ones), and the
//! lighting rig. The built-in themes are embedded at compile time with
//! `include_str!` so the binary is self-contained, yet they remain plain data
//! files anyone can copy and tweak.

use bevy::prelude::*;
use serde::Deserialize;

/// A `(r, g, b)` triple in sRGB space, as written in the RON files.
type Rgb = (f32, f32, f32);

/// Number of file categories (code, image, doc, archive, media, other).
pub const CATEGORY_COUNT: usize = 6;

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
