//! TreeV layout: map a whole [`FsTree`] onto 3D space as the classic fsn
//! "receding rows of pedestals."
//!
//! ## The metaphor
//! - **Directory** → a flat **rectangular pedestal**, sized to hold its file
//!   grid with a rim to spare.
//! - **File** → a **block** standing on its directory's pedestal, arranged in a
//!   near-square **grid**. Height encodes size (log-scaled); footprint is
//!   constant. (Contrast the single-level layout's phyllotaxis disc.)
//! - **Hierarchy** → a **tidy tree**: breadth spreads along **X**, depth recedes
//!   along **+Z** (into the screen), and every parent is centered over its
//!   children. Subtrees never overlap because each is allotted its own measured
//!   width. Viewed from a low angle down +Z, this reads as the film's corridor
//!   of platforms marching to a vanishing point.
//!
//! Determinism: identical input always yields identical output (the source
//! [`FsTree`] is already deterministically ordered), so the scene never jitters
//! and the layout is snapshot-testable.

use std::path::PathBuf;
use std::time::SystemTime;

use fsn_core::FsTree;

use crate::Vec3;

/// Tunable constants for the tree layout. [`TreeParams::default`] is sensible.
#[derive(Debug, Clone, Copy)]
pub struct TreeParams {
    /// Side length of a (square) file block's footprint.
    pub block_footprint: f32,
    /// Gap between adjacent file blocks in the grid.
    pub block_gap: f32,
    /// Bare rim left around the file grid on a pedestal.
    pub grid_margin: f32,
    /// Smallest a pedestal half-extent can be (so childless/empty dirs still
    /// have something to stand on and branch from).
    pub min_half_extent: f32,
    /// Vertical thickness of a pedestal slab.
    pub pedestal_thickness: f32,
    /// Horizontal gap between sibling subtrees.
    pub sibling_gap: f32,
    /// Center-to-center Z distance between successive depth levels.
    pub layer_pitch: f32,
    /// Never fan more than this many child directories from one pedestal; the
    /// rest are elided (parent flagged truncated) so a directory with hundreds
    /// of subdirs — think `.git/objects` — can't blow the tree out sideways.
    pub max_children_per_node: usize,
    /// Minimum block height (a zero-byte file is still visible).
    pub min_block_height: f32,
    /// Block height added per order of magnitude of file size.
    pub height_per_decade: f32,
    /// Hard cap on block height so a huge file can't become a skyscraper.
    pub max_block_height: f32,
    /// Never draw more than this many file blocks on one pedestal (keeps a
    /// 100k-file directory from ballooning its pedestal and the scene).
    pub max_files_per_pedestal: usize,
}

impl Default for TreeParams {
    fn default() -> Self {
        Self {
            block_footprint: 0.7,
            block_gap: 0.35,
            grid_margin: 0.9,
            min_half_extent: 1.6,
            pedestal_thickness: 0.5,
            sibling_gap: 2.5,
            layer_pitch: 14.0,
            max_children_per_node: 18,
            min_block_height: 0.3,
            height_per_decade: 0.35,
            max_block_height: 4.0,
            max_files_per_pedestal: 64,
        }
    }
}

/// One file block placed on a pedestal, carrying the metadata the renderer needs
/// for coloring, labels, hover and search (so the scene never has to re-walk the
/// source [`FsTree`] in lock-step with the layout).
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedFile {
    /// Center of the block's footprint, on the pedestal's top face.
    pub position: Vec3,
    pub height: f32,
    pub footprint: f32,
    pub name: String,
    pub size: u64,
    pub ext: Option<String>,
    pub modified: Option<SystemTime>,
}

/// One directory pedestal placed in the tree.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedNode {
    pub path: PathBuf,
    pub name: String,
    /// Pedestal center. Top face is at `center.y + thickness * 0.5`.
    pub center: Vec3,
    pub half_x: f32,
    pub half_z: f32,
    pub thickness: f32,
    pub depth: usize,
    /// Index into [`TreeLayout::nodes`] of the parent, or `None` for the root.
    pub parent: Option<usize>,
    pub files: Vec<PlacedFile>,
    /// Files that existed beyond [`TreeParams::max_files_per_pedestal`] and were
    /// not placed.
    pub hidden_files: usize,
    /// Subdirectories existed that weren't scanned (the source was bounded).
    pub truncated: bool,
}

impl PlacedNode {
    /// Y of the pedestal's top face — where blocks and labels sit.
    pub fn top_y(&self) -> f32 {
        self.center.y + self.thickness * 0.5
    }
}

/// The full spatial description of a scanned subtree.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TreeLayout {
    /// Pre-order (parent before children); index 0 is the root.
    pub nodes: Vec<PlacedNode>,
    /// Axis-aligned bounds over every pedestal (and block tops), for framing.
    pub min: Vec3,
    pub max: Vec3,
}

