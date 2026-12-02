//! Local 12-neighbour communication and reconfigurable amoebot circuits (S#29).
//!
//! Models both:
//! - `CommunicationModel::Local`: explicit 1-byte per-port message exchange across
//!   bonded HCP neighbours, translated through each particle's `LocalFrame`.
//! - `CommunicationModel::Circuits`: Feldmann et al. (2022) reconfigurable pin circuits
//!   with deterministic union-find connected-pin components and synchronous circuit beeps.

use crate::agent::{Agent, AgentState};
use crate::config::GridPos;
pub use crate::config::PinConfigPolicy;
use crate::grid::{CellGrid, NO_AGENT};
use crate::lattice::{hcp_neighbors, hcp_opposite_port, HCP_NEIGHBOR_COUNT};
use std::collections::{BTreeMap, BTreeSet};

/// Most pins a particle can have: 12 ports with up to 4 pins each.
pub const MAX_PINS_PER_PARTICLE: usize = HCP_NEIGHBOR_COUNT * 4;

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
    /// The pin edges that actually join this circuit across two particles: one entry per bonded
    /// pin, sorted. Particles may share a circuit without being adjacent (a partition set
    /// carries it through a particle), so a renderer draws these, not the shared membership.
    pub bonds: Vec<CircuitBond>,
}

