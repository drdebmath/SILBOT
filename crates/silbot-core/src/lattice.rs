//! HCP 3D lattice coordinate transforms, cavity profile, and easing curves.
//! Uses `libm` for transcendental functions so native and wasm32 stay bit-identical.

use crate::config::{lattice, BlockConfig, GridPos};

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
    let in_shaft =
        f64::from(y) > profile.center_y && dx < profile.radius + 0.5 && y < block.height;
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
