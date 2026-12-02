//! Read-only summaries for the 3D page's matter-axis pictures (visual plan S8): who contended
//! for a cell, which hole a rim belongs to, the bonds a pending move would break, and the pins
//! of a particle's faces. Nothing here changes a run, and none of it is computed unless asked.
use super::{AgentState, GridPos, Simulator, NO_AGENT};
use crate::lattice::{hcp_neighbors, hcp_port_between, HCP_NEIGHBOR_COUNT};
use std::collections::BTreeSet;

/// A target cell that more than one particle wanted, or that a pending move found taken, in the
/// last scheduler tick (`synchronous`: the proposals of the round; `weak_async`: a move that went
/// stale between its Look and its Act).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConflictRecord {
    pub cell: GridPos,
    /// The particles that wanted `cell`, in the order the scheduler saw them.
    pub contenders: Vec<u32>,
    /// The one that got it (`None` when the cell was found held or wall).
    pub winner: Option<u32>,
}

/// One hole of the shape: its cells and the cavity cells that rim it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HoleGroup {
    pub cells: Vec<GridPos>,
    pub rim: Vec<GridPos>,
}

/// One pin of one face of a particle (`circuits`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PinDot {
    /// Global HCP port of the face (`0..12`).
    pub port: u8,
    pub pin: u8,
    /// Whether a circuit runs through this pin to the particle on the other side.
    pub bonded: bool,
    /// Whether that circuit carried a beep in the last round.
    pub beeped: bool,
    pub circuit: Option<u32>,
}

/// The holes of a shape, one group per HCP-connected set of hole cells, each with its rim.
pub(super) fn group_holes(hole_cells: &[GridPos], rim_cells: &[GridPos]) -> Vec<HoleGroup> {
    let all: BTreeSet<GridPos> = hole_cells.iter().copied().collect();
    let mut seen: BTreeSet<GridPos> = BTreeSet::new();
    let mut groups = Vec::new();
    for &start in &all {
        if !seen.insert(start) {
            continue;
        }
        let mut cells = vec![start];
        let mut i = 0;
        while i < cells.len() {
            for n in hcp_neighbors(cells[i]) {
                if all.contains(&n) && seen.insert(n) {
                    cells.push(n);
                }
            }
            i += 1;
        }
        let set: BTreeSet<GridPos> = cells.iter().copied().collect();
        let mut rim: Vec<GridPos> = rim_cells
            .iter()
            .copied()
            .filter(|&r| hcp_neighbors(r).iter().any(|n| set.contains(n)))
            .collect();
        rim.sort();
        cells.sort();
        groups.push(HoleGroup { cells, rim });
    }
    groups
}

impl Simulator {
    /// The conflicts of the last discrete tick (empty in continuous time).
    #[must_use]
    pub fn last_conflicts(&self) -> &[ConflictRecord] {
        &self.last_conflicts
    }

    /// The holes of the shape, each with the cavity cells that rim it.
    #[must_use]
    pub fn hole_groups(&self) -> &[HoleGroup] {
        &self.hole_groups
    }

    /// Circuit pins per HCP edge (`1..=4`).
    #[must_use]
    pub const fn pins_per_edge(&self) -> u8 {
        self.circuit_pins_per_edge
    }

    /// The cell the particle is about to move into: its expanded target, the move a push chain
    /// planned for it, or (under `weak_async`) the move it has looked at and not yet made.
    #[must_use]
    pub fn pending_move(&self, id: u32) -> Option<GridPos> {
        let a = self.agents.get(id as usize)?;
        if a.state == AgentState::Solidified {
            return None;
        }
        if a.state == AgentState::Expanding {
            return Some(a.target_pos());
        }
        a.planned
            .or_else(|| self.weak_pending.get(&id).map(|t| t.pos()))
    }

    /// The particles that are looked at and have not acted yet (`weak_async`), in id order.
    #[must_use]
    pub fn weak_pending_ids(&self) -> Vec<u32> {
        self.weak_pending.keys().copied().collect()
    }

    /// The particles in contact with `id` now whose contact a move to `to` would lose: held cells
    /// next to `id`'s cell and not next to `to`. (A particle at `to` itself is not counted.)
    #[must_use]
    pub fn bonds_broken_by_move(&self, id: u32, to: GridPos) -> Vec<u32> {
        let Some(a) = self.agents.get(id as usize) else {
            return Vec::new();
        };
        let ahead: BTreeSet<GridPos> = hcp_neighbors(to).into_iter().collect();
        let mut out = Vec::new();
        for n in hcp_neighbors(a.pos()) {
            let other = self.grid.occupant(n.x, n.y, n.z);
            if other == NO_AGENT || other == id || n == to || ahead.contains(&n) {
                continue;
            }
            if !out.contains(&other) {
                out.push(other);
            }
        }
        out
    }

    /// Every pin of every face of `id`, with whether it is bonded in a circuit of the last round.
    #[must_use]
    pub fn pin_dots(&self, id: u32) -> Vec<PinDot> {
        let Some(me) = self.agents.get(id as usize) else {
            return Vec::new();
        };
        let mut dots = Vec::new();
        for port in 0..HCP_NEIGHBOR_COUNT {
            for pin in 0..self.circuit_pins_per_edge {
                let mut dot = PinDot {
                    port: port as u8,
                    pin,
                    bonded: false,
                    beeped: false,
                    circuit: None,
                };
                for c in &self.last_circuits {
                    let hit = c.bonds.iter().any(|b| {
                        b.pin == pin
                            && ((b.from == id && usize::from(b.global_port) == port)
                                || (b.to == id
                                    && self.agents.get(b.from as usize).is_some_and(|f| {
                                        hcp_port_between(me.pos(), f.pos()) == Some(port)
                                    })))
                    });
                    if hit {
                        dot.bonded = true;
                        dot.beeped = c.beeped;
                        dot.circuit = Some(c.id);
                        break;
                    }
                }
                dots.push(dot);
            }
        }
        dots
    }
}