impl TreeLayout {
    /// Endpoints of the connector from a node to its parent: `(from, to)` on the
    /// facing edges of the two pedestals' top faces. `None` for the root.
    pub fn connector(&self, child_idx: usize) -> Option<(Vec3, Vec3)> {
        let child = &self.nodes[child_idx];
        let parent = &self.nodes[child.parent?];
        // Parent's far (+Z) edge center → child's near (−Z) edge center.
        let from = Vec3::new(parent.center.x, parent.top_y(), parent.center.z + parent.half_z);
        let to = Vec3::new(child.center.x, child.top_y(), child.center.z - child.half_z);
        Some((from, to))
    }
}

/// Map a file size (bytes) to a block height, log-scaled and capped.
fn block_height(size: u64, p: &TreeParams) -> f32 {
    // log10(size + 1): 0 for empty, ~3 for 1 KB, ~6 for 1 MB, ~9 for 1 GB.
    let decades = (size as f64 + 1.0).log10() as f32;
    (p.min_block_height + p.height_per_decade * decades).min(p.max_block_height)
}

/// Grid geometry for `n` file blocks: `(half_x, half_z, cols, rows)`.
fn grid_dims(n: usize, p: &TreeParams) -> (f32, f32, usize, usize) {
    if n == 0 {
        return (p.min_half_extent, p.min_half_extent, 0, 0);
    }
    let cols = (n as f32).sqrt().ceil() as usize;
    let rows = n.div_ceil(cols);
    let cell = p.block_footprint + p.block_gap;
    let hx = (cols as f32 * cell * 0.5 + p.grid_margin).max(p.min_half_extent);
    let hz = (rows as f32 * cell * 0.5 + p.grid_margin).max(p.min_half_extent);
    (hx, hz, cols, rows)
}

/// The child directories actually drawn from a node (capped for width).
fn shown_dirs<'a>(node: &'a FsTree, p: &TreeParams) -> &'a [FsTree] {
    let n = node.dirs.len().min(p.max_children_per_node);
    &node.dirs[..n]
}

/// The X-width a subtree needs: the wider of its own pedestal and the packed
/// span of its (capped) children.
fn measure(node: &FsTree, p: &TreeParams) -> f32 {
    let nf = node.files.len().min(p.max_files_per_pedestal);
    let (hx, _, _, _) = grid_dims(nf, p);
    let self_w = 2.0 * hx;
    let dirs = shown_dirs(node, p);
    if dirs.is_empty() {
        return self_w;
    }
    let children_w: f32 =
        dirs.iter().map(|c| measure(c, p)).sum::<f32>() + p.sibling_gap * (dirs.len() - 1) as f32;
    self_w.max(children_w)
}

/// Lay a full subtree out, root pedestal centered at the origin.
pub fn layout_tree(tree: &FsTree, p: &TreeParams) -> TreeLayout {
    let mut nodes = Vec::new();
    place(tree, 0.0, 0, None, &mut nodes, p);

    // Bounds over every pedestal footprint and block top.
    let mut min = Vec3::new(f32::MAX, 0.0, f32::MAX);
    let mut max = Vec3::new(f32::MIN, 0.0, f32::MIN);
    for node in &nodes {
        min.x = min.x.min(node.center.x - node.half_x);
        max.x = max.x.max(node.center.x + node.half_x);
        min.z = min.z.min(node.center.z - node.half_z);
        max.z = max.z.max(node.center.z + node.half_z);
        for f in &node.files {
            max.y = max.y.max(f.position.y + f.height);
        }
    }
    if nodes.is_empty() {
        min = Vec3::default();
        max = Vec3::default();
    }
    TreeLayout { nodes, min, max }
}

