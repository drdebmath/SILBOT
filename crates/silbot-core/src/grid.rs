//! Flat dense 3D grid replacing JS string-keyed `Set`/`Map` structures.
//!
//! All hot-path queries (`is_cavity`, `is_wall`, `occupant`, `visited`) compile
//! down to a single bounds check and array index with zero hashing or heap allocation.

use crate::config::{BlockConfig, Extent, GridPos, MAX_GRID_CELLS};

pub const NO_AGENT: u32 = u32::MAX;
pub const INVALID_CELL: u32 = u32::MAX;

const FLAG_CAVITY: u8 = 1 << 0;
const FLAG_WALL: u8 = 1 << 1;
const FLAG_HOLE_BOUNDARY: u8 = 1 << 2;

/// Dense bounding-box indexed 3D lattice state.
#[derive(Clone, Debug)]
pub struct CellGrid {
    min_x: i32,
    min_y: i32,
    min_z: i32,
    size_x: i32,
    size_y: i32,
    size_z: i32,
    stride_y: usize,
    stride_z: usize,
    flags: Vec<u8>,
    occupant: Vec<u32>,
    visit_stamp: Vec<u32>,
    visit_gen: u32,
    cavity_count: usize,
    occupied_count: usize,
}

impl CellGrid {
    /// Constructs a padded dense grid covering `block` and all `cavity_cells`.
    ///
    /// # Panics
    /// Panics when the grid would be larger than [`MAX_GRID_CELLS`]; validate the request with
    /// [`crate::config::validate_request`] (or use [`Self::try_new`]) first.
    #[must_use]
    pub fn new(block: BlockConfig, cavity_cells: &[GridPos]) -> Self {
        Self::try_new(block, cavity_cells).unwrap_or_else(|e| panic!("invalid grid: {e}"))
    }

    /// As [`Self::new`], but refuses a grid over [`MAX_GRID_CELLS`] cells instead of allocating it.
    /// The bounds are measured in `i64`, so no coordinate can overflow while they are.
    ///
    /// # Errors
    /// Returns the size the grid would have when it is over the limit.
    pub fn try_new(block: BlockConfig, cavity_cells: &[GridPos]) -> Result<Self, String> {
        let mut extent = Extent::of_block(block);
        for &c in cavity_cells {
            extent.include_cell([c.x, c.y, c.z]);
        }
        // Pad generously so neighbor probes (dx/dy/dz in -1..=1) and funnel feed
        // heights (y + 2) always land cleanly inside the dense array.
        let padded = extent.padded();
        let volume = padded.volume().unwrap_or(u64::MAX);
        if volume > MAX_GRID_CELLS {
            return Err(format!(
                "the grid would hold {volume} cells (limit {MAX_GRID_CELLS})"
            ));
        }
        // The volume check bounds every side, so the casts below cannot truncate.
        #[allow(clippy::cast_possible_truncation)]
        let at = |axis: usize| {
            (
                padded.min[axis] as i32,
                (padded.max[axis] - padded.min[axis]).max(1) as i32,
            )
        };
        let (min_x, size_x) = at(0);
        let (min_y, size_y) = at(1);
        let (min_z, size_z) = at(2);
        let stride_y = size_x as usize;
        let stride_z = stride_y * (size_y as usize);
        let total = stride_z * (size_z as usize);

        let mut grid = Self {
            min_x,
            min_y,
            min_z,
            size_x,
            size_y,
            size_z,
            stride_y,
            stride_z,
            flags: vec![0; total],
            occupant: vec![NO_AGENT; total],
            visit_stamp: vec![0; total],
            visit_gen: 0,
            cavity_count: 0,
            occupied_count: 0,
        };

        for &c in cavity_cells {
            grid.set_cavity(c.x, c.y, c.z);
        }
        Ok(grid)
    }

