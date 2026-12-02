//! HCP 3D lattice coordinate transforms, 12-neighbour geometry, local orientation frames,
//! target shape builders with hole analysis, and easing curves.
//! Uses `libm` for transcendental functions so native and wasm32 stay bit-identical.

use crate::config::{lattice, BlockConfig, GridPos, OrientationModel, ShapePreset};
use crate::rng::Rng;
use std::collections::VecDeque;

/// Number of Euclidean nearest neighbours in a 3D Hexagonal Close-Packed (HCP) lattice.
pub const HCP_NEIGHBOR_COUNT: usize = 12;

/// World-space 3D vector in double precision.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Vec3 {
    #[must_use]
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    #[must_use]
    #[inline]
    pub fn distance_to(self, other: Self) -> f64 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        let dz = self.z - other.z;
        libm::sqrt(dx * dx + dy * dy + dz * dz)
    }

    #[must_use]
    #[inline]
    pub fn lerp(self, other: Self, t: f64) -> Self {
        Self {
            x: self.x + (other.x - self.x) * t,
            y: self.y + (other.y - self.y) * t,
            z: self.z + (other.z - self.z) * t,
        }
    }

    #[must_use]
    #[inline]
    #[allow(clippy::cast_possible_truncation)]
    pub const fn to_f32(self) -> [f32; 3] {
        [self.x as f32, self.y as f32, self.z as f32]
    }
}

/// Cross-section of the carved undulating cavity at depth layer `z`.
#[derive(Clone, Copy, Debug)]
pub struct CavityProfile {
    pub center_x: f64,
    pub center_y: f64,
    pub radius: f64,
}

/// Maps integer HCP lattice coordinates `(x, y, z)` to world-space `(wx, wy, wz)`.
#[must_use]
#[inline]
pub fn grid_to_world(x: i32, y: i32, z: i32) -> Vec3 {
    let mut wx = f64::from(x) * lattice::DX;
    let mut wy = f64::from(y) * lattice::DY;
    let wz = f64::from(z) * lattice::DZ;
    if y % 2 != 0 {
        wx += lattice::OFFSET_Y;
    }
    if z % 2 != 0 {
        wx += lattice::OFFSET_Z_X;
        wy += lattice::OFFSET_Z_Y;
    }
    Vec3::new(wx, wy, wz)
}

/// Returns the 12 exact unit-distance HCP neighbours of `pos` in canonical global port order:
/// - Ports `0..6`: 6 in-plane XY hexagonal neighbours in CCW order starting from `+X`.
/// - Ports `6..9`: 3 out-of-plane `+Z` neighbours.
/// - Ports `9..12`: 3 out-of-plane `-Z` neighbours.
#[must_use]
#[inline]
pub const fn hcp_neighbors(pos: GridPos) -> [GridPos; HCP_NEIGHBOR_COUNT] {
    let x = pos.x;
    let y = pos.y;
    let z = pos.z;
    let y_odd = y.rem_euclid(2) != 0;
    let z_odd = z.rem_euclid(2) != 0;

    let (ne_dx, nw_dx, sw_dx, se_dx) = if y_odd { (1, 0, 0, 1) } else { (0, -1, -1, 0) };

    let (z0_dx, z1_dx, z2_dx, z2_dy) = if z_odd {
        (0, 1, if y_odd { 1 } else { 0 }, 1)
    } else {
        (0, -1, if y_odd { 0 } else { -1 }, -1)
    };

    [
        // In-plane XY hexagonal ring (CCW)
        GridPos::new(x + 1, y, z),
        GridPos::new(x + ne_dx, y + 1, z),
        GridPos::new(x + nw_dx, y + 1, z),
        GridPos::new(x - 1, y, z),
        GridPos::new(x + sw_dx, y - 1, z),
        GridPos::new(x + se_dx, y - 1, z),
        // +Z triad
        GridPos::new(x + z0_dx, y, z + 1),
        GridPos::new(x + z1_dx, y, z + 1),
        GridPos::new(x + z2_dx, y + z2_dy, z + 1),
        // -Z triad
        GridPos::new(x + z0_dx, y, z - 1),
        GridPos::new(x + z1_dx, y, z - 1),
        GridPos::new(x + z2_dx, y + z2_dy, z - 1),
    ]
}