/// One bonded pin between two particles that hold adjacent cells.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CircuitBond {
    /// The particle with the smaller id.
    pub from: u32,
    /// The other particle.
    pub to: u32,
    /// Global port of `from` the bond leaves by (`0..12`).
    pub global_port: u8,
    /// Pin index on that edge (`0..pins_per_edge`).
    pub pin: u8,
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
pub fn sense_agent_neighbors(
    grid: &CellGrid,
    agent: &Agent,
) -> [LocalNeighborView; HCP_NEIGHBOR_COUNT] {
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

/// The bonds of the current configuration, built from the cells particles actually hold and
/// from nothing else. `(u, port, v)` says that the neighbour of `u`'s node across its global
/// `port` is a cell `v` holds (its node, or the node it is expanding into); the reciprocal
/// `(v, opposite port, u)` is listed too, so a bond is a pair of matching ports between two
/// genuinely adjacent held cells. A cell that only a planned move reserves (the grid shows its
/// planner as the occupant, `PushOrder::Outward`) and an empty cell are held by nobody and carry
/// no bond. A solidified particle holds nothing.
fn held_bonds(agents: &[Agent], active_ids: &[u32]) -> Vec<(u32, usize, u32)> {
    let mut holder: BTreeMap<GridPos, u32> = BTreeMap::new();
    for &id in active_ids {
        let a = &agents[id as usize];
        if a.state == AgentState::Solidified {
            continue;
        }
        holder.entry(a.pos()).or_insert(id);
        if a.state == AgentState::Expanding && a.target_pos() != a.pos() {
            holder.entry(a.target_pos()).or_insert(id);
        }
    }
    let mut bonds: BTreeSet<(u32, usize, u32)> = BTreeSet::new();
    for &u in active_ids {
        let a = &agents[u as usize];
        if a.state == AgentState::Solidified {
            continue;
        }
        for (gp, n) in hcp_neighbors(a.pos()).iter().enumerate() {
            if let Some(&v) = holder.get(n) {
                if v != u {
                    bonds.insert((u, gp, v));
                    bonds.insert((v, hcp_opposite_port(gp), u));
                }
            }
        }
    }
    bonds.into_iter().collect()
}

/// Exchanges 12-neighbour local port flags across all bonded active particles,
/// respecting both sender and receiver `LocalFrame` port mappings. Bonds exist only between
/// particles that hold adjacent cells ([`held_bonds`]).
/// Returns the number of neighbor messages delivered this round.
pub fn exchange_local_messages(agents: &mut [Agent], active_ids: &[u32]) -> u64 {
    // Stage incoming buffers so delivery is simultaneous and order-independent.
    let mut next_inboxes: BTreeMap<u32, [u8; HCP_NEIGHBOR_COUNT]> = active_ids
        .iter()
        .map(|&id| (id, [0u8; HCP_NEIGHBOR_COUNT]))
        .collect();
    let mut delivered = 0u64;

    for (u, global_port, v) in held_bonds(agents, active_ids) {
        let receiver = &agents[u as usize];
        let sender = &agents[v as usize];
        let local_port = receiver.frame.global_to_local_port(global_port);
        let sender_port = sender
            .frame
            .global_to_local_port(hcp_opposite_port(global_port));
        let msg = sender.outbox[sender_port];
        if let Some(inbox) = next_inboxes.get_mut(&u) {
            inbox[local_port] = msg;
            if msg != 0 {
                delivered += 1;
            }
        }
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

/// Returns the internal partition-set index for `(local_port, pin_idx)` under `policy`, for a
/// particle with `pins_per_edge` pins on each of its 12 ports (`1..=4`). It is below
/// [`MAX_PINS_PER_PARTICLE`] (48), so it is a bit of the 64-bit beep masks:
/// - `GlobalAndPlanar`: 0 for pin 0, otherwise 1 (in-plane ports) or 2 (out-of-plane);
/// - `AllConnected`: the pin index, so pin `k` of every port is one partition set;
/// - `Isolated`: `local_port * pins_per_edge + pin_idx`, one set for every pin of every port.
#[must_use]
#[inline]
#[allow(clippy::cast_possible_truncation)]
pub const fn partition_bit_for_pin(
    policy: PinConfigPolicy,
    local_port: usize,
    pin_idx: usize,
    pins_per_edge: u8,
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
        PinConfigPolicy::AllConnected => pin_idx as u8,
        PinConfigPolicy::Isolated => {
            let k = if pins_per_edge < 1 {
                1
            } else if pins_per_edge > 4 {
                4
            } else {
                pins_per_edge as usize
            };
            (local_port * k + pin_idx) as u8
        }
    }
}

/// Builds reconfigurable pin circuits over all active particles and propagates pending beeps
/// into `agent.received_beeps` for the next round.
#[allow(clippy::cast_possible_truncation)]
pub fn propagate_circuits(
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
    // The bonded pin edges themselves: (pin node of the lower id, bond), for the circuit snapshot.
    let mut bond_edges: Vec<(usize, CircuitBond)> = Vec::new();

    // 1. Connect external matching pins across every bond between held cells of active agents
    //    (reciprocal ports of two genuinely adjacent particles; never a reservation).
    for (u, global_port, v) in held_bonds(agents, active_ids) {
        let (Some(&slot), Some(&nbr_slot)) = (id_to_slot.get(&u), id_to_slot.get(&v)) else {
            continue;
        };
        let opp_port = hcp_opposite_port(global_port);
        for pin_idx in 0..k {
            let a = pin_node(slot, global_port, pin_idx);
            let b = pin_node(nbr_slot, opp_port, pin_idx);
            bonded_pin[a] = true;
            bonded_pin[b] = true;
            uf.union(a, b);
            // `held_bonds` lists each bond from both ends: record it once, from the lower id.
            if u < v {
                bond_edges.push((
                    a,
                    CircuitBond {
                        from: u,
                        to: v,
                        global_port: global_port as u8,
                        pin: pin_idx as u8,
                    },
                ));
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
        let mut first_in_part: [Option<usize>; 64] = [None; 64];
        for local_port in 0..HCP_NEIGHBOR_COUNT {
            let global_port = agent.frame.local_to_global_port(local_port);
            for pin_idx in 0..k {
                let pbit = usize::from(partition_bit_for_pin(
                    policy,
                    local_port,
                    pin_idx,
                    pins_per_edge,
                ));
                let node = pin_node(slot, global_port, pin_idx);
                if (pending & (1u64 << pbit)) != 0 {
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
        bonds: Vec<CircuitBond>,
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
                    bonds: Vec::new(),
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

    for (node, bond) in bond_edges {
        let root = uf.find(node);
        if let Some(rc) = by_root.get_mut(&root) {
            rc.bonds.push(bond);
        }
    }

    // 4. Deliver received beeps to every particle owning a pin in a beeped circuit.
    let mut received_masks = vec![0u64; n];
    for (slot, &id) in active_ids.iter().enumerate() {
        let frame = agents[id as usize].frame;
        for local_port in 0..HCP_NEIGHBOR_COUNT {
            let global_port = frame.local_to_global_port(local_port);
            for pin_idx in 0..k {
                let node = pin_node(slot, global_port, pin_idx);
                let root = uf.find(node);
                if by_root.get(&root).is_some_and(|c| c.beeped) {
                    let pbit = partition_bit_for_pin(policy, local_port, pin_idx, pins_per_edge);
                    received_masks[slot] |= 1u64 << pbit;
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
    for mut rc in by_root.into_values() {
        if rc.has_bond || rc.beeped {
            rc.bonds.sort_unstable();
            circuits.push(CircuitSummary {
                id: next_cid,
                member_agents: rc.members,
                pin_count: rc.pin_count,
                beeped: rc.beeped,
                bonds: rc.bonds,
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