    /// Ensures `(x, y, z)` and its immediate neighborhood fit inside the grid,
    /// reallocating only if a dynamic funnel is placed outside initial bounds.
    /// Returns `false` (and changes nothing) when that would make the grid larger than
    /// [`MAX_GRID_CELLS`].
    pub fn ensure_contains(&mut self, x: i32, y: i32, z: i32) -> bool {
        let need_min_x = i64::from(x) - 2;
        let need_max_x = i64::from(x) + 3;
        let need_min_y = i64::from(y) - 2;
        let need_max_y = i64::from(y) + 5;
        let need_min_z = i64::from(z) - 2;
        let need_max_z = i64::from(z) + 3;

        let (cur_min_x, cur_min_y, cur_min_z) = (
            i64::from(self.min_x),
            i64::from(self.min_y),
            i64::from(self.min_z),
        );
        let cur_max_x = cur_min_x + i64::from(self.size_x);
        let cur_max_y = cur_min_y + i64::from(self.size_y);
        let cur_max_z = cur_min_z + i64::from(self.size_z);

        if need_min_x >= cur_min_x
            && need_max_x <= cur_max_x
            && need_min_y >= cur_min_y
            && need_max_y <= cur_max_y
            && need_min_z >= cur_min_z
            && need_max_z <= cur_max_z
        {
            return true;
        }

        let grown = Extent {
            min: [
                cur_min_x.min(need_min_x),
                cur_min_y.min(need_min_y),
                cur_min_z.min(need_min_z),
            ],
            max: [
                cur_max_x.max(need_max_x),
                cur_max_y.max(need_max_y),
                cur_max_z.max(need_max_z),
            ],
        };
        if grown.volume().is_none_or(|v| v > MAX_GRID_CELLS) {
            return false;
        }
        // Bounded by the volume check above (each side is under MAX_GRID_CELLS).
        #[allow(clippy::cast_possible_truncation)]
        let (new_min_x, new_min_y, new_min_z) = (
            grown.min[0] as i32,
            grown.min[1] as i32,
            grown.min[2] as i32,
        );
        #[allow(clippy::cast_possible_truncation)]
        let (new_size_x, new_size_y, new_size_z) = (
            (grown.max[0] - grown.min[0]) as i32,
            (grown.max[1] - grown.min[1]) as i32,
            (grown.max[2] - grown.min[2]) as i32,
        );
        let new_stride_y = new_size_x as usize;
        let new_stride_z = new_stride_y * (new_size_y as usize);
        let total = new_stride_z * (new_size_z as usize);

        let mut new_flags = vec![0u8; total];
        let mut new_occupant = vec![NO_AGENT; total];

        for oz in 0..self.size_z {
            for oy in 0..self.size_y {
                for ox in 0..self.size_x {
                    let old_idx = (oz as usize) * self.stride_z
                        + (oy as usize) * self.stride_y
                        + (ox as usize);
                    let wx = self.min_x + ox;
                    let wy = self.min_y + oy;
                    let wz = self.min_z + oz;
                    let nx = (wx - new_min_x) as usize;
                    let ny = (wy - new_min_y) as usize;
                    let nz = (wz - new_min_z) as usize;
                    let new_idx = nz * new_stride_z + ny * new_stride_y + nx;
                    new_flags[new_idx] = self.flags[old_idx];
                    new_occupant[new_idx] = self.occupant[old_idx];
                }
            }
        }

        self.min_x = new_min_x;
        self.min_y = new_min_y;
        self.min_z = new_min_z;
        self.size_x = new_size_x;
        self.size_y = new_size_y;
        self.size_z = new_size_z;
        self.stride_y = new_stride_y;
        self.stride_z = new_stride_z;
        self.flags = new_flags;
        self.occupant = new_occupant;
        self.visit_stamp = vec![0; total];
        self.visit_gen = 0;
        true
    }

    #[inline]
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn cell_index(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        let lx = x.wrapping_sub(self.min_x);
        let ly = y.wrapping_sub(self.min_y);
        let lz = z.wrapping_sub(self.min_z);
        if lx < 0 || ly < 0 || lz < 0 || lx >= self.size_x || ly >= self.size_y || lz >= self.size_z
        {
            return None;
        }
        Some((lz as usize) * self.stride_z + (ly as usize) * self.stride_y + (lx as usize))
    }

    #[inline]
    #[must_use]
    pub fn is_cavity(&self, x: i32, y: i32, z: i32) -> bool {
        self.cell_index(x, y, z)
            .is_some_and(|i| (self.flags[i] & FLAG_CAVITY) != 0)
    }

    #[inline]
    pub fn set_cavity(&mut self, x: i32, y: i32, z: i32) {
        if let Some(i) = self.cell_index(x, y, z) {
            if (self.flags[i] & FLAG_CAVITY) == 0 {
                self.flags[i] |= FLAG_CAVITY;
                self.cavity_count += 1;
            }
        }
    }