/// Exact opposite global HCP port involution: if `b = hcp_neighbors(a)[p]`,
/// then `hcp_neighbors(b)[hcp_opposite_port(p)] == a`.
#[must_use]
#[inline]
pub const fn hcp_opposite_port(global_port: usize) -> usize {
    match global_port {
        0 => 3,
        1 => 4,
        2 => 5,
        3 => 0,
        4 => 1,
        5 => 2,
        6 => 9,
        7 => 10,
        8 => 11,
        9 => 6,
        10 => 7,
        11 => 8,
        _ => 0,
    }
}

/// Finds the global HCP port index from `from` to `to`, if they are unit-distance HCP neighbours.
#[must_use]
pub fn hcp_port_between(from: GridPos, to: GridPos) -> Option<usize> {
    let neighbors = hcp_neighbors(from);
    neighbors.iter().position(|&n| n == to)
}

/// Per-particle local HCP coordinate frame (S#27).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LocalFrame {
    /// Cyclic port rotation offset in the hexagonal plane (`0..6`).
    pub yaw: u8,
    /// In-plane handedness: `+1` (CCW, standard) or `-1` (CW, mirrored chirality).
    pub chirality: i8,
    /// Out-of-plane hemisphere sign: `+1` (`+Z` forward) or `-1` (`-Z` forward).
    pub z_sign: i8,
}

impl Default for LocalFrame {
    fn default() -> Self {
        Self::identity()
    }
}

impl LocalFrame {
    /// Global compass & standard chirality frame.
    #[must_use]
    pub const fn identity() -> Self {
        Self {
            yaw: 0,
            chirality: 1,
            z_sign: 1,
        }
    }

    /// Deterministically samples a local HCP frame consistent with `model`.
    #[must_use]
    pub fn sample(model: OrientationModel, rng: &mut Rng) -> Self {
        match model {
            OrientationModel::Full => Self::identity(),
            OrientationModel::Direction => {
                // Shared primary direction (yaw = 0, z_sign = +1), private chirality.
                let chirality = if rng.next_sign() > 0 { 1 } else { -1 };
                Self {
                    yaw: 0,
                    chirality,
                    z_sign: 1,
                }
            }
            OrientationModel::Chirality => {
                // Shared chirality (+1), private rotation and Z-hemisphere orientation.
                #[allow(clippy::cast_possible_truncation)]
                let yaw = rng.next_index(6) as u8;
                let z_sign = if rng.next_sign() > 0 { 1 } else { -1 };
                Self {
                    yaw,
                    chirality: 1,
                    z_sign,
                }
            }
            OrientationModel::None => {
                // Fully disoriented: private rotation, chirality, and Z-hemisphere.
                #[allow(clippy::cast_possible_truncation)]
                let yaw = rng.next_index(6) as u8;
                let chirality = if rng.next_sign() > 0 { 1 } else { -1 };
                let z_sign = if rng.next_sign() > 0 { 1 } else { -1 };
                Self {
                    yaw,
                    chirality,
                    z_sign,
                }
            }
        }
    }

    /// Maps a particle's local HCP port (`0..12`) to the canonical global HCP port (`0..12`).
    #[must_use]
    #[inline]
    pub const fn local_to_global_port(self, local_port: usize) -> usize {
        let yaw = self.yaw as i32;
        let chi = self.chirality as i32;
        if local_port < 6 {
            let p = local_port as i32;
            (yaw + chi * p).rem_euclid(6) as usize
        } else {
            let is_plus_z = local_port < 9;
            let k = if is_plus_z {
                (local_port - 6) as i32
            } else {
                (local_port - 9) as i32
            };
            let global_plus_z = if self.z_sign >= 0 {
                is_plus_z
            } else {
                !is_plus_z
            };
            let base = if global_plus_z { 6 } else { 9 };
            let idx = (yaw + chi * k).rem_euclid(3) as usize;
            base + idx
        }
    }

    /// Exact inverse of `local_to_global_port`: maps global port (`0..12`) to local port (`0..12`).
    #[must_use]
    #[inline]
    pub const fn global_to_local_port(self, global_port: usize) -> usize {
        let yaw = self.yaw as i32;
        let chi = self.chirality as i32;
        if global_port < 6 {
            let g = global_port as i32;
            (chi * (g - yaw)).rem_euclid(6) as usize
        } else {
            let is_plus_z = global_port < 9;
            let g_idx = if is_plus_z {
                (global_port - 6) as i32
            } else {
                (global_port - 9) as i32
            };
            let local_plus_z = if self.z_sign >= 0 {
                is_plus_z
            } else {
                !is_plus_z
            };
            let base = if local_plus_z { 6 } else { 9 };
            let idx = (chi * (g_idx - yaw)).rem_euclid(3) as usize;
            base + idx
        }
    }

