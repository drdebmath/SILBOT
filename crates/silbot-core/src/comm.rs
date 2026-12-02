//! Local 12-neighbour communication and reconfigurable amoebot circuits (S#29).
//!
//! Models both:
//! - `CommunicationModel::Local`: explicit 1-byte per-port message exchange across
//!   bonded HCP neighbours, translated through each particle's `LocalFrame`.
//! - `CommunicationModel::Circuits`: Feldmann et al. (2022) reconfigurable pin circuits
//!   with deterministic union-find connected-pin components and synchronous circuit beeps.

use crate::agent::Agent;
pub use crate::config::PinConfigPolicy;
use crate::config::GridPos;
use crate::grid::{CellGrid, NO_AGENT};
use crate::lattice::{hcp_neighbors, hcp_opposite_port, HCP_NEIGHBOR_COUNT};
use std::collections::BTreeMap;

/// Snapshot of what an agent observes across one of its 12 local HCP ports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct LocalNeighborView {
    pub local_port: u8,
    pub global_port: u8,
    pub pos: GridPos,
    pub is_cavity: bool,
    pub is_wall: bool,
    pub occupant: Option<u32>,
    pub received_msg: u8,
}

/// Summary of one connected pin circuit in the current configuration.
#[derive(Clone, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CircuitSummary {
    pub id: u32,
    pub member_agents: Vec<u32>,
    pub pin_count: usize,
    pub beeped: bool,
}

/// Result of one round of reconfigurable circuit computation & beep propagation.
#[derive(Clone, Debug, Default)]
pub struct CircuitStepOutcome {
    pub circuits: Vec<CircuitSummary>,
    pub beeps_sent: u64,
    pub beeps_received: u64,
}

/// Senses the 12 HCP neighbours of `agent` in the agent's local port order (`0..12`).
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn sense_agent_neighbors(grid: &CellGrid, agent: &Agent) -> [LocalNeighborView; HCP_NEIGHBOR_COUNT] {
    let global_nbrs = hcp_neighbors(agent.pos());
    let mut out = [LocalNeighborView {
        local_port: 0,
        global_port: 0,
        pos: agent.pos(),
        is_cavity: false,
        is_wall: false,
        occupant: None,
        received_msg: 0,
    }; HCP_NEIGHBOR_COUNT];

    for (local_port, slot) in out.iter_mut().enumerate() {
        let global_port = agent.frame.local_to_global_port(local_port);
        let pos = global_nbrs[global_port];
        let occ = grid.occupant(pos.x, pos.y, pos.z);
        *slot = LocalNeighborView {
            local_port: local_port as u8,
            global_port: global_port as u8,
            pos,
            is_cavity: grid.is_cavity(pos.x, pos.y, pos.z),
            is_wall: grid.is_wall(pos.x, pos.y, pos.z),
            occupant: if occ == NO_AGENT { None } else { Some(occ) },
            received_msg: agent.inbox[local_port],
        };
    }
    out
}

/// Exchanges 12-neighbour local port flags across all bonded active particles,
/// respecting both sender and receiver `LocalFrame` port mappings.
/// Returns the number of neighbor messages delivered this round.
pub fn exchange_local_messages(
    grid: &CellGrid,
    agents: &mut [Agent],
    active_ids: &[u32],
) -> u64 {
    // Stage incoming buffers so delivery is simultaneous and order-independent.
    let mut next_inboxes: Vec<(u32, [u8; HCP_NEIGHBOR_COUNT])> =
        Vec::with_capacity(active_ids.len());
    let mut delivered = 0u64;

    for &id in active_ids {
        let agent = &agents[id as usize];
        let global_nbrs = hcp_neighbors(agent.pos());
        let mut inbox = [0u8; HCP_NEIGHBOR_COUNT];

        for (local_port, slot) in inbox.iter_mut().enumerate() {
            let global_port = agent.frame.local_to_global_port(local_port);
            let npos = global_nbrs[global_port];
            let occ = grid.occupant(npos.x, npos.y, npos.z);
            if occ != NO_AGENT && occ != id {
                let nbr = &agents[occ as usize];
                let opp_global = hcp_opposite_port(global_port);
                let nbr_local_port = nbr.frame.global_to_local_port(opp_global);
                let msg = nbr.outbox[nbr_local_port];
                *slot = msg;
                if msg != 0 {
                    delivered += 1;
                }
            }
        }
        next_inboxes.push((id, inbox));
    }

    for (id, inbox) in next_inboxes {
        agents[id as usize].inbox = inbox;
    }

    delivered
}

