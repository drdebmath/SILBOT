//! What a particle senses: its 2-hop neighbourhood (paper, Section 2), with
//! each node labelled cont / exp / in / out (Definition 4.2, exterior
//! awareness). Stored in the particle's LOCAL frame, so the rules below can
//! only use information the particle actually has.

use super::lattice::{add, distance, Hex, DIRS};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
    /// occupied by a contracted particle
    Cont,
    /// occupied by an expanded particle
    Exp,
    /// empty node that is part of a hole
    In,
    /// empty exterior node
    Out,
}

impl Cell {
    pub fn letter(self) -> char {
        match self {
            Cell::Cont => 'C',
            Cell::Exp => 'E',
            Cell::In => 'I',
            Cell::Out => 'O',
        }
    }
    pub fn is_empty(self) -> bool {
        matches!(self, Cell::In | Cell::Out)
    }
}

/// The 19 nodes within distance 2, indexed by local offset.
#[derive(Clone, Debug)]
pub struct View {
    cells: [[Cell; 5]; 5],
    /// If the observing particle is expanded: the local direction of its edge.
    pub expanded_toward: Option<u8>,
}

/// All local offsets within distance 2 (centre first, then ring 1, ring 2).
pub fn offsets() -> Vec<Hex> {
    let mut v: Vec<Hex> = Vec::with_capacity(19);
    for dq in -2..=2 {
        for dr in -2..=2 {
            if distance((0, 0), (dq, dr)) <= 2 {
                v.push((dq, dr));
            }
        }
    }
    v.sort_by_key(|&o| distance((0, 0), o));
    v
}

impl View {
    /// Build a view by asking `sense(local_offset)` for every visible node.
    pub fn build(expanded_toward: Option<u8>, mut sense: impl FnMut(Hex) -> Cell) -> View {
        let mut cells = [[Cell::Out; 5]; 5];
        for o in offsets() {
            cells[(o.0 + 2) as usize][(o.1 + 2) as usize] = sense(o);
        }
        View {
            cells,
            expanded_toward,
        }
    }

    pub fn get(&self, o: Hex) -> Cell {
        assert!(distance((0, 0), o) <= 2, "outside 2-hop visibility: {o:?}");
        self.cells[(o.0 + 2) as usize][(o.1 + 2) as usize]
    }

    /// Neighbour in local direction `d`.
    pub fn nb(&self, d: u8) -> Cell {
        self.get(DIRS[d as usize])
    }

    /// |N1(x, c)|: contracted neighbours of the node at local offset `x`
    /// (x must be at distance <= 1 so that all its neighbours are visible).
    pub fn cont_degree(&self, x: Hex) -> usize {
        assert!(distance((0, 0), x) <= 1);
        DIRS.iter()
            .filter(|&&d| self.get(add(x, d)) == Cell::Cont)
            .count()
    }
}
