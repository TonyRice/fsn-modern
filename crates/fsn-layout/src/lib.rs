//! `fsn-layout` — maps a filesystem directory level onto 3D coordinates.
//!
//! Pure, deterministic functions only: given a [`fsn_core::DirNode`], produce
//! positions for the directory's platform, each file block, and the child
//! directory platforms arranged around it. No Bevy types leak in here — we use
//! a tiny local [`Vec3`] so this crate stays engine-agnostic and
//! snapshot-testable.
//!
//! ## The metaphor
//! - **Directory** → a circular **platform**; its radius grows with the number
//!   of children so busy directories read as bigger.
//! - **File** → a **block** standing on the platform. Its height encodes file
//!   size (log-scaled), its footprint is constant. Blocks are distributed over
//!   the disc with a phyllotaxis ("sunflower") spiral for even, deterministic
//!   spacing.
//! - **Child directory** → a smaller **platform** placed in a ring around the
//!   parent, ready to be walked to (navigation lands in Milestone 4). The app
//!   draws a walkway from parent center to each child.

use std::f32::consts::PI;

use fsn_core::DirNode;

pub mod tree;
pub use tree::{layout_tree, PlacedFile, PlacedNode, TreeLayout, TreeParams};

/// Minimal 3D vector so this crate depends on no engine.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
}

/// Tunable layout constants. [`LayoutParams::default`] gives sensible values.
#[derive(Debug, Clone, Copy)]
pub struct LayoutParams {
    /// Smallest a platform can be, regardless of child count.
    pub min_platform_radius: f32,
    /// Platform radius grows by this much per sqrt(child count).
    pub radius_per_sqrt_child: f32,
    /// Vertical thickness of a platform slab.
    pub platform_thickness: f32,
    /// Side length of a (square) file block's footprint.
    pub block_footprint: f32,
    /// Minimum block height (a zero-byte file is still visible).
    pub min_block_height: f32,
    /// Block height added per order of magnitude of file size.
    pub height_per_decade: f32,
    /// Hard cap on block height so a huge file can't become a skyscraper.
    pub max_block_height: f32,
    /// Blocks stay within this fraction of the platform radius (leaves a rim).
    pub block_rim_fraction: f32,
    /// Gap between the parent platform rim and a child platform.
    pub child_gap: f32,
}

impl Default for LayoutParams {
    fn default() -> Self {
        Self {
            min_platform_radius: 2.5,
            radius_per_sqrt_child: 0.55,
            platform_thickness: 0.4,
            block_footprint: 0.6,
            min_block_height: 0.3,
            height_per_decade: 0.35,
            max_block_height: 4.0,
            block_rim_fraction: 0.82,
            child_gap: 2.5,
        }
    }
}

/// Placement of one file block. Index-aligned with `DirNode::files()`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BlockPlacement {
    /// Center of the block's footprint, sitting on the platform's top face.
    pub position: Vec3,
    pub height: f32,
    pub footprint: f32,
}

/// Placement of one child directory platform. Index-aligned with
/// `DirNode::dirs()`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SubdirPlacement {
    pub center: Vec3,
    pub radius: f32,
}

/// The full spatial description of one directory level.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LayoutResult {
    pub platform_center: Vec3,
    pub platform_radius: f32,
    pub platform_thickness: f32,
    pub blocks: Vec<BlockPlacement>,
    pub subdirs: Vec<SubdirPlacement>,
}

/// Radius for a platform holding `child_count` entries. Public so the camera
/// can size its framing to a directory before the full layout is computed.
pub fn platform_radius(child_count: usize, p: &LayoutParams) -> f32 {
    p.min_platform_radius + p.radius_per_sqrt_child * (child_count as f32).sqrt()
}

/// Map a file size (bytes) to a block height, log-scaled and capped.
fn block_height(size: u64, p: &LayoutParams) -> f32 {
    // log10(size + 1): 0 for empty, ~3 for 1 KB, ~6 for 1 MB, ~9 for 1 GB.
    // Add in f64 to avoid overflowing u64 on gigantic sizes.
    let decades = (size as f64 + 1.0).log10() as f32;
    (p.min_block_height + p.height_per_decade * decades).min(p.max_block_height)
}