/// Deterministic Union-Find over pin vertices.
struct UnionFind {
    parent: Vec<usize>,
}

impl UnionFind {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }

    fn find(&mut self, mut x: usize) -> usize {
        while self.parent[x] != x {
            let p = self.parent[x];
            self.parent[x] = self.parent[p];
            x = p;
        }
        x
    }

    fn union(&mut self, a: usize, b: usize) {
        let ra = self.find(a);
        let rb = self.find(b);
        if ra != rb {
            if ra < rb {
                self.parent[rb] = ra;
            } else {
                self.parent[ra] = rb;
            }
        }
    }
}

/// Returns the internal partition-set index (0..32) for `(local_port, pin_idx)` under `policy`.
#[must_use]
#[inline]
pub const fn partition_bit_for_pin(
    policy: PinConfigPolicy,
    local_port: usize,
    pin_idx: usize,
) -> u8 {
    match policy {
        PinConfigPolicy::GlobalAndPlanar => {
            if pin_idx == 0 {
                0
            } else if local_port < 6 {
                1
            } else {
                2
            }
        }
        PinConfigPolicy::AllConnected => (pin_idx & 31) as u8,
        PinConfigPolicy::Isolated => ((local_port * 2 + pin_idx) & 31) as u8,
    }
}

/// Builds reconfigurable pin circuits over all active particles and propagates pending beeps
/// into `agent.received_beeps` for the next round.
#[allow(clippy::cast_possible_truncation)]
pub fn propagate_circuits(
    grid: &CellGrid,
    agents: &mut [Agent],
    active_ids: &[u32],
    pins_per_edge: u8,
    policy: PinConfigPolicy,
) -> CircuitStepOutcome {
    let k = usize::from(pins_per_edge.clamp(1, 4));
    let n = active_ids.len();
    if n == 0 {
        return CircuitStepOutcome::default();
    }

    let pins_per_agent = HCP_NEIGHBOR_COUNT * k;
    let total_pins = n * pins_per_agent;
    let mut uf = UnionFind::new(total_pins);

    // Map agent_id -> dense index 0..n (deterministic BTreeMap).
    let mut id_to_slot: BTreeMap<u32, usize> = BTreeMap::new();
    for (slot, &id) in active_ids.iter().enumerate() {
        id_to_slot.insert(id, slot);
    }

    let pin_node = |slot: usize, global_port: usize, pin_idx: usize| -> usize {
        slot * pins_per_agent + global_port * k + pin_idx
    };

    // Track which pins have active external bonds so we report meaningful connected circuits.
    let mut bonded_pin = vec![false; total_pins];

    // 1. Connect external matching pins across every bonded HCP edge between active agents.
    for (slot, &id) in active_ids.iter().enumerate() {
        let pos = agents[id as usize].pos();
        let nbrs = hcp_neighbors(pos);
        for (global_port, &npos) in nbrs.iter().enumerate() {
            let occ = grid.occupant(npos.x, npos.y, npos.z);
            if occ != NO_AGENT && occ != id {
                if let Some(&nbr_slot) = id_to_slot.get(&occ) {
                    let opp_port = hcp_opposite_port(global_port);
                    for pin_idx in 0..k {
                        let a = pin_node(slot, global_port, pin_idx);
                        let b = pin_node(nbr_slot, opp_port, pin_idx);
                        bonded_pin[a] = true;
                        bonded_pin[b] = true;
                        uf.union(a, b);
                    }
                }
            }
        }
    }

    // 2. Connect internal pins belonging to the same partition set inside each particle.
    let mut pin_beeped = vec![false; total_pins];
    let mut beeps_sent = 0u64;

    for (slot, &id) in active_ids.iter().enumerate() {
        let agent = &agents[id as usize];
        let pending = agent.pending_beeps;
        if pending != 0 {
            beeps_sent += u64::from(pending.count_ones());
        }
        let mut first_in_part: [Option<usize>; 32] = [None; 32];
        for local_port in 0..HCP_NEIGHBOR_COUNT {
            let global_port = agent.frame.local_to_global_port(local_port);
            for pin_idx in 0..k {
                let pbit = usize::from(partition_bit_for_pin(policy, local_port, pin_idx));
                let node = pin_node(slot, global_port, pin_idx);
                if (pending & (1u32 << pbit)) != 0 {
                    pin_beeped[node] = true;
                }
                if let Some(rep) = first_in_part[pbit] {
                    uf.union(rep, node);
                } else {
                    first_in_part[pbit] = Some(node);
                }
            }
        }
    }

    // 3. Aggregate circuits by union-find root (deterministic BTreeMap).
    struct RawCircuit {
        members: Vec<u32>,
        pin_count: usize,
        has_bond: bool,
        beeped: bool,
    }
    let mut by_root: BTreeMap<usize, RawCircuit> = BTreeMap::new();
    for (slot, &id) in active_ids.iter().enumerate() {
        for global_port in 0..HCP_NEIGHBOR_COUNT {
            for pin_idx in 0..k {
                let node = pin_node(slot, global_port, pin_idx);
                let root = uf.find(node);
                let entry = by_root.entry(root).or_insert_with(|| RawCircuit {
                    members: Vec::new(),
                    pin_count: 0,
                    has_bond: false,
                    beeped: false,
                });
                entry.pin_count += 1;
                if bonded_pin[node] {
                    entry.has_bond = true;
                }
                if pin_beeped[node] {
                    entry.beeped = true;
                }
                if entry.members.last() != Some(&id) {
                    entry.members.push(id);
                }
            }
        }
    }

    // 4. Deliver received beeps to every particle owning a pin in a beeped circuit.
    let mut received_masks = vec![0u32; n];
    for (slot, &id) in active_ids.iter().enumerate() {
        let frame = agents[id as usize].frame;
        for local_port in 0..HCP_NEIGHBOR_COUNT {
            let global_port = frame.local_to_global_port(local_port);
            for pin_idx in 0..k {
                let node = pin_node(slot, global_port, pin_idx);
                let root = uf.find(node);
                if by_root.get(&root).is_some_and(|c| c.beeped) {
                    let pbit = partition_bit_for_pin(policy, local_port, pin_idx);
                    received_masks[slot] |= 1u32 << pbit;
                }
            }
        }
    }

    let mut beeps_received = 0u64;
    for (slot, &id) in active_ids.iter().enumerate() {
        let mask = received_masks[slot];
        let agent = &mut agents[id as usize];
        agent.received_beeps = mask;
        agent.pending_beeps = 0;
        beeps_received += u64::from(mask.count_ones());
    }

    // Report all multi-agent (or explicitly beeped) circuits cleanly.
    let mut circuits = Vec::new();
    let mut next_cid = 0u32;
    for rc in by_root.into_values() {
        if rc.has_bond || rc.beeped {
            circuits.push(CircuitSummary {
                id: next_cid,
                member_agents: rc.members,
                pin_count: rc.pin_count,
                beeped: rc.beeped,
            });
            next_cid += 1;
        }
    }

    CircuitStepOutcome {
        circuits,
        beeps_sent,
        beeps_received,
    }
}
