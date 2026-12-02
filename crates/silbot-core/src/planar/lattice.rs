//! The infinite triangular lattice of the SILBOT paper (Section 2), in axial
//! coordinates. Each node has 6 neighbours.

/// A lattice node in axial coordinates (q, r).
pub type Hex = (i32, i32);

/// The six neighbour offsets, in cyclic order around a node.
/// Rotating any entry by 60° gives the next one.
pub const DIRS: [Hex; 6] = [(1, 0), (1, -1), (0, -1), (-1, 0), (-1, 1), (0, 1)];

pub fn add(a: Hex, b: Hex) -> Hex {
    (a.0 + b.0, a.1 + b.1)
}

pub fn neighbor(h: Hex, dir: u8) -> Hex {
    add(h, DIRS[dir as usize])
}

pub fn neighbors(h: Hex) -> [Hex; 6] {
    let mut out = [h; 6];
    for (i, d) in DIRS.iter().enumerate() {
        out[i] = add(h, *d);
    }
    out
}

pub fn opposite(dir: u8) -> u8 {
    (dir + 3) % 6
}

/// Lattice (hop) distance.
pub fn distance(a: Hex, b: Hex) -> i32 {
    let dq = a.0 - b.0;
    let dr = a.1 - b.1;
    (dq.abs() + dr.abs() + (dq + dr).abs()) / 2
}

/// Direction from `a` to its neighbour `b`, if they are adjacent.
pub fn dir_between(a: Hex, b: Hex) -> Option<u8> {
    let d = (b.0 - a.0, b.1 - a.1);
    DIRS.iter().position(|&x| x == d).map(|i| i as u8)
}

/// Planar position for drawing (unit edge length).
pub fn to_xy(h: Hex) -> (f64, f64) {
    (
        h.0 as f64 + h.1 as f64 / 2.0,
        h.1 as f64 * 0.866_025_403_784_438_6,
    )
}

/// A particle's private coordinate frame. Particles share no orientation and
/// no chirality (paper, "Orientation and Randomness"), so each one gets an
/// arbitrary rotation and possibly a reflection. Decisions are computed in the
/// local frame; the simulator maps them back to global directions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Orient {
    pub rot: u8,
    pub mirror: bool,
}

impl Orient {
    pub const IDENTITY: Orient = Orient {
        rot: 0,
        mirror: false,
    };

    pub fn to_global_dir(self, local: u8) -> u8 {
        let d = if self.mirror { (11 - local) % 6 } else { local };
        (d + self.rot) % 6
    }

    pub fn to_local_dir(self, global: u8) -> u8 {
        (0..6)
            .find(|&l| self.to_global_dir(l) == global)
            .expect("bijection")
    }

    /// Map an offset written in the local frame to the global frame.
    pub fn to_global_offset(self, l: Hex) -> Hex {
        let mut v = if self.mirror { (l.1, l.0) } else { l };
        for _ in 0..self.rot {
            v = (v.0 + v.1, -v.0); // rotate one step: DIRS[i] -> DIRS[i+1]
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotation_walks_the_direction_cycle() {
        for i in 0..6u8 {
            let o = Orient {
                rot: 1,
                mirror: false,
            };
            assert_eq!(
                o.to_global_offset(DIRS[i as usize]),
                DIRS[((i + 1) % 6) as usize]
            );
        }
    }

    #[test]
    fn frames_agree_on_dirs_and_offsets() {
        for rot in 0..6 {
            for mirror in [false, true] {
                let o = Orient { rot, mirror };
                for l in 0..6u8 {
                    let g = o.to_global_dir(l);
                    assert_eq!(o.to_global_offset(DIRS[l as usize]), DIRS[g as usize]);
                    assert_eq!(o.to_local_dir(g), l);
                }
                // distance is preserved for 2-hop offsets
                let off = (2, -1);
                assert_eq!(distance((0, 0), o.to_global_offset(off)), 2);
            }
        }
    }

    #[test]
    fn distances() {
        assert_eq!(distance((0, 0), (2, -1)), 2);
        assert_eq!(distance((0, 0), (1, 1)), 2);
        assert_eq!(distance((0, 0), (-1, 1)), 1);
        assert_eq!(dir_between((0, 0), (0, 1)), Some(5));
        assert_eq!(dir_between((0, 0), (2, 0)), None);
    }
}
