//! Solid lattice structure generation, adjacency checks, and role coloring.

use crate::config::{
    BlockConfig, GridPos, ShapePreset, COLOR_CUT_EDGE, COLOR_STRUCTURE, COLOR_TOP, COLOR_WALL,
};
use crate::grid::CellGrid;
use crate::lattice::{cavity_profile, grid_to_world};

/// Visual role of a solid block node (controls coloring and cutaway visibility).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SolidRole {
    Structure,
    Wall,
    Top,
    CutEdge,
}

/// A single static sphere belonging to the solid block surrounding the cavity.
#[derive(Clone, Copy, Debug)]
pub struct SolidNode {
    pub pos: GridPos,
    pub world: [f32; 3],
    pub color_hex: u32,
    pub role: SolidRole,
    pub is_cut_edge: bool,
    pub is_top_clickable: bool,
}

impl SolidNode {
    #[must_use]
    pub const fn is_outer_shell(&self) -> bool {
        matches!(self.role, SolidRole::Structure)
    }
}

/// Checks whether any of the 27 cells in the 3x3x3 neighborhood of `(x, y, z)` is cavity.
#[inline]
fn is_adjacent_to_cavity(grid: &CellGrid, x: i32, y: i32, z: i32) -> bool {
    for dz in -1..=1 {
        for dy in -1..=1 {
            for dx in -1..=1 {
                if grid.is_cavity(x + dx, y + dy, z + dz) {
                    return true;
                }
            }
        }
    }
    false
}

/// Collects all solid structure spheres with their world positions and exact role colors,
/// matching `js/structure.js` node-for-node.
#[must_use]
pub fn build_solid_nodes(block: BlockConfig, grid: &CellGrid) -> Vec<SolidNode> {
    let mut nodes = Vec::with_capacity((block.width * block.height * block.depth) as usize);
    for z in 0..block.depth {
        let profile = cavity_profile(block, z);
        for y in 0..block.height {
            let yf = f64::from(y);
            for x in 0..block.width {
                if grid.is_cavity(x, y, z) {
                    continue;
                }
                let dx = (f64::from(x) - profile.center_x).abs();
                if yf > profile.center_y && dx < profile.radius + 0.5 {
                    continue;
                }
                let is_cut_edge = yf > profile.center_y
                    && dx >= profile.radius + 0.5
                    && dx <= profile.radius + 1.5;

                let mut color_hex = COLOR_STRUCTURE;
                let mut role = SolidRole::Structure;
                if is_adjacent_to_cavity(grid, x, y, z) {
                    color_hex = COLOR_WALL;
                    role = SolidRole::Wall;
                }
                let is_top_clickable = y >= block.height - 2;
                if is_top_clickable {
                    color_hex = COLOR_TOP;
                    role = SolidRole::Top;
                }
                if is_cut_edge {
                    color_hex = COLOR_CUT_EDGE;
                    role = SolidRole::CutEdge;
                }

                nodes.push(SolidNode {
                    pos: GridPos::new(x, y, z),
                    world: grid_to_world(x, y, z).to_f32(),
                    color_hex,
                    role,
                    is_cut_edge,
                    is_top_clickable,
                });
            }
        }
    }
    nodes
}

/// Collects solid structure spheres aware of the configured `ShapePreset` (S#31).
/// Delegates identically to `build_solid_nodes` for `ShapePreset::DefaultTunnel`.
#[must_use]
pub fn build_solid_nodes_for_shape(
    block: BlockConfig,
    grid: &CellGrid,
    shape: ShapePreset,
) -> Vec<SolidNode> {
    if matches!(shape, ShapePreset::DefaultTunnel) {
        return build_solid_nodes(block, grid);
    }

    let mut nodes = Vec::with_capacity((block.width * block.height * block.depth) as usize);
    for z in 0..block.depth {
        for y in 0..block.height {
            for x in 0..block.width {
                if grid.is_cavity(x, y, z) {
                    continue;
                }
                let mut color_hex = COLOR_STRUCTURE;
                let mut role = SolidRole::Structure;
                if is_adjacent_to_cavity(grid, x, y, z) {
                    color_hex = COLOR_WALL;
                    role = SolidRole::Wall;
                }
                let is_top_clickable = y >= block.height - 2;
                if is_top_clickable {
                    color_hex = COLOR_TOP;
                    role = SolidRole::Top;
                }
                nodes.push(SolidNode {
                    pos: GridPos::new(x, y, z),
                    world: grid_to_world(x, y, z).to_f32(),
                    color_hex,
                    role,
                    is_cut_edge: false,
                    is_top_clickable,
                });
            }
        }
    }
    nodes
}