    /// Returns the 12 HCP neighbours of `pos` ordered by this particle's local ports `0..12`.
    #[must_use]
    pub fn local_neighbors(self, pos: GridPos) -> [GridPos; HCP_NEIGHBOR_COUNT] {
        let global = hcp_neighbors(pos);
        let mut out = [pos; HCP_NEIGHBOR_COUNT];
        for (local_port, slot) in out.iter_mut().enumerate() {
            *slot = global[self.local_to_global_port(local_port)];
        }
        out
    }
}

/// Cubic ease-in-out curve in `[0.0, 1.0]`.
#[must_use]
#[inline]
pub fn ease_in_out_cubic(t: f64) -> f64 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        let u = -2.0 * t + 2.0;
        1.0 - (u * u * u) / 2.0
    }
}

/// Undulating cavity centerline and radius at depth slice `z`.
#[must_use]
#[inline]
pub fn cavity_profile(block: BlockConfig, z: i32) -> CavityProfile {
    let zf = f64::from(z);
    CavityProfile {
        center_x: f64::from(block.width) / 2.0 + libm::sin(zf * 0.25) * 1.5,
        center_y: f64::from(block.height) / 2.0 + libm::cos(zf * 0.2) * 1.0,
        radius: 2.2 + libm::sin(zf * 0.4) * 0.6,
    }
}

/// Returns `true` if lattice coordinate `(x, y, z)` lies inside the open cavity or top shaft.
#[must_use]
#[inline]
pub fn is_cavity(block: BlockConfig, x: i32, y: i32, z: i32) -> bool {
    if x <= 1 || x >= block.width - 2 || y <= 1 {
        return false;
    }
    let profile = cavity_profile(block, z);
    let dx = (f64::from(x) - profile.center_x).abs();
    let dy = f64::from(y) - profile.center_y;
    let in_sphere = libm::sqrt(dx * dx + dy * dy) < profile.radius;
    let in_shaft = f64::from(y) > profile.center_y && dx < profile.radius + 0.5 && y < block.height;
    in_sphere || in_shaft
}

/// Builds the default cavity cell list and sorted `z == 0` entry nodes.
#[must_use]
pub fn build_default_cavity(block: BlockConfig) -> (Vec<GridPos>, Vec<GridPos>) {
    let mut cavity = Vec::with_capacity(1200);
    let mut entry_nodes = Vec::new();
    for z in 0..block.depth {
        for y in 0..block.height {
            for x in 0..block.width {
                if !is_cavity(block, x, y, z) {
                    continue;
                }
                let pos = GridPos::new(x, y, z);
                cavity.push(pos);
                if z == 0 {
                    entry_nodes.push(pos);
                }
            }
        }
    }
    entry_nodes.sort_by_key(|n| n.x);
    (cavity, entry_nodes)
}

/// Builds the target cavity cells for a given `ShapePreset` (S#31).
#[must_use]
pub fn build_shape_cavity(block: BlockConfig, shape: ShapePreset) -> (Vec<GridPos>, Vec<GridPos>) {
    match shape {
        ShapePreset::DefaultTunnel => build_default_cavity(block),
        ShapePreset::SimplyConnectedBox => {
            let x0 = 3.min(block.width - 2).max(1);
            let x1 = (block.width - 4).max(x0);
            let y0 = 2.min(block.height - 2).max(1);
            let y1 = (block.height - 3).max(y0);
            let z0 = 2.min(block.depth - 2).max(0);
            let z1 = (z0 + 7).min(block.depth - 2).max(z0);
            collect_box_cavity(x0..=x1, y0..=y1, z0..=z1, |_, _, _| true)
        }
        ShapePreset::HollowRing => {
            // A 3D hollow ring cavity surrounding a single solid interior pillar.
            let x0 = 2.min(block.width - 2).max(1);
            let x1 = (block.width - 3).max(x0 + 4).min(block.width - 2);
            let y0 = 2.min(block.height - 2).max(1);
            let y1 = (block.height - 3).max(y0 + 2).min(block.height - 2);
            let z0 = 2.min(block.depth - 2).max(0);
            let z1 = (z0 + 8).min(block.depth - 2).max(z0 + 4);
            let cx = (x0 + x1) / 2;
            let cz = (z0 + z1) / 2;
            collect_box_cavity(x0..=x1, y0..=y1, z0..=z1, |x, _y, z| {
                // Carve out a 2x2 central solid pillar (1 enclosed hole in every horizontal slice).
                !((x == cx || x == cx + 1) && (z == cz || z == cz + 1))
            })
        }
        ShapePreset::MultiChamberHoles => {
            // A 3D chamber cavity enclosing two separated interior solid pillars.
            let x0 = 2.min(block.width - 2).max(1);
            let x1 = (block.width - 3).max(x0 + 4).min(block.width - 2);
            let y0 = 2.min(block.height - 2).max(1);
            let y1 = (block.height - 3).max(y0 + 2).min(block.height - 2);
            let z0 = 2.min(block.depth - 2).max(0);
            let z1 = (z0 + 13).min(block.depth - 2).max(z0 + 8);
            let cx = (x0 + x1) / 2;
            let cz1 = z0 + 3;
            let cz2 = (z0 + 9).min(z1 - 2);
            collect_box_cavity(x0..=x1, y0..=y1, z0..=z1, |x, _y, z| {
                let in_hole_1 = (x == cx || x == cx + 1) && (z == cz1 || z == cz1 + 1);
                let in_hole_2 = (x == cx || x == cx + 1) && (z == cz2 || z == cz2 + 1);
                !(in_hole_1 || in_hole_2)
            })
        }
    }
}