    #[inline]
    pub fn remove_cavity(&mut self, x: i32, y: i32, z: i32) {
        if let Some(i) = self.cell_index(x, y, z) {
            if (self.flags[i] & FLAG_CAVITY) != 0 {
                self.flags[i] &= !FLAG_CAVITY;
                self.cavity_count -= 1;
            }
        }
    }

    #[inline]
    #[must_use]
    pub fn is_wall(&self, x: i32, y: i32, z: i32) -> bool {
        self.cell_index(x, y, z)
            .is_some_and(|i| (self.flags[i] & FLAG_WALL) != 0)
    }

    #[inline]
    pub fn set_wall(&mut self, x: i32, y: i32, z: i32) {
        if let Some(i) = self.cell_index(x, y, z) {
            self.flags[i] |= FLAG_WALL;
        }
    }

    #[inline]
    #[must_use]
    pub fn is_hole_boundary(&self, x: i32, y: i32, z: i32) -> bool {
        self.cell_index(x, y, z)
            .is_some_and(|i| (self.flags[i] & FLAG_HOLE_BOUNDARY) != 0)
    }

    #[inline]
    pub fn set_hole_boundary(&mut self, x: i32, y: i32, z: i32) {
        if let Some(i) = self.cell_index(x, y, z) {
            self.flags[i] |= FLAG_HOLE_BOUNDARY;
        }
    }

    #[inline]
    #[must_use]
    pub fn occupant(&self, x: i32, y: i32, z: i32) -> u32 {
        self.cell_index(x, y, z)
            .map_or(NO_AGENT, |i| self.occupant[i])
    }

    #[inline]
    pub fn set_occupant(&mut self, x: i32, y: i32, z: i32, agent_id: u32) {
        if let Some(i) = self.cell_index(x, y, z) {
            if self.occupant[i] == NO_AGENT && agent_id != NO_AGENT {
                self.occupied_count += 1;
            } else if self.occupant[i] != NO_AGENT && agent_id == NO_AGENT {
                self.occupied_count -= 1;
            }
            self.occupant[i] = agent_id;
        }
    }

    #[inline]
    pub fn clear_occupant_if(&mut self, x: i32, y: i32, z: i32, expected_agent_id: u32) {
        if let Some(i) = self.cell_index(x, y, z) {
            if self.occupant[i] == expected_agent_id {
                self.occupant[i] = NO_AGENT;
                self.occupied_count -= 1;
            }
        }
    }

    /// Starts a fresh O(1) cycle-detection traversal for `trigger_push`.
    #[inline]
    pub fn begin_visit(&mut self) {
        self.visit_gen = self.visit_gen.wrapping_add(1);
        if self.visit_gen == 0 {
            self.visit_stamp.fill(0);
            self.visit_gen = 1;
        }
    }

    /// Marks `(x, y, z)` visited in the current traversal; returns `false` if already visited.
    #[inline]
    pub fn mark_visited(&mut self, x: i32, y: i32, z: i32) -> bool {
        let Some(i) = self.cell_index(x, y, z) else {
            return false;
        };
        if self.visit_stamp[i] == self.visit_gen {
            return false;
        }
        self.visit_stamp[i] = self.visit_gen;
        true
    }

    #[inline]
    #[must_use]
    pub const fn cavity_count(&self) -> usize {
        self.cavity_count
    }

    #[inline]
    #[must_use]
    pub const fn occupied_count(&self) -> usize {
        self.occupied_count
    }

    /// Collects all coordinates currently flagged as open cavity.
    pub fn collect_cavity_coords(&self, out: &mut Vec<GridPos>) {
        out.clear();
        out.reserve(self.cavity_count);
        for oz in 0..self.size_z {
            let z = self.min_z + oz;
            let z_off = (oz as usize) * self.stride_z;
            for oy in 0..self.size_y {
                let y = self.min_y + oy;
                let yz_off = z_off + (oy as usize) * self.stride_y;
                for ox in 0..self.size_x {
                    if (self.flags[yz_off + (ox as usize)] & FLAG_CAVITY) != 0 {
                        out.push(GridPos::new(self.min_x + ox, y, z));
                    }
                }
            }
        }
    }
}
