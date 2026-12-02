//! HCP 3D lattice coordinate transforms, 12-neighbour geometry, local orientation frames,
//! target shape builders with hole analysis, and easing curves.
//! Uses `libm` for transcendental functions so native and wasm32 stay bit-identical.

use crate::config::{lattice, BlockConfig, GridPos, OrientationModel, ShapePreset, MAX_GRID_CELLS};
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

/// Per-particle local HCP coordinate frame (S#27): one of the 12 symmetries of the HCP
/// neighbourhood (the point group D3h of an HCP site), as a permutation of the 12 ports.
///
/// The 12 neighbours of a site, with the 4 neighbours each of them has among the others, form
/// a graph whose automorphism group has exactly 12 elements, and those are the same 12 at a
/// site of an even layer and at a site of an odd layer (the layers are `ABAB` stacked; the
/// `+Z` and `-Z` triads sit one above the other, and the odd layer's triads are the even
/// layer's turned by 60°). So one port permutation per frame is a lattice symmetry wherever
/// the particle stands, and the three fields below are its coordinates in that group:
/// a rotation about the `Z` axis by `yaw` thirds of a turn (`yaw % 3`), composed with a
/// vertical mirror when `chirality == -1` and with the horizontal mirror (`+Z` and `-Z`
/// swapped) when `z_sign == -1`. A 60° turn is not a symmetry of this neighbourhood, so there
/// is none. The frame has determinant `chirality * z_sign`: `+1` is a rotation, `-1` a
/// reflection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LocalFrame {
    /// Rotation about the `Z` axis in thirds of a turn (taken mod 3).
    pub yaw: u8,
    /// `+1`, or `-1` for the vertical mirror (in-plane handedness reversed).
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

    /// Whether this frame is a proper rotation (determinant `+1`), as `Chirality` requires.
    #[must_use]
    pub const fn is_proper_rotation(self) -> bool {
        (self.chirality >= 0) == (self.z_sign >= 0)
    }

    /// Deterministically samples a local HCP frame consistent with `model`:
    /// - `Full`: the identity.
    /// - `Direction`: a common axis (`z_sign = +1`, `yaw = 0`) and a private handedness
    ///   (`chirality` is `+1` or the vertical mirror `-1`).
    /// - `Chirality`: a common handedness, so a proper rotation (determinant `+1`) of the 6
    ///   there are: one of the 3 turns about `Z`, or such a turn after a half turn about a
    ///   horizontal axis (`chirality = -1` together with `z_sign = -1`).
    /// - `None`: any of the 12 symmetries.
    #[must_use]
    pub fn sample(model: OrientationModel, rng: &mut Rng) -> Self {
        match model {
            OrientationModel::Full => Self::identity(),
            OrientationModel::Direction => {
                let chirality = if rng.next_sign() > 0 { 1 } else { -1 };
                Self {
                    yaw: 0,
                    chirality,
                    z_sign: 1,
                }
            }
            OrientationModel::Chirality => {
                #[allow(clippy::cast_possible_truncation)]
                let yaw = rng.next_index(3) as u8;
                let flipped = rng.next_sign() <= 0;
                Self {
                    yaw,
                    chirality: if flipped { -1 } else { 1 },
                    z_sign: if flipped { -1 } else { 1 },
                }
            }
            OrientationModel::None => {
                #[allow(clippy::cast_possible_truncation)]
                let yaw = rng.next_index(3) as u8;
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
    ///
    /// With `m = yaw % 3`: the in-plane ring port `p` goes to `2m + p` (mod 6), or to
    /// `2m + 1 - p` under the vertical mirror (it reflects across the axis between two ring
    /// ports); the `k`-th port of a `Z` triad goes to the `m + k`-th (mod 3), or the
    /// `m - k`-th under the mirror, of the triad of the same hemisphere, or of the other one
    /// when `z_sign == -1`.
    #[must_use]
    #[inline]
    pub const fn local_to_global_port(self, local_port: usize) -> usize {
        let m = (self.yaw % 3) as i32;
        let mirrored = self.chirality < 0;
        if local_port < 6 {
            let p = local_port as i32;
            let g = if mirrored { 2 * m + 1 - p } else { 2 * m + p };
            g.rem_euclid(6) as usize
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
            let idx = if mirrored { m - k } else { m + k };
            base + idx.rem_euclid(3) as usize
        }
    }

    /// Exact inverse of `local_to_global_port`: maps global port (`0..12`) to local port (`0..12`).
    #[must_use]
    #[inline]
    pub const fn global_to_local_port(self, global_port: usize) -> usize {
        let m = (self.yaw % 3) as i32;
        let mirrored = self.chirality < 0;
        if global_port < 6 {
            let g = global_port as i32;
            let p = if mirrored { 2 * m + 1 - g } else { g - 2 * m };
            p.rem_euclid(6) as usize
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
            let k = if mirrored { m - g_idx } else { g_idx - m };
            base + k.rem_euclid(3) as usize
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

/// Ports of a site that stay in its constant-`y` plane: `+X`, `-X` and the two `+Z`/`-Z`
/// neighbours of each triad that share its `y`. This is the HCP adjacency of the `(x, z)`
/// slices that the through-hole search floods.
const SLICE_XZ_PORTS: [usize; 6] = [0, 3, 6, 7, 9, 10];
/// The in-plane hexagonal ring: the adjacency of a flat (single-`z`) shape.
const RING_XY_PORTS: [usize; 6] = [0, 1, 2, 3, 4, 5];

/// Detects enclosed holes and tracks their boundary cavity cells deterministically. Every
/// adjacency is the 12-neighbour HCP adjacency (`hcp_neighbors`), never the 6-neighbour
/// Cartesian one: two cavity cells that are HCP neighbours are one component, and the air
/// outside the shape, the cavity components and the hole boundaries are all measured with it.
///
/// A hole is a group of non-cavity cells (HCP-adjacent to each other) that is
/// - a *sealed void*: unreachable from the outside, so enclosed by the cavity on all sides; or
/// - a *through hole*: enclosed within its `(x, z)` slice (a pillar, as in the ring and the
///   multi-chamber shapes) **and** open to the outside above it and below it. A blind well,
///   open at one end only and closed at the other by the cavity, is not a hole.
///
/// A flat shape (a single `z` layer) has the planar holes of its layer: the cells enclosed in
/// the plane by the in-plane hexagonal ring adjacency.
///
/// A shape whose padded bounding box is over `MAX_GRID_CELLS` is not analysed for holes
/// (`hole_count` is 0); `Simulator` refuses such a request before it gets here.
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

    let mut min = [i32::MAX; 3];
    let mut max = [i32::MIN; 3];
    for &c in cavity_cells {
        for (axis, v) in [c.x, c.y, c.z].into_iter().enumerate() {
            min[axis] = min[axis].min(v);
            max[axis] = max[axis].max(v);
        }
    }

    // Pad by 1 on all faces so the exterior air forms one connected component.
    let size: Vec<i64> = (0..3)
        .map(|a| i64::from(max[a]) - i64::from(min[a]) + 3)
        .collect();
    let volume = size[0].saturating_mul(size[1]).saturating_mul(size[2]);
    if volume > i64::try_from(MAX_GRID_CELLS).unwrap_or(i64::MAX) {
        return analyze_shape_sparse(cavity_cells);
    }
    let (sx, sy, sz) = (size[0] as usize, size[1] as usize, size[2] as usize);
    let (bx0, by0, bz0) = (min[0] - 1, min[1] - 1, min[2] - 1);
    let stride_y = sx;
    let stride_z = sx * sy;
    let total = stride_z * sz;

    let pos_of = |i: usize| -> GridPos {
        let lx = (i % sx) as i32;
        let ly = ((i / sx) % sy) as i32;
        let lz = (i / stride_z) as i32;
        GridPos::new(bx0 + lx, by0 + ly, bz0 + lz)
    };
    // Index of `p` in the padded box, or `None` outside it.
    let idx_of = |p: GridPos| -> Option<usize> {
        let lx = i64::from(p.x) - i64::from(bx0);
        let ly = i64::from(p.y) - i64::from(by0);
        let lz = i64::from(p.z) - i64::from(bz0);
        if lx < 0 || ly < 0 || lz < 0 || lx >= size[0] || ly >= size[1] || lz >= size[2] {
            return None;
        }
        Some(lz as usize * stride_z + ly as usize * stride_y + lx as usize)
    };
    let is_interior = |i: usize| -> bool {
        let lx = i % sx;
        let ly = (i / sx) % sy;
        let lz = i / stride_z;
        (1..sx - 1).contains(&lx) && (1..sy - 1).contains(&ly) && (1..sz - 1).contains(&lz)
    };

    let mut is_cav = vec![false; total];
    let mut unique_cav = 0usize;
    for &c in cavity_cells {
        if let Some(i) = idx_of(c) {
            if !is_cav[i] {
                is_cav[i] = true;
                unique_cav += 1;
            }
        }
    }

    // 1. Connected components of the cavity itself (12-neighbour HCP adjacency).
    let mut cav_visited = vec![false; total];
    let mut cavity_components = 0usize;
    let mut queue: VecDeque<usize> = VecDeque::new();
    for start in 0..total {
        if !is_cav[start] || cav_visited[start] {
            continue;
        }
        cavity_components += 1;
        cav_visited[start] = true;
        queue.push_back(start);
        while let Some(i) = queue.pop_front() {
            for n in hcp_neighbors(pos_of(i)) {
                if let Some(ni) = idx_of(n) {
                    if is_cav[ni] && !cav_visited[ni] {
                        cav_visited[ni] = true;
                        queue.push_back(ni);
                    }
                }
            }
        }
    }

    // 2. Candidate hole cells.
    let flat_xy = min[2] == max[2];
    let mut in_s = vec![false; total];
    let mut sealed = vec![false; total];
    // Air outside the shape: the padded box's non-cavity cells reachable from its corner.
    let mut ext3 = vec![false; total];

    if flat_xy {
        // The single plane z = min z: flood the air of the plane over the in-plane ring adjacency.
        let plane = |lx: usize, ly: usize| stride_z + ly * stride_y + lx; // lz = 1
        let mut ext2 = vec![false; total];
        let mut q: VecDeque<usize> = VecDeque::new();
        ext2[plane(0, 0)] = true;
        q.push_back(plane(0, 0));
        while let Some(i) = q.pop_front() {
            let nbrs = hcp_neighbors(pos_of(i));
            for port in RING_XY_PORTS {
                if let Some(ni) = idx_of(nbrs[port]) {
                    if !ext2[ni] && !is_cav[ni] {
                        ext2[ni] = true;
                        q.push_back(ni);
                    }
                }
            }
        }
        for ly in 1..sy - 1 {
            for lx in 1..sx - 1 {
                let i = plane(lx, ly);
                if !is_cav[i] && !ext2[i] {
                    in_s[i] = true;
                    sealed[i] = true; // enclosed in its plane: a planar hole
                }
            }
        }
    } else {
        // (a) The air outside the shape, over the 12-neighbour adjacency.
        let mut q: VecDeque<usize> = VecDeque::new();
        ext3[0] = true;
        q.push_back(0);
        while let Some(i) = q.pop_front() {
            for n in hcp_neighbors(pos_of(i)) {
                if let Some(ni) = idx_of(n) {
                    if !ext3[ni] && !is_cav[ni] {
                        ext3[ni] = true;
                        q.push_back(ni);
                    }
                }
            }
        }
        for i in 0..total {
            if is_interior(i) && !is_cav[i] && !ext3[i] {
                in_s[i] = true;
                sealed[i] = true; // a sealed void
            }
        }

        // (b) Cells enclosed in their constant-y (x, z) slice (HCP adjacency within it):
        //     pillars, which are holes only when the air reaches them above and below.
        for ly in 1..sy - 1 {
            let at = |lx: usize, lz: usize| lz * stride_z + ly * stride_y + lx;
            let mut ext2 = vec![false; sx * sz];
            let mut q2: VecDeque<usize> = VecDeque::new();
            ext2[0] = true;
            q2.push_back(at(0, 0));
            while let Some(i) = q2.pop_front() {
                let nbrs = hcp_neighbors(pos_of(i));
                for port in SLICE_XZ_PORTS {
                    if let Some(ni) = idx_of(nbrs[port]) {
                        let (lx, lz) = (ni % sx, ni / stride_z);
                        if !ext2[lz * sx + lx] && !is_cav[ni] {
                            ext2[lz * sx + lx] = true;
                            q2.push_back(ni);
                        }
                    }
                }
            }
            for lz in 1..sz - 1 {
                for lx in 1..sx - 1 {
                    let i = at(lx, lz);
                    if !is_cav[i] && !ext2[lz * sx + lx] {
                        in_s[i] = true;
                    }
                }
            }
        }
    }

    // 3. Group the candidates into components (HCP adjacency) and keep the holes: those
    //    holding a sealed void or planar hole, and the pillars open above and below.
    let mut is_hole = vec![false; total];
    let mut seen = vec![false; total];
    let mut hole_count = 0usize;
    for start in 0..total {
        if !in_s[start] || seen[start] {
            continue;
        }
        let mut members = vec![start];
        seen[start] = true;
        let mut head = 0;
        while head < members.len() {
            let i = members[head];
            head += 1;
            for n in hcp_neighbors(pos_of(i)) {
                if let Some(ni) = idx_of(n) {
                    if in_s[ni] && !seen[ni] {
                        seen[ni] = true;
                        members.push(ni);
                    }
                }
            }
        }
        let has_sealed = members.iter().any(|&i| sealed[i]);
        let (mut open_above, mut open_below) = (false, false);
        if !has_sealed && !flat_xy {
            for &i in &members {
                let c = pos_of(i);
                for n in hcp_neighbors(c) {
                    let Some(ni) = idx_of(n) else { continue };
                    if in_s[ni] || is_cav[ni] || !ext3[ni] {
                        continue;
                    }
                    if n.y > c.y {
                        open_above = true;
                    } else if n.y < c.y {
                        open_below = true;
                    }
                }
            }
        }
        if has_sealed || (open_above && open_below) {
            hole_count += 1;
            for &i in &members {
                is_hole[i] = true;
            }
        }
    }

    // 4. Hole cells and the cavity cells touching them (HCP adjacency), in scan order.
    let mut hole_cells = Vec::new();
    let mut is_boundary = vec![false; total];
    for (i, &hole) in is_hole.iter().enumerate() {
        if !hole || !is_interior(i) {
            continue;
        }
        let pos = pos_of(i);
        hole_cells.push(pos);
        for n in hcp_neighbors(pos) {
            if let Some(ni) = idx_of(n) {
                if is_cav[ni] {
                    is_boundary[ni] = true;
                }
            }
        }
    }
    let hole_boundary_cells: Vec<GridPos> = (0..total)
        .filter(|&i| is_boundary[i] && is_interior(i))
        .map(pos_of)
        .collect();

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

/// The part of the analysis that needs no dense grid, for a shape too spread out to index:
/// its cell count and its HCP components. Holes are not searched for.
fn analyze_shape_sparse(cavity_cells: &[GridPos]) -> ShapeAnalysis {
    let cells: std::collections::BTreeSet<GridPos> = cavity_cells.iter().copied().collect();
    let mut seen: std::collections::BTreeSet<GridPos> = std::collections::BTreeSet::new();
    let mut components = 0usize;
    for &start in &cells {
        if !seen.insert(start) {
            continue;
        }
        components += 1;
        let mut stack = vec![start];
        while let Some(c) = stack.pop() {
            for n in hcp_neighbors(c) {
                if cells.contains(&n) && seen.insert(n) {
                    stack.push(n);
                }
            }
        }
    }
    ShapeAnalysis {
        cavity_cell_count: cells.len(),
        cavity_components: components,
        hole_count: 0,
        hole_cells: Vec::new(),
        hole_boundary_cells: Vec::new(),
        is_simply_connected: components <= 1,
    }
}