/// Compute the 3D layout for one directory level, centered at `center`.
///
/// Determinism: identical `node` + `params` always yield identical output, so
/// results are snapshot-testable and the scene doesn't jitter between frames.
pub fn layout_at(node: &DirNode, center: Vec3, params: &LayoutParams) -> LayoutResult {
    let file_count = node.file_count();
    let dir_count = node.dir_count();
    let radius = platform_radius(node.children.len(), params);
    let top_y = center.y + params.platform_thickness * 0.5;

    // --- File blocks: phyllotaxis spiral over the platform disc. ---
    // Golden angle gives an even, non-overlapping sunflower distribution.
    let golden_angle = PI * (3.0 - 5.0_f32.sqrt());
    let usable_radius = radius * params.block_rim_fraction;

    let mut blocks = Vec::with_capacity(file_count);
    for (i, file) in node.files().enumerate() {
        // sqrt keeps points area-uniform across the disc.
        let frac = if file_count <= 1 {
            0.0
        } else {
            (i as f32 + 0.5) / file_count as f32
        };
        let r = usable_radius * frac.sqrt();
        let theta = i as f32 * golden_angle;
        let x = center.x + r * theta.cos();
        let z = center.z + r * theta.sin();
        let height = block_height(file.size, params);
        blocks.push(BlockPlacement {
            position: Vec3::new(x, top_y, z),
            height,
            footprint: params.block_footprint,
        });
    }

    // --- Child directory platforms: evenly spaced ring around the parent. ---
    let mut subdirs = Vec::with_capacity(dir_count);
    // Child platforms are sized as if they were leaf dirs for now; when we
    // navigate into one it gets re-laid-out at full size (Milestone 4).
    let child_radius = params.min_platform_radius;
    let ring_radius = radius + params.child_gap + child_radius;
    for (j, _dir) in node.dirs().enumerate() {
        let angle = if dir_count == 0 {
            0.0
        } else {
            j as f32 / dir_count as f32 * 2.0 * PI
        };
        let x = center.x + ring_radius * angle.cos();
        let z = center.z + ring_radius * angle.sin();
        subdirs.push(SubdirPlacement {
            center: Vec3::new(x, center.y, z),
            radius: child_radius,
        });
    }

    LayoutResult {
        platform_center: center,
        platform_radius: radius,
        platform_thickness: params.platform_thickness,
        blocks,
        subdirs,
    }
}

/// Convenience: lay out a directory at the world origin.
pub fn layout(node: &DirNode, params: &LayoutParams) -> LayoutResult {
    layout_at(node, Vec3::new(0.0, 0.0, 0.0), params)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fsn_core::{DirEntry, Entry, FileEntry};
    use std::path::PathBuf;

    fn file(name: &str, size: u64) -> Entry {
        Entry::File(FileEntry {
            path: PathBuf::from(name),
            name: name.to_string(),
            size,
            ext: None,
            modified: None,
        })
    }

    fn dir(name: &str) -> Entry {
        Entry::Dir(DirEntry {
            path: PathBuf::from(name),
            name: name.to_string(),
        })
    }

    fn node(children: Vec<Entry>) -> DirNode {
        DirNode {
            path: PathBuf::from("root"),
            children,
        }
    }

    #[test]
    fn block_and_subdir_counts_match_input() {
        let n = node(vec![
            dir("a"),
            dir("b"),
            file("x", 10),
            file("y", 20),
            file("z", 30),
        ]);
        let out = layout(&n, &LayoutParams::default());
        assert_eq!(out.blocks.len(), 3);
        assert_eq!(out.subdirs.len(), 2);
    }

    #[test]
    fn blocks_stay_within_platform() {
        let files: Vec<Entry> = (0..200).map(|i| file(&format!("f{i}"), i)).collect();
        let n = node(files);
        let p = LayoutParams::default();
        let out = layout(&n, &p);
        for b in &out.blocks {
            let dist = (b.position.x.powi(2) + b.position.z.powi(2)).sqrt();
            assert!(
                dist <= out.platform_radius + 1e-3,
                "block at {dist} escaped platform radius {}",
                out.platform_radius
            );
        }
    }

    #[test]
    fn taller_blocks_for_bigger_files() {
        let p = LayoutParams::default();
        assert!(block_height(0, &p) < block_height(1_000, &p));
        assert!(block_height(1_000, &p) < block_height(1_000_000, &p));
    }

    #[test]
    fn block_height_is_capped() {
        let p = LayoutParams::default();
        assert!(block_height(u64::MAX, &p) <= p.max_block_height + 1e-3);
    }

    #[test]
    fn radius_grows_with_children() {
        let p = LayoutParams::default();
        let small = layout(&node(vec![file("a", 1)]), &p).platform_radius;
        let big_children: Vec<Entry> = (0..100).map(|i| file(&format!("f{i}"), 1)).collect();
        let big = layout(&node(big_children), &p).platform_radius;
        assert!(big > small);
    }

    #[test]
    fn deterministic() {
        let n = node(vec![dir("a"), file("x", 5), file("y", 99)]);
        let p = LayoutParams::default();
        assert_eq!(layout(&n, &p), layout(&n, &p));
    }

    #[test]
    fn subdirs_placed_outside_parent_platform() {
        let n = node(vec![dir("a"), dir("b"), dir("c")]);
        let p = LayoutParams::default();
        let out = layout(&n, &p);
        for s in &out.subdirs {
            let dist = (s.center.x.powi(2) + s.center.z.powi(2)).sqrt();
            assert!(
                dist > out.platform_radius,
                "child platform overlaps parent"
            );
        }
    }
}