/// Recursively place `node` at X=`cx`, depth `depth`, then its children centered
/// beneath it. Returns nothing; appends to `out` in pre-order.
fn place(node: &FsTree, cx: f32, depth: usize, parent: Option<usize>, out: &mut Vec<PlacedNode>, p: &TreeParams) {
    let total_files = node.files.len();
    let nf = total_files.min(p.max_files_per_pedestal);
    let (half_x, half_z, cols, rows) = grid_dims(nf, p);
    let cz = depth as f32 * p.layer_pitch;
    let top = p.pedestal_thickness * 0.5;

    // File blocks in a centered near-square grid on the pedestal top.
    let cell = p.block_footprint + p.block_gap;
    let mut files = Vec::with_capacity(nf);
    for (i, file) in node.files.iter().take(nf).enumerate() {
        let c = i % cols;
        let r = i / cols;
        let x = cx + (c as f32 - (cols as f32 - 1.0) * 0.5) * cell;
        let z = cz + (r as f32 - (rows as f32 - 1.0) * 0.5) * cell;
        files.push(PlacedFile {
            position: Vec3::new(x, top, z),
            height: block_height(file.size, p),
            footprint: p.block_footprint,
            name: file.name.clone(),
            size: file.size,
            ext: file.ext.clone(),
            modified: file.modified,
        });
    }

    let idx = out.len();
    out.push(PlacedNode {
        path: node.path.clone(),
        name: node.name.clone(),
        center: Vec3::new(cx, 0.0, cz),
        half_x,
        half_z,
        thickness: p.pedestal_thickness,
        depth,
        parent,
        files,
        hidden_files: total_files - nf,
        // Flagged if the source was cut off, or if we're eliding children here.
        truncated: node.truncated || node.dirs.len() > p.max_children_per_node,
    });

    let dirs = shown_dirs(node, p);
    if dirs.is_empty() {
        return;
    }
    // Center the children's packed span under this pedestal.
    let widths: Vec<f32> = dirs.iter().map(|c| measure(c, p)).collect();
    let total: f32 = widths.iter().sum::<f32>() + p.sibling_gap * (dirs.len() - 1) as f32;
    let mut left = cx - total * 0.5;
    for (child, w) in dirs.iter().zip(&widths) {
        let child_cx = left + w * 0.5;
        place(child, child_cx, depth + 1, Some(idx), out, p);
        left += w + p.sibling_gap;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fsn_core::FileEntry;

    fn file(name: &str, size: u64) -> FileEntry {
        FileEntry {
            path: PathBuf::from(name),
            name: name.to_string(),
            size,
            ext: None,
            modified: None,
        }
    }

    fn tree(name: &str, files: Vec<FileEntry>, dirs: Vec<FsTree>) -> FsTree {
        FsTree {
            path: PathBuf::from(name),
            name: name.to_string(),
            files,
            dirs,
            truncated: false,
        }
    }

    #[test]
    fn root_at_origin_children_recede_in_z() {
        let t = tree(
            "root",
            vec![file("a", 1)],
            vec![tree("child", vec![file("b", 2)], vec![])],
        );
        let out = layout_tree(&t, &TreeParams::default());
        assert_eq!(out.nodes.len(), 2);
        assert_eq!(out.nodes[0].center.x, 0.0);
        assert_eq!(out.nodes[0].center.z, 0.0);
        // Child sits one layer deeper (+Z).
        assert!(out.nodes[1].center.z > out.nodes[0].center.z);
        assert_eq!(out.nodes[1].parent, Some(0));
    }

    #[test]
    fn parent_centered_over_two_children() {
        let t = tree(
            "root",
            vec![],
            vec![
                tree("a", vec![], vec![]),
                tree("b", vec![], vec![]),
            ],
        );
        let out = layout_tree(&t, &TreeParams::default());
        let (a, b) = (&out.nodes[1], &out.nodes[2]);
        // Two children straddle the parent's X (which is 0).
        assert!(a.center.x < 0.0 && b.center.x > 0.0);
        assert!((a.center.x + b.center.x).abs() < 1e-3, "children symmetric about parent");
    }

    #[test]
    fn siblings_do_not_overlap_in_x() {
        // Give one child a big subtree so widths differ; they must still be
        // pushed apart enough not to overlap.
        let big = tree(
            "big",
            vec![],
            vec![tree("g1", vec![], vec![]), tree("g2", vec![], vec![])],
        );
        let t = tree("root", vec![], vec![big, tree("small", vec![], vec![])]);
        let out = layout_tree(&t, &TreeParams::default());
        // Find the two depth-1 nodes.
        let d1: Vec<&PlacedNode> = out.nodes.iter().filter(|n| n.depth == 1).collect();
        assert_eq!(d1.len(), 2);
        let gap = (d1[0].center.x - d1[1].center.x).abs();
        assert!(gap >= d1[0].half_x + d1[1].half_x, "sibling pedestals overlap");
    }

    #[test]
    fn file_blocks_stay_on_pedestal() {
        let files: Vec<FileEntry> = (0..40).map(|i| file(&format!("f{i}"), i)).collect();
        let t = tree("root", files, vec![]);
        let out = layout_tree(&t, &TreeParams::default());
        let n = &out.nodes[0];
        for f in &n.files {
            assert!((f.position.x - n.center.x).abs() <= n.half_x + 1e-3);
            assert!((f.position.z - n.center.z).abs() <= n.half_z + 1e-3);
        }
    }

    #[test]
    fn caps_files_per_pedestal() {
        let files: Vec<FileEntry> = (0..500).map(|i| file(&format!("f{i}"), 1)).collect();
        let p = TreeParams::default();
        let t = tree("root", files, vec![]);
        let out = layout_tree(&t, &p);
        assert_eq!(out.nodes[0].files.len(), p.max_files_per_pedestal);
        assert_eq!(out.nodes[0].hidden_files, 500 - p.max_files_per_pedestal);
    }

    #[test]
    fn connector_links_facing_edges() {
        let t = tree("root", vec![], vec![tree("c", vec![], vec![])]);
        let out = layout_tree(&t, &TreeParams::default());
        let (from, to) = out.connector(1).expect("child has a connector");
        assert!(to.z > from.z, "connector runs from parent front to child back");
        assert!(out.connector(0).is_none(), "root has no connector");
    }

    #[test]
    fn deterministic() {
        let t = tree(
            "root",
            vec![file("a", 5), file("b", 9)],
            vec![tree("c", vec![file("d", 1)], vec![])],
        );
        let p = TreeParams::default();
        assert_eq!(layout_tree(&t, &p), layout_tree(&t, &p));
    }
}