fn collect_box_cavity<F>(
    xs: std::ops::RangeInclusive<i32>,
    ys: std::ops::RangeInclusive<i32>,
    zs: std::ops::RangeInclusive<i32>,
    predicate: F,
) -> (Vec<GridPos>, Vec<GridPos>)
where
    F: Fn(i32, i32, i32) -> bool,
{
    let mut cavity = Vec::new();
    let mut entry_nodes = Vec::new();
    for z in zs {
        for y in ys.clone() {
            for x in xs.clone() {
                if predicate(x, y, z) {
                    let pos = GridPos::new(x, y, z);
                    cavity.push(pos);
                    if z == 0 {
                        entry_nodes.push(pos);
                    }
                }
            }
        }
    }
    entry_nodes.sort_by_key(|n| n.x);
    (cavity, entry_nodes)
}

/// Topological analysis of a target cavity shape (S#31): hole count, hole cells, and boundaries.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ShapeAnalysis {
    pub cavity_cell_count: usize,
    pub cavity_components: usize,
    pub hole_count: usize,
    pub hole_cells: Vec<GridPos>,
    pub hole_boundary_cells: Vec<GridPos>,
    pub is_simply_connected: bool,
}

/// Detects enclosed holes (both 3D voids and through-pillars / 2D enclosed rings)
/// and tracks their boundary cavity cells deterministically.
#[must_use]
pub fn analyze_shape_holes(cavity_cells: &[GridPos]) -> ShapeAnalysis {
    if cavity_cells.is_empty() {
        return ShapeAnalysis {
            cavity_cell_count: 0,
            cavity_components: 0,
            hole_count: 0,
            hole_cells: Vec::new(),
            hole_boundary_cells: Vec::new(),
            is_simply_connected: true,
        };
    }

    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut min_z = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    let mut max_z = i32::MIN;
    for &c in cavity_cells {
        min_x = min_x.min(c.x);
        min_y = min_y.min(c.y);
        min_z = min_z.min(c.z);
        max_x = max_x.max(c.x);
        max_y = max_y.max(c.y);
        max_z = max_z.max(c.z);
    }

    // Pad by 1 on all 6 faces so the exterior air forms one connected component.
    let bx0 = min_x - 1;
    let by0 = min_y - 1;
    let bz0 = min_z - 1;
    let sx = (max_x - min_x + 3) as usize;
    let sy = (max_y - min_y + 3) as usize;
    let sz = (max_z - min_z + 3) as usize;
    let stride_y = sx;
    let stride_z = sx * sy;
    let total = stride_z * sz;

    let idx_of = |x: i32, y: i32, z: i32| -> usize {
        let lx = (x - bx0) as usize;
        let ly = (y - by0) as usize;
        let lz = (z - bz0) as usize;
        lz * stride_z + ly * stride_y + lx
    };

    let mut is_cav = vec![false; total];
    let mut unique_cav = 0usize;
    for &c in cavity_cells {
        let i = idx_of(c.x, c.y, c.z);
        if !is_cav[i] {
            is_cav[i] = true;
            unique_cav += 1;
        }
    }

    // 1. Count connected components of the cavity itself (6-connected + HCP adjacency).
    let mut cav_visited = vec![false; total];
    let mut cavity_components = 0usize;
    let mut queue: VecDeque<(i32, i32, i32)> = VecDeque::new();
    for z in min_z..=max_z {
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let i = idx_of(x, y, z);
                if !is_cav[i] || cav_visited[i] {
                    continue;
                }
                cavity_components += 1;
                cav_visited[i] = true;
                queue.push_back((x, y, z));
                while let Some((cx, cy, cz)) = queue.pop_front() {
                    for (dx, dy, dz) in [
                        (1, 0, 0),
                        (-1, 0, 0),
                        (0, 1, 0),
                        (0, -1, 0),
                        (0, 0, 1),
                        (0, 0, -1),
                    ] {
                        let nx = cx + dx;
                        let ny = cy + dy;
                        let nz = cz + dz;
                        if nx < min_x
                            || nx > max_x
                            || ny < min_y
                            || ny > max_y
                            || nz < min_z
                            || nz > max_z
                        {
                            continue;
                        }
                        let ni = idx_of(nx, ny, nz);
                        if is_cav[ni] && !cav_visited[ni] {
                            cav_visited[ni] = true;
                            queue.push_back((nx, ny, nz));
                        }
                    }
                }
            }
        }
    }

    // 2. Mark hole cells:
    //    (a) 3D enclosed voids unreachable from the padded 3D exterior.
    //    (b) Planar/through-pillar holes: non-cavity cells unreachable from the 2D perimeter
    //        within their (x, z) horizontal slice (for 3D or XZ shapes) or (x, y) slice
    //        (for planar XY shapes).
    let mut is_hole = vec![false; total];

    let is_flat_xy = min_z == max_z;
    let is_flat_xz = min_y == max_y;

    if is_flat_xy {
        // 2D flood fill in the single z = min_z plane.
        let mut ext = vec![false; sx * sy];
        let mut q2: VecDeque<(usize, usize)> = VecDeque::new();
        ext[0] = true;
        q2.push_back((0, 0));
        while let Some((lx, ly)) = q2.pop_front() {
            for (dx, dy) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
                let nx = lx as isize + dx;
                let ny = ly as isize + dy;
                if nx < 0 || ny < 0 || nx >= sx as isize || ny >= sy as isize {
                    continue;
                }
                let (ux, uy) = (nx as usize, ny as usize);
                let i2 = uy * sx + ux;
                let i3 = stride_z + uy * stride_y + ux; // lz = 1 corresponds to min_z
                if !ext[i2] && !is_cav[i3] {
                    ext[i2] = true;
                    q2.push_back((ux, uy));
                }
            }
        }
        for ly in 1..(sy - 1) {
            for lx in 1..(sx - 1) {
                let i2 = ly * sx + lx;
                let i3 = stride_z + ly * stride_y + lx;
                if !is_cav[i3] && !ext[i2] {
                    is_hole[i3] = true;
                }
            }
        }
    } else {
        // (a) 3D exterior flood fill (catches completely sealed 3D bubbles/voids).
        let mut ext3 = vec![false; total];
        let mut q3: VecDeque<(usize, usize, usize)> = VecDeque::new();
        ext3[0] = true;
        q3.push_back((0, 0, 0));
        while let Some((lx, ly, lz)) = q3.pop_front() {
            for (dx, dy, dz) in [
                (1isize, 0isize, 0isize),
                (-1, 0, 0),
                (0, 1, 0),
                (0, -1, 0),
                (0, 0, 1),
                (0, 0, -1),
            ] {
                let nx = lx as isize + dx;
                let ny = ly as isize + dy;
                let nz = lz as isize + dz;
                if nx < 0
                    || ny < 0
                    || nz < 0
                    || nx >= sx as isize
                    || ny >= sy as isize
                    || nz >= sz as isize
                {
                    continue;
                }
                let (ux, uy, uz) = (nx as usize, ny as usize, nz as usize);
                let ni = uz * stride_z + uy * stride_y + ux;
                if !ext3[ni] && !is_cav[ni] {
                    ext3[ni] = true;
                    q3.push_back((ux, uy, uz));
                }
            }
        }
        for lz in 1..(sz - 1) {
            for ly in 1..(sy - 1) {
                for lx in 1..(sx - 1) {
                    let i = lz * stride_z + ly * stride_y + lx;
                    if !is_cav[i] && !ext3[i] {
                        is_hole[i] = true;
                    }
                }
            }
        }

        // (b) Horizontal (x, z) slice flood fill at every y-layer to detect through-pillars
        //     (such as a ring/torus or multi-pillar chamber open at top/bottom).
        for ly in 1..(sy - 1) {
            let mut ext2 = vec![false; sx * sz];
            let mut q2: VecDeque<(usize, usize)> = VecDeque::new();
            ext2[0] = true;
            q2.push_back((0, 0));
            while let Some((lx, lz)) = q2.pop_front() {
                for (dx, dz) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
                    let nx = lx as isize + dx;
                    let nz = lz as isize + dz;
                    if nx < 0 || nz < 0 || nx >= sx as isize || nz >= sz as isize {
                        continue;
                    }
                    let (ux, uz) = (nx as usize, nz as usize);
                    let i2 = uz * sx + ux;
                    let i3 = uz * stride_z + ly * stride_y + ux;
                    if !ext2[i2] && !is_cav[i3] {
                        ext2[i2] = true;
                        q2.push_back((ux, uz));
                    }
                }
            }
            for lz in 1..(sz - 1) {
                for lx in 1..(sx - 1) {
                    let i2 = lz * sx + lx;
                    let i3 = lz * stride_z + ly * stride_y + lx;
                    if !is_cav[i3] && !ext2[i2] {
                        is_hole[i3] = true;
                    }
                }
            }
        }
        let _ = is_flat_xz;
    }

    // 3. Group hole cells into connected hole components and collect hole_cells + hole_boundary_cells.
    let mut hole_visited = vec![false; total];
    let mut hole_count = 0usize;
    let mut hole_cells = Vec::new();
    let mut is_boundary = vec![false; total];

    for lz in 1..(sz - 1) {
        for ly in 1..(sy - 1) {
            for lx in 1..(sx - 1) {
                let i = lz * stride_z + ly * stride_y + lx;
                if !is_hole[i] {
                    continue;
                }
                let pos = GridPos::new(bx0 + lx as i32, by0 + ly as i32, bz0 + lz as i32);
                hole_cells.push(pos);

                // Mark 6-adjacent cavity cells as hole boundary cells.
                for (dx, dy, dz) in [
                    (1isize, 0isize, 0isize),
                    (-1, 0, 0),
                    (0, 1, 0),
                    (0, -1, 0),
                    (0, 0, 1),
                    (0, 0, -1),
                ] {
                    let ux = (lx as isize + dx) as usize;
                    let uy = (ly as isize + dy) as usize;
                    let uz = (lz as isize + dz) as usize;
                    let ni = uz * stride_z + uy * stride_y + ux;
                    if is_cav[ni] {
                        is_boundary[ni] = true;
                    }
                }

                if !hole_visited[i] {
                    hole_count += 1;
                    hole_visited[i] = true;
                    let mut q: VecDeque<(usize, usize, usize)> = VecDeque::new();
                    q.push_back((lx, ly, lz));
                    while let Some((cx, cy, cz)) = q.pop_front() {
                        for (dx, dy, dz) in [
                            (1isize, 0isize, 0isize),
                            (-1, 0, 0),
                            (0, 1, 0),
                            (0, -1, 0),
                            (0, 0, 1),
                            (0, 0, -1),
                        ] {
                            let ux = (cx as isize + dx) as usize;
                            let uy = (cy as isize + dy) as usize;
                            let uz = (cz as isize + dz) as usize;
                            let ni = uz * stride_z + uy * stride_y + ux;
                            if is_hole[ni] && !hole_visited[ni] {
                                hole_visited[ni] = true;
                                q.push_back((ux, uy, uz));
                            }
                        }
                    }
                }
            }
        }
    }

    let mut hole_boundary_cells = Vec::new();
    for lz in 1..(sz - 1) {
        for ly in 1..(sy - 1) {
            for lx in 1..(sx - 1) {
                let i = lz * stride_z + ly * stride_y + lx;
                if is_boundary[i] {
                    hole_boundary_cells.push(GridPos::new(
                        bx0 + lx as i32,
                        by0 + ly as i32,
                        bz0 + lz as i32,
                    ));
                }
            }
        }
    }

    let is_simply_connected = cavity_components <= 1 && hole_count == 0;
    ShapeAnalysis {
        cavity_cell_count: unique_cav,
        cavity_components,
        hole_count,
        hole_cells,
        hole_boundary_cells,
        is_simply_connected,
    }
}
