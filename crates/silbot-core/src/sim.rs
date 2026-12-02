//! Chain-push and discrete programmable matter simulator engine.
//!
//! Supports the original continuous-time SILBOT push-chain dynamics (100% bit-for-bit
//! parity when default `SimConfig` assumptions are used) as well as Mobility Matters
//! programmable-matter axes (S#26–S#31):
//! - S#26: Trapped/stranded agent detection, funnel removal, gradual force-solidification, completion.
//! - S#27: Per-particle local HCP orientation frames (`Full`, `Direction`, `Chirality`, `None`).
//! - S#28: Discrete activation schedulers (`Sequential`, `Synchronous`, `WeakAsync`, `StrongAsync`).
//! - S#29: Explicit 12-neighbour local messaging and reconfigurable amoebot pin circuits.
//! - S#30: Strict oblivious and bounded constant-bit memory + deterministic/randomized algorithms.
//! - S#31: Target shapes with cavities/holes + connectivity preservation & component tracking.

use crate::agent::{Agent, AgentState};
use crate::comm::{
    exchange_local_messages, propagate_circuits, sense_agent_neighbors, CircuitSummary,
    LocalNeighborView,
};
use crate::config::{
    validate_request, AlgorithmMode, BlockConfig, CommunicationModel, ConnectivityPolicy, GridPos,
    MemoryModel, OrientationModel, PinConfigPolicy, PushOrder, SchedulerMode, ShapePreset,
    SimConfig, CHANNEL_COLORS,
};
use crate::grid::{CellGrid, NO_AGENT};
use crate::lattice::{
    analyze_shape_holes, build_shape_cavity, grid_to_world, hcp_neighbors, hcp_port_between,
    LocalFrame, ShapeAnalysis, HCP_NEIGHBOR_COUNT,
};
use crate::rng::Rng;
use crate::structure::{build_solid_nodes_for_shape, SolidNode};
use std::collections::{BTreeMap, VecDeque};
pub use visuals::{ConflictRecord, HoleGroup, PinDot};

/// Diagnostic snapshot of a single agent for the interactive 3D inspector.
#[derive(Clone, Copy, Debug)]
pub struct AgentInspection {
    pub id: u32,
    pub pos: GridPos,
    pub target: GridPos,
    pub state: AgentState,
    pub progress: f64,
    pub pref_dir_x: i32,
    pub pref_dir_z: i32,
    pub last_pos: Option<GridPos>,
    pub can_move_further: bool,
    pub color_hex: u32,
    pub frame: LocalFrame,
    pub mem_state: u16,
    pub received_beeps: u64,
}

/// One completed round of the continuous mode: what happened in it and the particle
/// states when it ended. A round lasts [`Simulator::round_duration`], the time the
/// slowest single action (an expansion or a contraction) takes, so every particle can
/// be activated and finish one action within it. Reporting only: rounds never change
/// the run. Adapted from sohilthakur11/SILBOT-xx (commit 113bd3a).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RoundStats {
    /// 1-based round number.
    pub number: u64,
    /// Particles that started an expansion during the round.
    pub expanded: u64,
    /// Particles that finished contracting into their new node during the round.
    pub contracted: u64,
    /// Active particles in the expanded state (expanding, holding or contracting)
    /// and in the contracted state when the round ended.
    pub expanded_now: usize,
    pub contracted_now: usize,
}

/// Aggregated Mobility Matters assumption telemetry (S#26–S#31).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SimTelemetry {
    // S#26: PR #2 mechanics
    pub trapped_solidified_count: usize,
    pub solidify_queue_len: usize,
    pub simulation_complete: bool,
    // S#27: Orientation
    pub orientation: OrientationModel,
    // S#28: Scheduler
    pub scheduler: SchedulerMode,
    /// Scheduler ticks (`step_discrete` calls that had something to run).
    pub scheduler_rounds: u64,
    /// Particle activations (a `WeakAsync` activation is a Look; its Act comes a tick later).
    pub scheduler_activations: u64,
    /// Completed epochs: every particle active at the time was activated at least once since
    /// the last epoch ended. Counted apart from ticks: a tick activates a subset (`StrongAsync`,
    /// `WeakAsync`) or one particle (`Sequential`), a `Synchronous` round completes one epoch.
    pub scheduler_epochs: u64,
    pub conflict_aborts: u64,
    // S#29: Communication
    pub communication: CommunicationModel,
    pub local_messages_delivered: u64,
    pub circuit_count: usize,
    pub circuit_beeps_sent: u64,
    pub circuit_beeps_received: u64,
    // S#30: Memory & Algorithm
    pub memory: MemoryModel,
    pub algorithm: AlgorithmMode,
    pub random_decisions: u64,
    // S#31: Shape & Connectivity
    pub shape: ShapePreset,
    pub hole_count: usize,
    pub hole_cell_count: usize,
    pub hole_boundary_count: usize,
    pub is_simply_connected: bool,
    pub connectivity: ConnectivityPolicy,
    pub component_count: usize,
    pub max_component_count: usize,
    /// Whether the configuration at this endpoint is connected (at most one component of the
    /// contact graph). Under `MayDisconnect` a run may leave it disconnected; this records it.
    pub endpoint_connected: bool,
    pub disconnection_events: u64,
    pub connectivity_rejections: u64,
    // Push chains and rounds (continuous mode; adapted from sohilthakur11/SILBOT-xx 113bd3a)
    pub push_order: PushOrder,
    pub round_number: u64,
    pub last_round: RoundStats,
}

const DIAG_FALLS: [(i32, i32, i32); 4] = [(0, -1, 1), (0, -1, -1), (1, -1, 0), (-1, -1, 0)];
const DOWN_MOVES: [(i32, i32, i32); 5] =
    [(0, -1, 0), (0, -1, 1), (0, -1, -1), (1, -1, 0), (-1, -1, 0)];
const ALL_HORIZ_MOVES: [(i32, i32, i32); 4] = [(0, 0, 1), (0, 0, -1), (1, 0, 0), (-1, 0, 0)];

#[derive(Clone, Copy, Debug)]
struct MoveTarget {
    x: i32,
    y: i32,
    z: i32,
    is_falling: bool,
}

impl MoveTarget {
    const fn pos(self) -> GridPos {
        GridPos::new(self.x, self.y, self.z)
    }
}

/// A hypothetical change to the particle configuration, for the connectivity checks:
/// `(agent, Some(cell))` puts the agent on `cell` alone, `(agent, None)` takes it out of the
/// contact graph (it solidifies).
type Change = (u32, Option<GridPos>);

/// Core SILBOT 3D lattice cavity-filling simulator.
#[derive(Clone, Debug)]
pub struct Simulator {
    block: BlockConfig,
    grid: CellGrid,
    rng: Rng,
    agents: Vec<Agent>,
    active_ids: Vec<u32>,
    solidified_world: Vec<[f32; 3]>,
    funnels: Vec<GridPos>,
    funnel_world: Vec<[f32; 3]>,
    entry_nodes_count: usize,
    initial_cavity_cells: usize,
    is_auto_filling: bool,
    spawn_timer: f64,
    sim_time: f64,
    spawn_interval: f64,
    agent_speed: f64,
    fall_multiplier: f64,
    move_multiplier: f64,
    solidified_count: usize,
    logs: Vec<String>,

    // --- S#26: PR #2 mechanics ---
    detect_trapped: bool,
    trapped_scan_interval: f64,
    trapped_scan_timer: f64,
    trapped_solidified_count: usize,
    solidify_queue: VecDeque<u32>,
    solidify_queue_interval: f64,
    solidify_queue_timer: f64,
    is_force_solidifying: bool,
    force_solidify_triggered: bool,
    auto_complete: bool,
    simulation_complete: bool,

    // --- S#27: Orientation ---
    orientation: OrientationModel,

    // --- S#28: Scheduler ---
    scheduler: SchedulerMode,
    scheduler_cursor: usize,
    scheduler_rounds: u64,
    scheduler_activations: u64,
    conflict_aborts: u64,
    fair_epoch_done: Vec<bool>,
    scheduler_epochs: u64,
    /// `WeakAsync`: moves a particle has looked at (and not yet acted on), by particle id.
    weak_pending: BTreeMap<u32, MoveTarget>,
    /// The conflicts of the last discrete tick, for the page's pictures.
    last_conflicts: Vec<ConflictRecord>,
    /// The holes of the shape, each with its rim.
    hole_groups: Vec<HoleGroup>,

    // --- S#29: Communication ---
    communication: CommunicationModel,
    circuit_pins_per_edge: u8,
    pin_policy: PinConfigPolicy,
    local_messages_delivered: u64,
    circuit_beeps_sent: u64,
    circuit_beeps_received: u64,
    last_circuits: Vec<CircuitSummary>,

    // --- S#30: Memory & Algorithm ---
    memory: MemoryModel,
    algorithm: AlgorithmMode,
    random_decisions: u64,

    // --- S#31: Shape & Connectivity ---
    shape: ShapePreset,
    shape_analysis: ShapeAnalysis,
    connectivity: ConnectivityPolicy,
    component_count: usize,
    max_component_count: usize,
    disconnection_events: u64,
    connectivity_rejections: u64,

    // --- Push chains and rounds (adapted from sohilthakur11/SILBOT-xx 113bd3a) ---
    push_order: PushOrder,
    round_number: u64,
    round_timer: f64,
    round_expanded: u64,
    round_contracted: u64,
    last_round: RoundStats,
}

impl Simulator {
    /// Creates a new simulator from `config`.
    ///
    /// # Panics
    /// Panics when `config` breaks the limits of [`validate_request`] (an oversized block, a far
    /// or too numerous cavity, a grid over `MAX_GRID_CELLS`). Check with `validate_request` (or
    /// use [`Self::try_new`]) before building from untrusted input.
    #[must_use]
    pub fn new(config: &SimConfig) -> Self {
        Self::try_new(config).unwrap_or_else(|e| panic!("invalid SimConfig: {e}"))
    }

    /// Creates a new simulator from `config`, or says which limit of [`validate_request`] it
    /// breaks, before anything is allocated.
    ///
    /// # Errors
    /// Returns the reason when the block, the cavity or the grid size is out of bounds.
    pub fn try_new(config: &SimConfig) -> Result<Self, String> {
        validate_request(config, &[], None)?;
        Ok(Self::build(config))
    }

    fn build(config: &SimConfig) -> Self {
        let (cavity_cells, entry_nodes_count) = match &config.cavity_cells {
            Some(cells) if !cells.is_empty() => {
                let mut entry = 0usize;
                let mut list = Vec::with_capacity(cells.len());
                for &[x, y, z] in cells {
                    list.push(GridPos::new(x, y, z));
                    if z == 0 {
                        entry += 1;
                    }
                }
                (list, entry)
            }
            _ => {
                let (cavity, entries) = build_shape_cavity(config.block, config.shape);
                (cavity, entries.len())
            }
        };

        let mut grid = CellGrid::new(config.block, &cavity_cells);
        let initial_cavity_cells = grid.cavity_count();
        let shape_analysis = analyze_shape_holes(&cavity_cells);
        let hole_groups = visuals::group_holes(
            &shape_analysis.hole_cells,
            &shape_analysis.hole_boundary_cells,
        );
        for &pos in &shape_analysis.hole_boundary_cells {
            grid.set_hole_boundary(pos.x, pos.y, pos.z);
        }

        Self {
            block: config.block,
            grid,
            rng: Rng::new(config.seed),
            agents: Vec::with_capacity(256),
            active_ids: Vec::with_capacity(256),
            solidified_world: Vec::with_capacity(initial_cavity_cells),
            funnels: Vec::new(),
            funnel_world: Vec::new(),
            entry_nodes_count,
            initial_cavity_cells,
            is_auto_filling: false,
            spawn_timer: 0.0,
            sim_time: 0.0,
            spawn_interval: config.spawn_interval.max(0.01),
            agent_speed: config.agent_speed.max(0.05),
            fall_multiplier: config.fall_multiplier.max(0.1),
            move_multiplier: config.move_multiplier.max(0.1),
            solidified_count: 0,
            logs: Vec::new(),

            detect_trapped: config.detect_trapped,
            trapped_scan_interval: config.trapped_scan_interval.max(0.01),
            trapped_scan_timer: 0.0,
            trapped_solidified_count: 0,
            solidify_queue: VecDeque::new(),
            solidify_queue_interval: config.solidify_queue_interval.max(0.0),
            solidify_queue_timer: 0.0,
            is_force_solidifying: false,
            force_solidify_triggered: false,
            auto_complete: config.auto_complete,
            simulation_complete: false,

            orientation: config.orientation,

            scheduler: config.scheduler,
            scheduler_cursor: 0,
            scheduler_rounds: 0,
            scheduler_activations: 0,
            conflict_aborts: 0,
            fair_epoch_done: Vec::with_capacity(256),
            scheduler_epochs: 0,
            weak_pending: BTreeMap::new(),
            last_conflicts: Vec::new(),
            hole_groups,

            communication: config.communication,
            circuit_pins_per_edge: config.circuit_pins_per_edge.clamp(1, 4),
            pin_policy: config.pin_policy,
            local_messages_delivered: 0,
            circuit_beeps_sent: 0,
            circuit_beeps_received: 0,
            last_circuits: Vec::new(),

            memory: config.memory,
            algorithm: config.algorithm,
            random_decisions: 0,

            shape: config.shape,
            shape_analysis,
            connectivity: config.connectivity,
            component_count: 0,
            max_component_count: 0,
            disconnection_events: 0,
            connectivity_rejections: 0,

            push_order: config.push_order,
            round_number: 0,
            round_timer: 0.0,
            round_expanded: 0,
            round_contracted: 0,
            last_round: RoundStats::default(),
        }
    }

    /// Returns `true` when movement uses the exact legacy parity fast path.
    #[inline]
    const fn uses_legacy_move_rules(&self) -> bool {
        matches!(self.orientation, OrientationModel::Full)
            && matches!(self.memory, MemoryModel::Standard)
            && matches!(self.algorithm, AlgorithmMode::Deterministic)
            && matches!(self.communication, CommunicationModel::Implicit)
            && matches!(self.connectivity, ConnectivityPolicy::Unchecked)
    }

    /// Builds the static solid structure nodes for rendering and raycasting.
    #[must_use]
    pub fn build_structure(&self) -> Vec<SolidNode> {
        build_solid_nodes_for_shape(self.block, &self.grid, self.shape)
    }

    #[must_use]
    pub const fn block(&self) -> BlockConfig {
        self.block
    }

    #[must_use]
    pub const fn initial_cavity_cells(&self) -> usize {
        self.initial_cavity_cells
    }

    #[must_use]
    pub const fn remaining_cavity_cells(&self) -> usize {
        self.grid.cavity_count()
    }

    #[must_use]
    pub const fn entry_nodes_count(&self) -> usize {
        self.entry_nodes_count
    }

    #[must_use]
    pub const fn solidified_count(&self) -> usize {
        self.solidified_count
    }

    #[must_use]
    pub fn active_agent_count(&self) -> usize {
        self.active_ids.len()
    }

    #[must_use]
    pub const fn occupied_cells(&self) -> usize {
        self.grid.occupied_count()
    }

    #[must_use]
    pub const fn is_auto_filling(&self) -> bool {
        self.is_auto_filling
    }

    #[must_use]
    pub const fn sim_time(&self) -> f64 {
        self.sim_time
    }

    #[must_use]
    pub const fn spawn_interval(&self) -> f64 {
        self.spawn_interval
    }

    pub fn set_spawn_interval(&mut self, seconds: f64) {
        self.spawn_interval = seconds.clamp(0.02, 2.0);
    }

    #[must_use]
    pub const fn agent_speed(&self) -> f64 {
        self.agent_speed
    }

    pub fn set_agent_speed(&mut self, speed: f64) {
        self.agent_speed = speed.clamp(0.1, 6.0);
    }

    #[must_use]
    pub const fn orientation(&self) -> OrientationModel {
        self.orientation
    }

    #[must_use]
    pub const fn scheduler(&self) -> SchedulerMode {
        self.scheduler
    }

    #[must_use]
    pub const fn communication(&self) -> CommunicationModel {
        self.communication
    }

    #[must_use]
    pub const fn memory(&self) -> MemoryModel {
        self.memory
    }

    #[must_use]
    pub const fn algorithm(&self) -> AlgorithmMode {
        self.algorithm
    }

    #[must_use]
    pub const fn shape(&self) -> ShapePreset {
        self.shape
    }

    #[must_use]
    pub const fn connectivity(&self) -> ConnectivityPolicy {
        self.connectivity
    }

    #[must_use]
    pub const fn is_complete(&self) -> bool {
        self.simulation_complete
    }

    #[must_use]
    pub fn solidify_queue_len(&self) -> usize {
        self.solidify_queue.len()
    }

    #[must_use]
    pub const fn trapped_solidified_count(&self) -> usize {
        self.trapped_solidified_count
    }

    #[must_use]
    pub const fn shape_analysis(&self) -> &ShapeAnalysis {
        &self.shape_analysis
    }

    #[must_use]
    pub const fn hole_count(&self) -> usize {
        self.shape_analysis.hole_count
    }

    #[must_use]
    pub fn hole_boundary_cells(&self) -> &[GridPos] {
        &self.shape_analysis.hole_boundary_cells
    }

    #[must_use]
    pub fn is_hole_boundary(&self, pos: GridPos) -> bool {
        self.grid.is_hole_boundary(pos.x, pos.y, pos.z)
    }

    #[must_use]
    pub const fn local_messages_delivered(&self) -> u64 {
        self.local_messages_delivered
    }

    #[must_use]
    pub const fn circuit_beeps_sent(&self) -> u64 {
        self.circuit_beeps_sent
    }

    #[must_use]
    pub const fn circuit_beeps_received(&self) -> u64 {
        self.circuit_beeps_received
    }

    #[must_use]
    pub fn last_circuits(&self) -> &[CircuitSummary] {
        &self.last_circuits
    }

    #[must_use]
    pub const fn scheduler_rounds(&self) -> u64 {
        self.scheduler_rounds
    }

    #[must_use]
    pub const fn scheduler_activations(&self) -> u64 {
        self.scheduler_activations
    }

    #[must_use]
    pub const fn conflict_aborts(&self) -> u64 {
        self.conflict_aborts
    }

    #[must_use]
    pub const fn random_decisions(&self) -> u64 {
        self.random_decisions
    }

    #[must_use]
    pub const fn connectivity_rejections(&self) -> u64 {
        self.connectivity_rejections
    }

    #[must_use]
    pub const fn disconnection_events(&self) -> u64 {
        self.disconnection_events
    }

    #[must_use]
    pub const fn max_component_count(&self) -> usize {
        self.max_component_count
    }

    #[must_use]
    pub const fn push_order(&self) -> PushOrder {
        self.push_order
    }

    /// Number of completed rounds (continuous mode; see [`RoundStats`]).
    #[must_use]
    pub const fn round_number(&self) -> u64 {
        self.round_number
    }

    /// The most recently completed round (all zero before the first one ends).
    #[must_use]
    pub const fn last_round(&self) -> RoundStats {
        self.last_round
    }

    /// Simulated seconds one round lasts: the slowest single action (an expansion or a
    /// contraction), `1 / (agent_speed * min(fall_multiplier, move_multiplier))`.
    #[must_use]
    pub fn round_duration(&self) -> f64 {
        1.0 / (self.agent_speed * self.fall_multiplier.min(self.move_multiplier))
    }

    /// Particles by state: contracted, expanding, holding fully expanded (waiting for
    /// its target to be vacated), contracting, solidified.
    #[must_use]
    pub fn state_counts(&self) -> [usize; 5] {
        let mut counts = [0; 5];
        for agent in &self.agents {
            let i = match agent.state {
                AgentState::Contracted => 0,
                AgentState::Expanding if agent.is_fully_expanded() => 2,
                AgentState::Expanding => 1,
                AgentState::Contracting => 3,
                AgentState::Solidified => 4,
            };
            counts[i] += 1;
        }
        counts
    }

    /// Returns a complete telemetry snapshot covering S#26–S#31.
    #[must_use]
    pub fn telemetry(&self) -> SimTelemetry {
        let component_count = self.count_particle_components();
        let max_component_count = self.max_component_count.max(component_count);
        SimTelemetry {
            trapped_solidified_count: self.trapped_solidified_count,
            solidify_queue_len: self.solidify_queue.len(),
            simulation_complete: self.simulation_complete,
            orientation: self.orientation,
            scheduler: self.scheduler,
            scheduler_rounds: self.scheduler_rounds,
            scheduler_activations: self.scheduler_activations,
            scheduler_epochs: self.scheduler_epochs,
            conflict_aborts: self.conflict_aborts,
            communication: self.communication,
            local_messages_delivered: self.local_messages_delivered,
            circuit_count: self.last_circuits.len(),
            circuit_beeps_sent: self.circuit_beeps_sent,
            circuit_beeps_received: self.circuit_beeps_received,
            memory: self.memory,
            algorithm: self.algorithm,
            random_decisions: self.random_decisions,
            shape: self.shape,
            hole_count: self.shape_analysis.hole_count,
            hole_cell_count: self.shape_analysis.hole_cells.len(),
            hole_boundary_count: self.shape_analysis.hole_boundary_cells.len(),
            is_simply_connected: self.shape_analysis.is_simply_connected,
            connectivity: self.connectivity,
            component_count,
            max_component_count,
            endpoint_connected: component_count <= 1,
            disconnection_events: self.disconnection_events,
            connectivity_rejections: self.connectivity_rejections,
            push_order: self.push_order,
            round_number: self.round_number,
            last_round: self.last_round,
        }
    }

    #[must_use]
    pub fn funnels(&self) -> &[GridPos] {
        &self.funnels
    }

    #[must_use]
    pub fn funnel_world_positions(&self) -> &[[f32; 3]] {
        &self.funnel_world
    }

    #[must_use]
    pub fn solidified_world_positions(&self) -> &[[f32; 3]] {
        &self.solidified_world
    }

    /// Iterates active agents in exact creation order.
    pub fn active_agents(&self) -> impl Iterator<Item = &Agent> {
        self.active_ids.iter().map(|&id| &self.agents[id as usize])
    }

    /// Iterates `(agent_id, &Agent)` for every active agent in creation order.
    pub fn active_agent_entries(&self) -> impl Iterator<Item = (u32, &Agent)> {
        self.active_ids
            .iter()
            .map(|&id| (id, &self.agents[id as usize]))
    }

    /// Returns a reference to an agent by ID (active or solidified).
    #[must_use]
    pub fn agent(&self, agent_id: u32) -> Option<&Agent> {
        self.agents.get(agent_id as usize)
    }

    /// Returns detailed diagnostic state for an agent ID.
    #[must_use]
    pub fn inspect_agent(&self, agent_id: u32) -> Option<AgentInspection> {
        let a = self.agents.get(agent_id as usize)?;
        Some(AgentInspection {
            id: agent_id,
            pos: GridPos::new(a.x, a.y, a.z),
            target: GridPos::new(a.target_x, a.target_y, a.target_z),
            state: a.state,
            progress: a.progress,
            pref_dir_x: a.pref_dir_x,
            pref_dir_z: a.pref_dir_z,
            last_pos: a.last_pos,
            can_move_further: self.can_move_further_for_agent(a),
            color_hex: a.color_hex(),
            frame: a.frame,
            mem_state: a.mem_state,
            received_beeps: a.received_beeps,
        })
    }

    /// Senses the 12 HCP neighbours of `agent_id` ordered in that agent's local frame (S#27, S#29).
    #[must_use]
    pub fn sense_agent_neighbors(
        &self,
        agent_id: u32,
    ) -> Option<[LocalNeighborView; HCP_NEIGHBOR_COUNT]> {
        let agent = self.agents.get(agent_id as usize)?;
        let mut view = sense_agent_neighbors(&self.grid, agent);
        // The grid also shows a cell reserved for a planned move as occupied; a particle
        // senses only what physically holds the cell.
        for slot in &mut view {
            if let Some(occ) = slot.occupant {
                if !self.holds_cell(occ, slot.pos, &[]) {
                    slot.occupant = None;
                }
            }
        }
        Some(view)
    }

    /// Stages a 1-byte outgoing message on `local_port` (`0..12`) of `agent_id` (S#29).
    pub fn set_agent_outbox(&mut self, agent_id: u32, local_port: usize, msg: u8) -> bool {
        if local_port >= HCP_NEIGHBOR_COUNT {
            return false;
        }
        let Some(agent) = self.agents.get_mut(agent_id as usize) else {
            return false;
        };
        agent.outbox[local_port] = msg;
        true
    }

    /// Queues circuit beep partition bits on `agent_id` for the next circuit round (S#29).
    pub fn set_agent_pending_beeps(&mut self, agent_id: u32, mask: u64) -> bool {
        let Some(agent) = self.agents.get_mut(agent_id as usize) else {
            return false;
        };
        agent.pending_beeps = mask;
        true
    }

    /// Writes `value` into `agent_id`'s bounded memory register, masked by `MemoryModel::state_mask` (S#30).
    pub fn set_agent_mem_state(&mut self, agent_id: u32, value: u16) -> Option<u16> {
        let mask = self.memory.state_mask();
        let agent = self.agents.get_mut(agent_id as usize)?;
        agent.mem_state = value & mask;
        Some(agent.mem_state)
    }

    /// Directly places a new particle at `pos` if unblocked (useful for tests & custom scenarios).
    pub fn spawn_agent_at(&mut self, pos: GridPos) -> Option<u32> {
        if !self.grid.ensure_contains(pos.x, pos.y, pos.z) {
            return None;
        }
        let id = self.create_agent_at(pos.x, pos.y, pos.z)?;
        if !matches!(self.connectivity, ConnectivityPolicy::Unchecked) {
            self.refresh_connectivity_telemetry(false);
        }
        Some(id)
    }

    /// Collects world positions of all currently unfilled cavity cells.
    pub fn collect_cavity_world_positions(
        &self,
        coords_scratch: &mut Vec<GridPos>,
        out: &mut Vec<[f32; 3]>,
    ) {
        self.grid.collect_cavity_coords(coords_scratch);
        out.clear();
        out.reserve(coords_scratch.len());
        for &c in coords_scratch.iter() {
            out.push(grid_to_world(c.x, c.y, c.z).to_f32());
        }
    }

    /// Suggests a valid default funnel position for the current shape (top of cavity for non-default shapes).
    #[must_use]
    pub fn default_funnel_pos(&self) -> GridPos {
        if matches!(self.shape, ShapePreset::DefaultTunnel) {
            return GridPos::new(self.block.width / 2, self.block.height - 2, 0);
        }
        let mut coords = Vec::new();
        self.grid.collect_cavity_coords(&mut coords);
        if let Some(best) = coords
            .into_iter()
            .max_by_key(|p| (p.y, -p.z, -(p.x - self.block.width / 2).abs()))
        {
            best
        } else {
            GridPos::new(self.block.width / 2, self.block.height - 2, 0)
        }
    }

    /// Removes the funnel at `(x, z)` if present.
    pub fn remove_funnel_at(&mut self, x: i32, z: i32) -> bool {
        if let Some(idx) = self.funnels.iter().position(|f| f.x == x && f.z == z) {
            let removed = self.funnels.remove(idx);
            self.funnel_world.remove(idx);
            self.logs.push(format!(
                "Funnel removed from Grid({}, {}, {})",
                removed.x, removed.y, removed.z
            ));
            if self.funnels.is_empty() {
                self.is_auto_filling = false;
            }
            return true;
        }
        false
    }

    /// Removes all placed funnels and stops auto-fill.
    pub fn clear_funnels(&mut self) {
        if !self.funnels.is_empty() {
            self.funnels.clear();
            self.funnel_world.clear();
            self.is_auto_filling = false;
            self.logs.push("All funnels cleared.".to_owned());
        }
    }

    /// Dynamic funnel removal (S#26, ported from PR #2 `removeFunnels`).
    /// Removes all placed funnels, halts auto-fill, and returns the number of funnels removed.
    pub fn remove_funnels(&mut self) -> usize {
        let count = self.funnels.len();
        if count > 0 {
            self.funnels.clear();
            self.funnel_world.clear();
            self.is_auto_filling = false;
            self.logs.push(format!("Removed {count} funnel(s)."));
        }
        count
    }

    /// Drains newly emitted simulator log messages (funnel placement, solidification milestones).
    pub fn drain_logs(&mut self) -> Vec<String> {
        std::mem::take(&mut self.logs)
    }

    #[must_use]
    pub fn logs(&self) -> &[String] {
        &self.logs
    }

    /// Places a funnel above `node` if no funnel already shares `(x, z)`.
    /// Returns `true` when a new funnel was placed.
    pub fn place_funnel_at_node(&mut self, node: GridPos) -> bool {
        if self.funnels.iter().any(|f| f.x == node.x && f.z == node.z) {
            return false;
        }
        if !self.grid.ensure_contains(node.x, node.y, node.z) {
            return false;
        }
        self.funnels.push(node);
        self.funnel_world
            .push(grid_to_world(node.x, node.y, node.z).to_f32());
        self.logs.push(format!(
            "Funnel placed at Grid({}, {}, {})",
            node.x, node.y, node.z
        ));
        true
    }

    pub fn toggle_auto_fill(&mut self, enabled: bool) {
        self.is_auto_filling = enabled;
    }

    // -------------------------------------------------------------------------
    // S#26: Trapped/stranded detection, gradual force-solidify, completion
    // -------------------------------------------------------------------------

    /// Returns `true` if `agent_id` is currently idle and trapped (no unblocked candidate move
    /// and no reachable moving agent in its push-closure). Ported from PR #2 `checkTrapped`.
    #[must_use]
    pub fn check_trapped(&self, agent_id: u32) -> bool {
        let Some(root) = self.agents.get(agent_id as usize) else {
            return false;
        };
        if !root.is_idle() {
            return false;
        }

        let mut visited = vec![false; self.agents.len()];
        let mut queue = VecDeque::new();
        visited[agent_id as usize] = true;
        queue.push_back(agent_id);

        while let Some(curr_id) = queue.pop_front() {
            let a = &self.agents[curr_id as usize];
            let candidates = self.candidate_positions_for_trapped(a);
            for pos in candidates {
                if self.grid.is_wall(pos.x, pos.y, pos.z) {
                    continue;
                }
                let occ = self.grid.occupant(pos.x, pos.y, pos.z);
                if occ == NO_AGENT {
                    // Found an open reachable cell -> not trapped!
                    return false;
                }
                if occ == curr_id {
                    continue;
                }
                let Some(nbr) = self.agents.get(occ as usize) else {
                    continue;
                };
                if !nbr.is_idle() {
                    // Neighbor is actively moving (Expanding/Contracting) -> not permanently trapped.
                    if nbr.state != AgentState::Solidified {
                        return false;
                    }
                    continue;
                }
                if !visited[occ as usize] {
                    visited[occ as usize] = true;
                    queue.push_back(occ);
                }
            }
        }
        true
    }

    /// Scans active particles for a stranded/trapped idle particle and solidifies at most one
    /// (deepest lowest-`y` cavity particle first for determinism). Ported from PR #2 `scanForStrandedAgent`.
    pub fn scan_for_stranded_agent(&mut self) -> Option<u32> {
        let mut candidates: Vec<(bool, i32, u32)> = Vec::new();
        for &id in &self.active_ids {
            let a = &self.agents[id as usize];
            if !a.is_idle() || a.planned.is_some() {
                continue;
            }
            if !self.check_trapped(id) {
                continue;
            }
            let in_cavity = self.grid.is_cavity(a.x, a.y, a.z);
            candidates.push((!in_cavity, a.y, id));
        }
        candidates.sort_unstable();

        // The first candidate whose solidification is allowed: under `Connected` a particle
        // whose removal would split the configuration (a bridge) waits for the others.
        for (_, _, stranded_id) in candidates {
            let pos = self.agents[stranded_id as usize].pos();
            if !self.solidify(stranded_id, true) {
                continue;
            }
            self.trapped_solidified_count += 1;
            self.logs.push(format!(
                "Stranded agent #{stranded_id} solidified at Grid({}, {}, {})",
                pos.x, pos.y, pos.z
            ));
            return Some(stranded_id);
        }
        None
    }

    /// Stops auto-fill and queues all remaining active agents bottom-up for gradual solidification
    /// via `process_solidify_queue`. Ported from PR #2 `forceSolidifyAll`.
    pub fn force_solidify_all(&mut self) -> usize {
        self.is_auto_filling = false;
        self.is_force_solidifying = true;
        self.force_solidify_triggered = true;

        let mut already_queued = vec![false; self.agents.len()];
        for &id in &self.solidify_queue {
            if let Some(slot) = already_queued.get_mut(id as usize) {
                *slot = true;
            }
        }

        let mut to_add: Vec<u32> = self
            .active_ids
            .iter()
            .copied()
            .filter(|&id| !already_queued.get(id as usize).copied().unwrap_or(false))
            .collect();

        // Deterministic bottom-up solidification order.
        to_add.sort_by_key(|&id| {
            let a = &self.agents[id as usize];
            (a.y, a.z, a.x, id)
        });

        let added = to_add.len();
        for id in to_add {
            self.solidify_queue.push_back(id);
        }
        if added > 0 {
            self.logs.push(format!(
                "Force solidify queued for {added} active agent(s)."
            ));
        }
        added
    }

    /// Processes queued forced solidifications over `dt` seconds according to
    /// `solidify_queue_interval`. Ported from PR #2 `processSolidifyQueue`.
    pub fn process_solidify_queue(&mut self, dt: f64) -> usize {
        if self.solidify_queue.is_empty() {
            self.is_force_solidifying = false;
            return 0;
        }

        let mut solidified_now = 0usize;
        if self.solidify_queue_interval <= 0.0 {
            // Passes over the queue: a particle the connectivity policy refuses (a bridge)
            // goes to the back and is tried again once the others have gone.
            loop {
                let mut progress = false;
                for _ in 0..self.solidify_queue.len() {
                    let Some(id) = self.solidify_queue.pop_front() else {
                        break;
                    };
                    if self.agents[id as usize].state == AgentState::Solidified {
                        continue;
                    }
                    if self.solidify(id, true) {
                        solidified_now += 1;
                        progress = true;
                    } else {
                        self.solidify_queue.push_back(id);
                    }
                }
                if !progress || self.solidify_queue.is_empty() {
                    break;
                }
            }
            if self.solidify_queue.is_empty() {
                self.is_force_solidifying = false;
            }
            return solidified_now;
        }

        self.solidify_queue_timer += dt;
        while self.solidify_queue_timer >= self.solidify_queue_interval {
            self.solidify_queue_timer -= self.solidify_queue_interval;
            let mut did_one = false;
            for _ in 0..self.solidify_queue.len() {
                let Some(id) = self.solidify_queue.pop_front() else {
                    break;
                };
                if self.agents[id as usize].state == AgentState::Solidified {
                    continue;
                }
                if self.solidify(id, true) {
                    solidified_now += 1;
                    did_one = true;
                    break;
                }
                self.solidify_queue.push_back(id);
            }
            if !did_one {
                break;
            }
        }

        if self.solidify_queue.is_empty() {
            self.is_force_solidifying = false;
        }
        solidified_now
    }

    /// Checks whether a funnel's spawn/feed mouth is completely blocked (cannot accept a particle).
    #[must_use]
    fn is_funnel_blocked(&self, funnel_node: GridPos) -> bool {
        let spawn_y = funnel_node.y + 1;
        if self.grid.is_wall(funnel_node.x, spawn_y, funnel_node.z) {
            return true;
        }
        let occ = self.grid.occupant(funnel_node.x, spawn_y, funnel_node.z);
        if occ == NO_AGENT {
            return false;
        }
        let feed_y = spawn_y + 1;
        if self.is_node_blocked(funnel_node.x, feed_y, funnel_node.z, NO_AGENT, false) {
            return true;
        }
        self.check_trapped(occ)
    }

    /// Detects simulation completion (empty cavity or all funnels blocked with all active
    /// particles trapped), triggering `force_solidify_all` and `remove_funnels` when ready.
    /// Ported from PR #2 `checkIfSimulationComplete`.
    pub fn check_simulation_complete(&mut self) -> bool {
        if self.simulation_complete {
            return true;
        }

        let cavity_empty = self.grid.cavity_count() == 0;
        let all_funnels_blocked =
            !self.funnels.is_empty() && self.funnels.iter().all(|&f| self.is_funnel_blocked(f));
        let all_active_trapped =
            !self.active_ids.is_empty() && self.active_ids.iter().all(|&id| self.check_trapped(id));

        if (cavity_empty || (all_funnels_blocked && all_active_trapped))
            && !self.active_ids.is_empty()
            && !self.is_force_solidifying
        {
            let _ = self.remove_funnels();
            let _ = self.force_solidify_all();
        }

        if self.active_ids.is_empty()
            && self.solidify_queue.is_empty()
            && (cavity_empty || self.force_solidify_triggered)
        {
            let _ = self.remove_funnels();
            self.is_force_solidifying = false;
            self.simulation_complete = true;
            self.logs.push(format!(
                "Simulation complete: {} particles solidified.",
                self.solidified_count
            ));
            return true;
        }

        false
    }

    // -------------------------------------------------------------------------
    // S#31: Connectivity analysis & move guard
    // -------------------------------------------------------------------------

    /// Counts connected components in the contact graph of the active particles: two
    /// particles touch when a cell one physically holds equals or is an HCP neighbour of
    /// a cell the other holds. A particle holds its node and, while expanding, the node
    /// it expands into; a cell only reserved for a planned move is not held
    /// (`docs/core-schema.md`, "Connectivity").
    #[must_use]
    pub fn count_particle_components(&self) -> usize {
        self.count_components_with(&[])
    }

    /// As [`Self::count_particle_components`] with the move `(agent, from, to)` applied.
    #[cfg(test)]
    fn count_particle_components_override(&self, moved: Option<(u32, GridPos, GridPos)>) -> usize {
        match moved {
            Some((id, _, to)) => self.count_components_with(&[(id, Some(to))]),
            None => self.count_components_with(&[]),
        }
    }

    /// Returns `true` if moving `agent_id` to `target` does not increase the number of
    /// connected components of the contact graph ([`Self::count_particle_components`]).
    /// After the move the agent holds only `target`; everyone else stays as now, so a
    /// particle still on `target` (one being pushed) touches it there.
    #[must_use]
    pub fn move_preserves_connectivity(&self, agent_id: u32, target: GridPos) -> bool {
        if self.active_ids.len() <= 1 {
            return true;
        }
        let Some(agent) = self.agents.get(agent_id as usize) else {
            return true;
        };
        if agent.pos() == target {
            return true;
        }
        self.changes_preserve_connectivity(&[(agent_id, Some(target))])
    }

    /// Returns `true` if the moves `(agent, target)` applied together (each agent then holds
    /// only its target) do not increase the number of connected components. Used for the
    /// simultaneous moves of a `Synchronous` round: the batch is judged as a whole, not
    /// one move at a time against a configuration that no longer exists.
    #[must_use]
    pub fn moves_preserve_connectivity(&self, moves: &[(u32, GridPos)]) -> bool {
        let changes: Vec<Change> = moves.iter().map(|&(id, to)| (id, Some(to))).collect();
        self.changes_preserve_connectivity(&changes)
    }

    /// Returns `true` if taking `agent_id` out of the contact graph (it solidifies) does not
    /// increase the number of connected components.
    #[must_use]
    pub fn solidify_preserves_connectivity(&self, agent_id: u32) -> bool {
        self.changes_preserve_connectivity(&[(agent_id, None)])
    }

    /// Returns `true` if a new particle at `pos` would touch the current configuration, so
    /// that spawning it does not add a component (always true for the first particle).
    #[must_use]
    pub fn spawn_preserves_connectivity(&self, pos: GridPos) -> bool {
        let nbrs = hcp_neighbors(pos);
        let mut any_live = false;
        for &id in &self.active_ids {
            if self.agents[id as usize].state == AgentState::Solidified {
                continue;
            }
            any_live = true;
            let (cells, n) = self.held_cells(id, &[]);
            if cells[..n].iter().any(|&c| c == pos || nbrs.contains(&c)) {
                return true;
            }
        }
        !any_live
    }

    fn changes_preserve_connectivity(&self, changes: &[Change]) -> bool {
        let before = self.count_components_with(&[]);
        let after = self.count_components_with(changes);
        after <= before
    }

    /// The cells particle `id` physically holds: its node, and while it expands (or holds
    /// fully expanded) the node it expands into. A cell that is only reserved for a
    /// planned move (`PushOrder::Outward`) is not held. `changes` is a hypothetical set of
    /// `(agent, Some(cell))` moves (that agent holds only `cell`) and `(agent, None)`
    /// removals (it holds nothing).
    fn held_cells(&self, id: u32, changes: &[Change]) -> ([GridPos; 2], usize) {
        if let Some(&(_, to)) = changes.iter().find(|c| c.0 == id) {
            return match to {
                Some(p) => ([p; 2], 1),
                None => ([GridPos::new(0, 0, 0); 2], 0),
            };
        }
        let a = &self.agents[id as usize];
        let pos = a.pos();
        if a.state == AgentState::Expanding && a.target_pos() != pos {
            ([pos, a.target_pos()], 2)
        } else {
            ([pos; 2], 1)
        }
    }

    fn holds_cell(&self, id: u32, cell: GridPos, changes: &[Change]) -> bool {
        if self.agents[id as usize].state == AgentState::Solidified {
            return false;
        }
        let (cells, n) = self.held_cells(id, changes);
        cells[..n].contains(&cell)
    }

    /// Components of the contact graph of the active particles: two particles touch when
    /// a cell one holds equals or is an HCP neighbour of a cell the other holds
    /// ([`Self::held_cells`]). The grid's occupant of a cell is not always a holder (a
    /// reserved free cell, or the node of a pushed particle that shows the particle
    /// expanding into it), so each look-up is checked against what the occupant holds,
    /// and held cells the grid does not show are listed apart (`hidden`, usually empty).
    /// The count is the same as a search over held cells alone (`push_wave_tests`).
    ///
    /// Only live particles count: a solidified one, or a stale entry of `active_ids` while
    /// the continuous update is compacting it, is not a node.
    fn count_components_with(&self, changes: &[Change]) -> usize {
        let mut live: Vec<u32> = self
            .active_ids
            .iter()
            .copied()
            .filter(|&id| {
                self.agents[id as usize].state != AgentState::Solidified
                    && !changes.iter().any(|c| c.0 == id && c.1.is_none())
            })
            .collect();
        live.sort_unstable();
        live.dedup();
        if live.is_empty() {
            return 0;
        }
        if live.len() == 1 {
            return 1;
        }

        let mut hidden: Vec<(GridPos, u32)> = Vec::new();
        for &u in &live {
            let (cells, n) = self.held_cells(u, changes);
            for &c in &cells[..n] {
                let occ = self.grid.occupant(c.x, c.y, c.z);
                if occ == NO_AGENT || !self.holds_cell(occ, c, changes) {
                    hidden.push((c, u));
                }
            }
        }

        let mut parent: Vec<u32> = (0..self.agents.len() as u32).collect();
        fn root(parent: &mut [u32], mut x: u32) -> u32 {
            while parent[x as usize] != x {
                let up = parent[parent[x as usize] as usize];
                parent[x as usize] = up;
                x = up;
            }
            x
        }
        fn join(parent: &mut [u32], u: u32, v: u32) {
            let (a, b) = (root(parent, u), root(parent, v));
            if a != b {
                parent[a.max(b) as usize] = a.min(b);
            }
        }

        for &u in &live {
            let (cells, n) = self.held_cells(u, changes);
            for &c in &cells[..n] {
                let nbrs = hcp_neighbors(c);
                for q in core::iter::once(c).chain(nbrs) {
                    let occ = self.grid.occupant(q.x, q.y, q.z);
                    if occ != NO_AGENT && occ != u && self.holds_cell(occ, q, changes) {
                        join(&mut parent, u, occ);
                    }
                    for &(hc, h) in &hidden {
                        if hc == q && h != u {
                            join(&mut parent, u, h);
                        }
                    }
                }
            }
        }

        let mut seen = vec![false; self.agents.len()];
        let mut components = 0usize;
        for &u in &live {
            let r = root(&mut parent, u) as usize;
            if !seen[r] {
                seen[r] = true;
                components += 1;
            }
        }
        components
    }

    fn refresh_connectivity_telemetry(&mut self, record_event: bool) {
        let prev = self.component_count;
        let now = self.count_particle_components();
        self.component_count = now;
        if now > self.max_component_count {
            self.max_component_count = now;
        }
        if record_event && now > 1 && now > prev {
            self.disconnection_events += 1;
        }
    }

    // -------------------------------------------------------------------------
    // S#29: Communication rounds (Local & Circuits)
    // -------------------------------------------------------------------------

    /// Executes one explicit communication round (local 12-neighbour exchange and, under
    /// `CommunicationModel::Circuits`, union-find pin circuits & beep propagation) without
    /// overwriting manually staged `outbox`/`pending_beeps`.
    pub fn step_communication(&mut self) {
        match self.communication {
            CommunicationModel::Implicit => return,
            CommunicationModel::Local => {
                let delivered = exchange_local_messages(&mut self.agents, &self.active_ids);
                self.local_messages_delivered += delivered;
            }
            CommunicationModel::Circuits => {
                let delivered = exchange_local_messages(&mut self.agents, &self.active_ids);
                self.local_messages_delivered += delivered;
                let outcome = propagate_circuits(
                    &mut self.agents,
                    &self.active_ids,
                    self.circuit_pins_per_edge,
                    self.pin_policy,
                );
                self.last_circuits = outcome.circuits;
                self.circuit_beeps_sent += outcome.beeps_sent;
                self.circuit_beeps_received += outcome.beeps_received;
            }
        }
        self.drop_unbudgeted_comm_state();
    }

    /// Under a bounded memory model a staged message or beep is not state a particle may
    /// keep: `Oblivious` keeps nothing between activations and `ConstantBits(k)` keeps only
    /// its `k`-bit register (`mem_state`, masked), so the outgoing bytes and queued beeps
    /// last for the one communication round that carries them. `Standard` keeps them.
    fn drop_unbudgeted_comm_state(&mut self) {
        if matches!(self.memory, MemoryModel::Standard) {
            return;
        }
        for &id in &self.active_ids {
            let a = &mut self.agents[id as usize];
            a.outbox = [0; HCP_NEIGHBOR_COUNT];
            a.pending_beeps = 0;
        }
    }

    /// Populates default status flags / congestion beeps for autonomous runs, then exchanges
    /// messages and propagates circuits.
    fn run_auto_communication_round(&mut self) {
        if matches!(self.communication, CommunicationModel::Implicit) || self.active_ids.is_empty()
        {
            return;
        }

        for i in 0..self.active_ids.len() {
            let id = self.active_ids[i];
            let (blocked, on_hole_boundary, state_nibble) = {
                let a = &self.agents[id as usize];
                let blocked = !self.can_move_further_for_agent(a);
                let on_hole_boundary = self.grid.is_hole_boundary(a.x, a.y, a.z);
                let state_nibble = (a.mem_state as u8) & 0x0f;
                (blocked, on_hole_boundary, state_nibble)
            };
            let status_byte =
                0x01u8 | (if blocked { 0x02 } else { 0 }) | ((state_nibble & 0x0f) << 4);
            let a = &mut self.agents[id as usize];
            for slot in &mut a.outbox {
                if *slot == 0 {
                    *slot = status_byte;
                }
            }
            if matches!(self.communication, CommunicationModel::Circuits) && a.pending_beeps == 0 {
                if blocked {
                    a.pending_beeps |= 1u64 << 0; // Global congestion beep
                }
                if on_hole_boundary {
                    a.pending_beeps |= 1u64 << 1; // Planar hole-boundary beep
                }
            }
        }

        self.step_communication();

        // React to received global congestion beeps on circuit round (non-oblivious only).
        if matches!(self.communication, CommunicationModel::Circuits)
            && !matches!(self.memory, MemoryModel::Oblivious)
        {
            let mask = self.memory.state_mask();
            for &id in &self.active_ids {
                let a = &mut self.agents[id as usize];
                if (a.received_beeps & 1) != 0 {
                    match self.memory {
                        MemoryModel::Standard => {
                            a.pref_dir_x = -a.pref_dir_x;
                        }
                        MemoryModel::ConstantBits(bits) => {
                            let toggle_bit = if bits.clamp(1, 16) >= 5 {
                                1u16 << 4
                            } else {
                                1u16
                            };
                            a.mem_state = (a.mem_state ^ toggle_bit) & mask;
                        }
                        MemoryModel::Oblivious => {}
                    }
                }
            }
        }
    }

    // -------------------------------------------------------------------------
    // Core movement, memory, orientation, and push-chain helpers
    // -------------------------------------------------------------------------

    #[inline]
    fn is_node_blocked(
        &self,
        x: i32,
        y: i32,
        z: i32,
        moving_agent: u32,
        allow_vacating_target: bool,
    ) -> bool {
        if self.grid.is_wall(x, y, z) {
            return true;
        }
        let occupant = self.grid.occupant(x, y, z);
        if occupant == NO_AGENT || occupant == moving_agent {
            return false;
        }
        if allow_vacating_target {
            let occ = &self.agents[occupant as usize];
            if !occ.is_idle() && (occ.target_x != x || occ.target_y != y || occ.target_z != z) {
                return false;
            }
        }
        true
    }

    #[allow(clippy::cast_possible_truncation)]
    fn create_agent_at(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        if self.is_node_blocked(x, y, z, NO_AGENT, false) {
            return None;
        }
        // A spawn is an occupancy transition too: under `Connected` a new particle must touch
        // the configuration (nothing is drawn from the generator for a refused spawn).
        if matches!(self.connectivity, ConnectivityPolicy::Connected)
            && !self.spawn_preserves_connectivity(GridPos::new(x, y, z))
        {
            self.connectivity_rejections += 1;
            return None;
        }
        // Preserve exact RNG draw order from JS: color, prefDirZ, prefDirX.
        let color_idx = self.rng.next_index(CHANNEL_COLORS.len()) as u8;
        let raw_pref_dir_z = self.rng.next_sign();
        let raw_pref_dir_x = self.rng.next_sign();

        let (pref_dir_z, pref_dir_x, init_mem_state) = match self.memory {
            MemoryModel::Standard => (raw_pref_dir_z, raw_pref_dir_x, 0u16),
            MemoryModel::Oblivious => (1, 1, 0u16),
            MemoryModel::ConstantBits(bits) => {
                let b = bits.clamp(1, 16);
                let mask = self.memory.state_mask();
                let mut state = 0u16;
                if b >= 5 {
                    if raw_pref_dir_x < 0 {
                        state |= 1 << 4;
                    }
                    if b >= 6 && raw_pref_dir_z < 0 {
                        state |= 1 << 5;
                    }
                } else {
                    if raw_pref_dir_x < 0 {
                        state |= 1 << 0;
                    }
                    if b >= 2 && raw_pref_dir_z < 0 {
                        state |= 1 << 1;
                    }
                }
                (1, 1, state & mask)
            }
        };

        let frame = if matches!(self.orientation, OrientationModel::Full) {
            LocalFrame::identity()
        } else {
            LocalFrame::sample(self.orientation, &mut self.rng)
        };

        let id = self.agents.len() as u32;
        let mut agent = Agent::new(x, y, z, color_idx, pref_dir_z, pref_dir_x);
        agent.frame = frame;
        agent.mem_state = init_mem_state;
        self.agents.push(agent);
        self.fair_epoch_done.push(false);
        self.grid.set_occupant(x, y, z, id);
        self.active_ids.push(id);
        Some(id)
    }

    fn record_move_memory(
        &mut self,
        agent_id: u32,
        old_pos: GridPos,
        new_pos: GridPos,
        is_falling: bool,
    ) {
        let memory = self.memory;
        let agent = &mut self.agents[agent_id as usize];
        match memory {
            MemoryModel::Standard => {
                agent.last_pos = if is_falling { None } else { Some(old_pos) };
            }
            MemoryModel::Oblivious => {
                agent.last_pos = None;
                agent.mem_state = 0;
            }
            MemoryModel::ConstantBits(bits) => {
                agent.last_pos = None;
                let b = bits.clamp(1, 16);
                let mask = memory.state_mask();
                if b >= 4 {
                    let back_code = if is_falling {
                        0u16
                    } else if let Some(gp) = hcp_port_between(new_pos, old_pos) {
                        (agent.frame.global_to_local_port(gp) as u16) + 1
                    } else {
                        0u16
                    };
                    agent.mem_state = ((agent.mem_state & !0x000f) | (back_code & 0x000f)) & mask;
                } else {
                    agent.mem_state = agent.mem_state.wrapping_add(1) & mask;
                }
            }
        }
    }

    #[inline]
    fn is_forbidden_backtrack(&self, agent: &Agent, candidate: GridPos) -> bool {
        match self.memory {
            MemoryModel::Standard => agent.last_pos == Some(candidate),
            MemoryModel::Oblivious => false,
            MemoryModel::ConstantBits(bits) => {
                if bits.clamp(1, 16) < 4 {
                    return false;
                }
                let code = (agent.mem_state & 0x000f) as usize;
                if (1..=HCP_NEIGHBOR_COUNT).contains(&code) {
                    let local_port = code - 1;
                    let global_port = agent.frame.local_to_global_port(local_port);
                    hcp_neighbors(agent.pos())[global_port] == candidate
                } else {
                    false
                }
            }
        }
    }

    #[inline]
    fn effective_pref_dirs(&self, agent: &Agent) -> (i32, i32) {
        match self.memory {
            MemoryModel::Standard => (agent.pref_dir_x, agent.pref_dir_z),
            MemoryModel::Oblivious => (1, 1),
            MemoryModel::ConstantBits(bits) => {
                let b = bits.clamp(1, 16);
                if b >= 6 {
                    let px = if (agent.mem_state & (1 << 4)) != 0 {
                        -1
                    } else {
                        1
                    };
                    let pz = if (agent.mem_state & (1 << 5)) != 0 {
                        -1
                    } else {
                        1
                    };
                    (px, pz)
                } else if b == 5 {
                    let px = if (agent.mem_state & (1 << 4)) != 0 {
                        -1
                    } else {
                        1
                    };
                    (px, 1)
                } else if b >= 2 {
                    let px = if (agent.mem_state & 1) != 0 { -1 } else { 1 };
                    let pz = if (agent.mem_state & 2) != 0 { -1 } else { 1 };
                    (px, pz)
                } else {
                    let px = if (agent.mem_state & 1) != 0 { -1 } else { 1 };
                    (px, 1)
                }
            }
        }
    }

    fn begin_expansion(
        &mut self,
        agent_id: u32,
        target_x: i32,
        target_y: i32,
        target_z: i32,
        is_falling: bool,
        allow_vacating_target: bool,
    ) -> bool {
        if !self.agents[agent_id as usize].is_idle() {
            return false;
        }
        if self.is_node_blocked(
            target_x,
            target_y,
            target_z,
            agent_id,
            allow_vacating_target,
        ) {
            return false;
        }
        if matches!(self.connectivity, ConnectivityPolicy::Connected)
            && !self
                .move_preserves_connectivity(agent_id, GridPos::new(target_x, target_y, target_z))
        {
            self.connectivity_rejections += 1;
            return false;
        }
        self.start_expansion(
            agent_id,
            GridPos::new(target_x, target_y, target_z),
            is_falling,
            NO_AGENT,
        );
        true
    }

    /// The state change of an expansion, without the checks of `begin_expansion`.
    /// `waits_for` is the particle whose node `target` is (`PushOrder::Outward`).
    fn start_expansion(
        &mut self,
        agent_id: u32,
        target: GridPos,
        is_falling: bool,
        waits_for: u32,
    ) {
        let (target_x, target_y, target_z) = (target.x, target.y, target.z);
        let old_pos = self.agents[agent_id as usize].pos();
        let new_pos = target;
        self.record_move_memory(agent_id, old_pos, new_pos, is_falling);
        self.round_expanded += 1;

        let agent = &mut self.agents[agent_id as usize];
        agent.planned = None;
        agent.waits_for = waits_for;
        agent.state = AgentState::Expanding;
        agent.prev_x = agent.x;
        agent.prev_y = agent.y;
        agent.prev_z = agent.z;
        agent.target_x = target_x;
        agent.target_y = target_y;
        agent.target_z = target_z;
        agent.progress = 0.0;
        agent.speed_multiplier = if is_falling {
            self.fall_multiplier
        } else {
            self.move_multiplier
        };
        self.grid
            .set_occupant(target_x, target_y, target_z, agent_id);
    }

    /// Injects one particle at `funnel_node`, triggering a recursive push chain if occupied
    /// in `Continuous` mode, or spawning at the funnel mouth in discrete scheduler modes.
    pub fn inject_particle(&mut self, funnel_node: GridPos) {
        let spawn_y = funnel_node.y + 1;
        if self.grid.is_wall(funnel_node.x, spawn_y, funnel_node.z) {
            return;
        }

        let blocking = self.grid.occupant(funnel_node.x, spawn_y, funnel_node.z);
        if blocking == NO_AGENT {
            let _ = self.create_agent_at(funnel_node.x, spawn_y, funnel_node.z);
            return;
        }

        if !matches!(self.scheduler, SchedulerMode::Continuous) {
            // In discrete scheduler modes, wait for the mouth particle to step away
            // instead of starting a continuous animation push-chain.
            return;
        }

        let feed_y = spawn_y + 1;
        if self.is_node_blocked(funnel_node.x, feed_y, funnel_node.z, NO_AGENT, false) {
            return;
        }
        if !self.trigger_push(blocking) {
            return;
        }

        if let Some(agent_id) = self.create_agent_at(funnel_node.x, feed_y, funnel_node.z) {
            let started =
                self.begin_expansion(agent_id, funnel_node.x, spawn_y, funnel_node.z, false, true);
            if started && matches!(self.push_order, PushOrder::Outward) {
                // The new particle is expanded toward the mouth: it holds there until
                // the pushed particle has left the mouth.
                self.agents[agent_id as usize].waits_for = blocking;
            }
        }
    }

    fn trigger_push(&mut self, agent_id: u32) -> bool {
        self.grid.begin_visit();
        if matches!(self.push_order, PushOrder::Outward) {
            return self.trigger_push_outward(agent_id);
        }
        self.trigger_push_inner(agent_id)
    }

    /// `PushOrder::Outward`: find the whole chain first, then start it from the pushed
    /// end only. Every other particle on the chain remembers its move (`planned`) and
    /// expands when the particle behind it is fully expanded toward it
    /// (`start_pointed_expansions`), so the expansion wave travels outward from the
    /// funnel; contractions then run back from the free end, because an expanded
    /// particle holds until its target node is vacated.
    fn trigger_push_outward(&mut self, agent_id: u32) -> bool {
        let mut chain: Vec<(u32, MoveTarget)> = Vec::new();
        if !self.plan_push_chain(agent_id, &mut chain) {
            return false;
        }
        // chain[0] moves into the free cell; chain[n - 1] is `agent_id`.
        let n = chain.len();
        if n == 1 {
            let (id, t) = chain[0];
            return self.begin_expansion(id, t.x, t.y, t.z, t.is_falling, false);
        }
        for (i, &(id, t)) in chain.iter().enumerate().take(n - 1) {
            let agent = &mut self.agents[id as usize];
            agent.planned = Some(t.pos());
            agent.planned_falling = t.is_falling;
            agent.waits_for = if i == 0 { NO_AGENT } else { chain[i - 1].0 };
        }
        // Keep the free cell at the end of the chain reserved.
        let (end_id, end) = chain[0];
        self.grid.set_occupant(end.x, end.y, end.z, end_id);
        let (id, t) = chain[n - 1];
        self.start_expansion(id, t.pos(), t.is_falling, chain[n - 2].0);
        true
    }

    /// Depth-first search along each particle's chosen move for a route through idle
    /// particles to a free cell, without starting any move. On success `chain` holds
    /// (particle, move) from the free end back to `agent_id`. A particle with no move
    /// that cannot move further is solidified, as in `trigger_push_inner`.
    fn plan_push_chain(&mut self, agent_id: u32, chain: &mut Vec<(u32, MoveTarget)>) -> bool {
        let agent = self.agents[agent_id as usize];
        if !agent.is_idle() || agent.planned.is_some() {
            return false;
        }
        if !self.grid.mark_visited(agent.x, agent.y, agent.z) {
            return false;
        }
        let target = if self.uses_legacy_move_rules() {
            self.find_move_target(&agent)
        } else {
            self.select_move_target(agent_id, false)
        };
        let Some(target) = target else {
            if !self.can_move_further_for_agent(&agent) {
                let _ = self.solidify(agent_id, true);
            }
            return false;
        };
        if self.grid.is_wall(target.x, target.y, target.z) {
            return false;
        }
        let blocking = self.grid.occupant(target.x, target.y, target.z);
        if blocking != NO_AGENT && blocking != agent_id && !self.plan_push_chain(blocking, chain) {
            return false;
        }
        chain.push((agent_id, target));
        true
    }

    /// `PushOrder::Outward`: a planned particle starts expanding once the particle
    /// behind it is fully expanded toward its node.
    fn start_pointed_expansions(&mut self) {
        for idx in 0..self.active_ids.len() {
            let behind = self.agents[self.active_ids[idx] as usize];
            if !behind.is_fully_expanded() || behind.waits_for == NO_AGENT {
                continue;
            }
            let ahead_id = behind.waits_for;
            let ahead = self.agents[ahead_id as usize];
            let Some(target) = ahead.planned else {
                continue;
            };
            if ahead.is_idle() && ahead.pos() == behind.target_pos() {
                // The link was checked when the chain was planned; under the connected
                // policy it is checked again against the configuration of now.
                if matches!(self.connectivity, ConnectivityPolicy::Connected)
                    && !self.move_preserves_connectivity(ahead_id, target)
                {
                    self.connectivity_rejections += 1;
                    self.break_chain(ahead_id);
                    continue;
                }
                self.start_expansion(ahead_id, target, ahead.planned_falling, ahead.waits_for);
            }
        }
    }

    /// `PushOrder::Outward`: an expanding particle holds at full expansion while the
    /// particle it expands into has not left its target node yet.
    fn must_hold(&self, agent: &Agent) -> bool {
        if agent.state != AgentState::Expanding || agent.waits_for == NO_AGENT {
            return false;
        }
        let ahead = &self.agents[agent.waits_for as usize];
        ahead.state != AgentState::Solidified && ahead.pos() == agent.target_pos()
    }

    /// `PushOrder::Outward`: particle `x` leaves its push chain (it solidifies, or its
    /// planned move is refused). Planned particles ahead of it, which only it would have
    /// pushed, drop their plans and release the reserved free cell; its own plan is
    /// dropped; and every particle behind it, which can no longer move into its node,
    /// is retracted to its own node (`release_followers`).
    fn break_chain(&mut self, x: u32) {
        let xa = self.agents[x as usize];
        if xa.state == AgentState::Expanding && xa.waits_for != NO_AGENT {
            // `x` will not enter the node of the particle it pushes: that node is the
            // pushed particle's alone again.
            let a = self.agents[xa.waits_for as usize];
            if a.state != AgentState::Solidified && a.pos() == xa.target_pos() {
                self.grid.set_occupant(a.x, a.y, a.z, xa.waits_for);
            }
        }
        let mut ahead = xa.waits_for;
        while ahead != NO_AGENT {
            let a = self.agents[ahead as usize];
            if !a.is_idle() || a.planned.is_none() || a.state == AgentState::Solidified {
                break; // already moving on its own: it finishes its move
            }
            self.cancel_plan(ahead);
            ahead = a.waits_for;
        }
        self.cancel_plan(x);
        self.release_followers(x);
    }

    /// Drops `id`'s planned move and reservation; `id` holds its own node again.
    fn cancel_plan(&mut self, id: u32) {
        let a = self.agents[id as usize];
        if let Some(p) = a.planned {
            self.grid.clear_occupant_if(p.x, p.y, p.z, id);
        }
        let agent = &mut self.agents[id as usize];
        agent.planned = None;
        agent.waits_for = NO_AGENT;
        if agent.is_idle() {
            self.grid.set_occupant(a.x, a.y, a.z, id);
        }
    }

    /// `PushOrder::Outward`: every particle waiting for `x` (directly or through
    /// others) gives up: a planned one drops its plan, and one expanding into the node
    /// of the particle it waits for is retracted to its own node.
    fn release_followers(&mut self, x: u32) {
        let mut stack = vec![x];
        while let Some(ahead_id) = stack.pop() {
            let ahead = self.agents[ahead_id as usize];
            for idx in 0..self.active_ids.len() {
                let id = self.active_ids[idx];
                let b = self.agents[id as usize];
                if id == ahead_id || b.waits_for != ahead_id {
                    continue;
                }
                if b.state == AgentState::Expanding && b.target_pos() == ahead.pos() {
                    self.retract_expansion(id, ahead_id);
                } else {
                    self.cancel_plan(id);
                }
                stack.push(id);
            }
        }
    }

    /// Undoes an expansion that has not handed off: the particle is contracted on its
    /// own node again. If `ahead` (the particle whose node it was expanding into) is
    /// still live on that node, the node is its again; otherwise it is left free.
    fn retract_expansion(&mut self, id: u32, ahead: u32) {
        let b = self.agents[id as usize];
        let t = b.target_pos();
        self.grid.clear_occupant_if(t.x, t.y, t.z, id);
        if ahead != NO_AGENT {
            let a = self.agents[ahead as usize];
            if a.state != AgentState::Solidified && a.pos() == t {
                self.grid.set_occupant(t.x, t.y, t.z, ahead);
            }
        }
        let agent = &mut self.agents[id as usize];
        agent.state = AgentState::Contracted;
        agent.progress = 0.0;
        agent.target_x = agent.x;
        agent.target_y = agent.y;
        agent.target_z = agent.z;
        agent.prev_x = agent.x;
        agent.prev_y = agent.y;
        agent.prev_z = agent.z;
        agent.planned = None;
        agent.waits_for = NO_AGENT;
        self.grid.set_occupant(b.x, b.y, b.z, id);
    }

    /// Advances the round clock by `dt` and closes every round the frame covers, in
    /// O(1) whatever the round length. Reporting only: it never changes the run. A
    /// non-finite or non-positive round length, or a non-finite frame time, closes no
    /// round (and resets the clock), so a degenerate speed cannot stall `update`.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    fn advance_round_clock(&mut self, dt: f64) {
        let duration = self.round_duration();
        if !(duration.is_finite() && duration > 0.0) || !dt.is_finite() {
            self.round_timer = 0.0;
            return;
        }
        self.round_timer += dt.max(0.0);
        if !self.round_timer.is_finite() {
            self.round_timer = 0.0;
            return;
        }
        // Small tolerance so a frame of exactly one round closes it (1e-9 s, or less
        // for rounds shorter than that).
        let tolerance = 1e-9_f64.min(duration * 1e-6);
        let closed = ((self.round_timer + tolerance) / duration).floor();
        if closed < 1.0 {
            return;
        }
        self.round_timer = (self.round_timer - closed * duration).max(0.0);
        if self.round_timer >= duration {
            self.round_timer = 0.0;
        }
        let closed = if closed >= u64::MAX as f64 {
            u64::MAX
        } else {
            closed as u64
        };
        // The first round gets this frame's moves; any further round the frame covers
        // is empty, and the last one is the one reported.
        if closed > 1 {
            self.round_number = self.round_number.saturating_add(closed - 1);
            self.round_expanded = 0;
            self.round_contracted = 0;
        }
        self.finish_round();
    }

    /// Closes the current round (see [`RoundStats`]).
    fn finish_round(&mut self) {
        self.round_number = self.round_number.saturating_add(1);
        let mut stats = RoundStats {
            number: self.round_number,
            expanded: self.round_expanded,
            contracted: self.round_contracted,
            ..RoundStats::default()
        };
        for &id in &self.active_ids {
            if self.agents[id as usize].is_idle() {
                stats.contracted_now += 1;
            } else {
                stats.expanded_now += 1;
            }
        }
        self.last_round = stats;
        self.round_expanded = 0;
        self.round_contracted = 0;
    }

    fn trigger_push_inner(&mut self, agent_id: u32) -> bool {
        let agent = self.agents[agent_id as usize];
        if !agent.is_idle() {
            return false;
        }
        if !self.grid.mark_visited(agent.x, agent.y, agent.z) {
            return false;
        }

        let target = if self.uses_legacy_move_rules() {
            self.find_move_target(&agent)
        } else {
            self.select_move_target(agent_id, false)
        };
        let Some(target) = target else {
            if !self.can_move_further_for_agent(&agent) {
                let _ = self.solidify(agent_id, true);
            }
            return false;
        };

        if self.grid.is_wall(target.x, target.y, target.z) {
            return false;
        }

        let blocking = self.grid.occupant(target.x, target.y, target.z);
        if blocking != NO_AGENT && blocking != agent_id {
            let _ = self.trigger_push_inner(blocking);
            if self.grid.occupant(target.x, target.y, target.z) != NO_AGENT {
                return false;
            }
        }

        self.begin_expansion(
            agent_id,
            target.x,
            target.y,
            target.z,
            target.is_falling,
            false,
        )
    }

    /// Exact legacy move target selection (100% parity for default `SimConfig`).
    #[inline]
    fn find_move_target(&self, agent: &Agent) -> Option<MoveTarget> {
        if self.grid.is_cavity(agent.x, agent.y - 1, agent.z) {
            return Some(MoveTarget {
                x: agent.x,
                y: agent.y - 1,
                z: agent.z,
                is_falling: true,
            });
        }

        for (dx, dy, dz) in DIAG_FALLS {
            let nx = agent.x + dx;
            let ny = agent.y + dy;
            let nz = agent.z + dz;
            if self.grid.is_cavity(nx, ny, nz) {
                return Some(MoveTarget {
                    x: nx,
                    y: ny,
                    z: nz,
                    is_falling: true,
                });
            }
        }

        if agent.y >= self.block.height - 2 {
            let trench_x = self.block.width / 2;
            if (agent.x - trench_x).abs() > 0 {
                let dir_x = (trench_x - agent.x).signum();
                let nx = agent.x + dir_x;
                if !self.grid.is_wall(nx, agent.y, agent.z) {
                    return Some(MoveTarget {
                        x: nx,
                        y: agent.y,
                        z: agent.z,
                        is_falling: false,
                    });
                }
            } else if agent.z + 1 < self.block.depth
                && !self.grid.is_wall(agent.x, agent.y, agent.z + 1)
            {
                return Some(MoveTarget {
                    x: agent.x,
                    y: agent.y,
                    z: agent.z + 1,
                    is_falling: false,
                });
            }
            return None;
        }

        let horiz_moves = [
            (0, 0, agent.pref_dir_z),
            (0, 0, -agent.pref_dir_z),
            (agent.pref_dir_x, 0, 0),
            (-agent.pref_dir_x, 0, 0),
        ];
        for (dx, dy, dz) in horiz_moves {
            let nx = agent.x + dx;
            let ny = agent.y + dy;
            let nz = agent.z + dz;
            if agent.last_pos != Some(GridPos::new(nx, ny, nz)) && self.grid.is_cavity(nx, ny, nz) {
                return Some(MoveTarget {
                    x: nx,
                    y: ny,
                    z: nz,
                    is_falling: false,
                });
            }
        }

        None
    }

    /// General move selection honoring `OrientationModel`, `MemoryModel`, `AlgorithmMode`,
    /// `CommunicationModel`, and `ConnectivityPolicy`.
    fn select_move_target(
        &mut self,
        agent_id: u32,
        require_unoccupied: bool,
    ) -> Option<MoveTarget> {
        let agent = self.agents[agent_id as usize];
        let in_cavity = self.grid.is_cavity(agent.x, agent.y, agent.z);

        // Funnel mouth gravity drop when particle is spawned above the cavity.
        if !in_cavity {
            let down = GridPos::new(agent.x, agent.y - 1, agent.z);
            if self.grid.is_cavity(down.x, down.y, down.z)
                && self.target_allowed(agent_id, down, require_unoccupied)
            {
                return Some(MoveTarget {
                    x: down.x,
                    y: down.y,
                    z: down.z,
                    is_falling: true,
                });
            }
            let mut diag_tier = Vec::with_capacity(4);
            for (dx, dy, dz) in DIAG_FALLS {
                let p = GridPos::new(agent.x + dx, agent.y + dy, agent.z + dz);
                if self.grid.is_cavity(p.x, p.y, p.z)
                    && self.target_allowed(agent_id, p, require_unoccupied)
                {
                    diag_tier.push(MoveTarget {
                        x: p.x,
                        y: p.y,
                        z: p.z,
                        is_falling: true,
                    });
                }
            }
            if let Some(m) = self.pick_from_tier(&agent, &diag_tier) {
                return Some(m);
            }

            // Top-layer trench guiding toward cavity.
            if agent.y >= self.block.height - 2 {
                let trench_x = self.block.width / 2;
                if (agent.x - trench_x).abs() > 0 {
                    let dir_x = (trench_x - agent.x).signum();
                    let p = GridPos::new(agent.x + dir_x, agent.y, agent.z);
                    if !self.grid.is_wall(p.x, p.y, p.z)
                        && self.target_allowed(agent_id, p, require_unoccupied)
                    {
                        return Some(MoveTarget {
                            x: p.x,
                            y: p.y,
                            z: p.z,
                            is_falling: false,
                        });
                    }
                } else if agent.z + 1 < self.block.depth {
                    let p = GridPos::new(agent.x, agent.y, agent.z + 1);
                    if !self.grid.is_wall(p.x, p.y, p.z)
                        && self.target_allowed(agent_id, p, require_unoccupied)
                    {
                        return Some(MoveTarget {
                            x: p.x,
                            y: p.y,
                            z: p.z,
                            is_falling: false,
                        });
                    }
                }
                return None;
            }
        }

        // Full orientation: standard vertical + horizontal tiers, honoring memory/RNG/connectivity/comm.
        if matches!(self.orientation, OrientationModel::Full) {
            let down = GridPos::new(agent.x, agent.y - 1, agent.z);
            if self.grid.is_cavity(down.x, down.y, down.z)
                && self.target_allowed(agent_id, down, require_unoccupied)
            {
                return Some(MoveTarget {
                    x: down.x,
                    y: down.y,
                    z: down.z,
                    is_falling: true,
                });
            }

            let mut diag_tier = Vec::with_capacity(4);
            for (dx, dy, dz) in DIAG_FALLS {
                let p = GridPos::new(agent.x + dx, agent.y + dy, agent.z + dz);
                if self.grid.is_cavity(p.x, p.y, p.z)
                    && self.target_allowed(agent_id, p, require_unoccupied)
                {
                    diag_tier.push(MoveTarget {
                        x: p.x,
                        y: p.y,
                        z: p.z,
                        is_falling: true,
                    });
                }
            }
            if let Some(m) = self.pick_from_tier(&agent, &diag_tier) {
                return Some(m);
            }

            if agent.y >= self.block.height - 2 {
                let trench_x = self.block.width / 2;
                if (agent.x - trench_x).abs() > 0 {
                    let dir_x = (trench_x - agent.x).signum();
                    let p = GridPos::new(agent.x + dir_x, agent.y, agent.z);
                    if !self.grid.is_wall(p.x, p.y, p.z)
                        && self.target_allowed(agent_id, p, require_unoccupied)
                    {
                        return Some(MoveTarget {
                            x: p.x,
                            y: p.y,
                            z: p.z,
                            is_falling: false,
                        });
                    }
                } else if agent.z + 1 < self.block.depth {
                    let p = GridPos::new(agent.x, agent.y, agent.z + 1);
                    if !self.grid.is_wall(p.x, p.y, p.z)
                        && self.target_allowed(agent_id, p, require_unoccupied)
                    {
                        return Some(MoveTarget {
                            x: p.x,
                            y: p.y,
                            z: p.z,
                            is_falling: false,
                        });
                    }
                }
                return None;
            }

            let (px, pz) = self.effective_pref_dirs(&agent);
            let horiz_moves = [(0, 0, pz), (0, 0, -pz), (px, 0, 0), (-px, 0, 0)];
            let mut horiz_tier = Vec::with_capacity(4);
            for (dx, dy, dz) in horiz_moves {
                let p = GridPos::new(agent.x + dx, agent.y + dy, agent.z + dz);
                if !self.is_forbidden_backtrack(&agent, p)
                    && self.grid.is_cavity(p.x, p.y, p.z)
                    && self.target_allowed(agent_id, p, require_unoccupied)
                {
                    horiz_tier.push(MoveTarget {
                        x: p.x,
                        y: p.y,
                        z: p.z,
                        is_falling: false,
                    });
                }
            }
            return self.pick_from_tier(&agent, &horiz_tier);
        }

        // Non-Full orientation (S#27): navigate purely via this particle's local HCP frame.
        let local_nbrs = agent.frame.local_neighbors(agent.pos());
        let (px, pz) = self.effective_pref_dirs(&agent);

        let local_down = if px >= 0 { [4usize, 5] } else { [5usize, 4] };
        let local_z_pref = if pz >= 0 {
            [6usize, 7, 8]
        } else {
            [9usize, 10, 11]
        };
        let local_z_alt = if pz >= 0 {
            [9usize, 10, 11]
        } else {
            [6usize, 7, 8]
        };
        let local_lat = if px >= 0 { [0usize, 3] } else { [3usize, 0] };

        // Tier 1: local downward ports [4, 5].
        let mut tier = Vec::with_capacity(10);
        for lp in local_down {
            let p = local_nbrs[lp];
            if !self.is_forbidden_backtrack(&agent, p)
                && self.grid.is_cavity(p.x, p.y, p.z)
                && self.target_allowed(agent_id, p, require_unoccupied)
            {
                tier.push(MoveTarget {
                    x: p.x,
                    y: p.y,
                    z: p.z,
                    is_falling: p.y < agent.y,
                });
            }
        }
        if let Some(m) = self.pick_from_tier(&agent, &tier) {
            return Some(m);
        }

        // Tiers 2–4: local Z-triads and local lateral ports (combined under Randomized).
        if matches!(self.algorithm, AlgorithmMode::Randomized) {
            tier.clear();
            for &lp in local_z_pref
                .iter()
                .chain(local_z_alt.iter())
                .chain(local_lat.iter())
            {
                let p = local_nbrs[lp];
                if !self.is_forbidden_backtrack(&agent, p)
                    && self.grid.is_cavity(p.x, p.y, p.z)
                    && self.target_allowed(agent_id, p, require_unoccupied)
                {
                    tier.push(MoveTarget {
                        x: p.x,
                        y: p.y,
                        z: p.z,
                        is_falling: p.y < agent.y,
                    });
                }
            }
            return self.pick_from_tier(&agent, &tier);
        }

        for group in [&local_z_pref[..], &local_z_alt[..], &local_lat[..]] {
            tier.clear();
            for &lp in group {
                let p = local_nbrs[lp];
                if !self.is_forbidden_backtrack(&agent, p)
                    && self.grid.is_cavity(p.x, p.y, p.z)
                    && self.target_allowed(agent_id, p, require_unoccupied)
                {
                    tier.push(MoveTarget {
                        x: p.x,
                        y: p.y,
                        z: p.z,
                        is_falling: p.y < agent.y,
                    });
                }
            }
            if let Some(m) = self.pick_from_tier(&agent, &tier) {
                return Some(m);
            }
        }

        None
    }

    /// A step the lattice allows in the current scheduler: in the discrete model modes a
    /// particle moves to one of its 12 HCP neighbours only. `Continuous` keeps the legacy
    /// funnel and trench demo moves (parity fixtures), which are not all neighbours.
    #[inline]
    fn lattice_step_ok(&self, from: GridPos, to: GridPos) -> bool {
        matches!(self.scheduler, SchedulerMode::Continuous) || hcp_port_between(from, to).is_some()
    }

    fn target_allowed(&mut self, agent_id: u32, pos: GridPos, require_unoccupied: bool) -> bool {
        if !self.lattice_step_ok(self.agents[agent_id as usize].pos(), pos) {
            return false;
        }
        if self.grid.is_wall(pos.x, pos.y, pos.z) {
            return false;
        }
        if require_unoccupied {
            let occ = self.grid.occupant(pos.x, pos.y, pos.z);
            if occ != NO_AGENT && occ != agent_id {
                return false;
            }
        }
        if matches!(self.connectivity, ConnectivityPolicy::Connected)
            && !self.move_preserves_connectivity(agent_id, pos)
        {
            self.connectivity_rejections += 1;
            return false;
        }
        true
    }

    fn pick_from_tier(&mut self, agent: &Agent, candidates: &[MoveTarget]) -> Option<MoveTarget> {
        if candidates.is_empty() {
            return None;
        }
        if candidates.len() == 1 {
            return Some(candidates[0]);
        }
        if matches!(self.algorithm, AlgorithmMode::Randomized) {
            self.random_decisions += 1;
            let idx = self.rng.next_index(candidates.len());
            return Some(candidates[idx]);
        }
        // Under Local / Circuits, prefer a candidate whose local port did not signal congestion.
        if !matches!(self.communication, CommunicationModel::Implicit) {
            for &cand in candidates {
                if let Some(gp) = hcp_port_between(agent.pos(), cand.pos()) {
                    let lp = agent.frame.global_to_local_port(gp);
                    if (agent.inbox[lp] & 0x02) == 0 {
                        return Some(cand);
                    }
                }
            }
        }
        Some(candidates[0])
    }

    /// The cells an idle particle could enter by its own movement rule, ignoring who stands
    /// on them: the exits `check_trapped` follows. It mirrors `find_move_target` and
    /// `select_move_target` for the particle's layer and orientation, so a particle is
    /// trapped exactly when the rule it moves by has no free exit:
    /// - on the top layers (`y >= height - 2`) the rule is the falls plus the one trench
    ///   (or `+z`) step, for a particle outside the cavity of any orientation and for a
    ///   `Full` one inside it, and nothing else: a free neighbour beside it is no exit;
    /// - below them, `Full` falls and walks the four horizontal neighbours, any other
    ///   orientation uses its local ports;
    /// - in the discrete modes only the 12 HCP neighbours count (`lattice_step_ok`).
    fn candidate_positions_for_trapped(&self, agent: &Agent) -> Vec<GridPos> {
        let mut out = Vec::with_capacity(12);
        let pos = agent.pos();
        let in_cavity = self.grid.is_cavity(agent.x, agent.y, agent.z);
        let full = matches!(self.orientation, OrientationModel::Full);
        let push_if = |out: &mut Vec<GridPos>, p: GridPos, want_cavity: bool| {
            if self.lattice_step_ok(pos, p)
                && if want_cavity {
                    self.grid.is_cavity(p.x, p.y, p.z)
                } else {
                    !self.grid.is_wall(p.x, p.y, p.z)
                }
            {
                out.push(p);
            }
        };

        if agent.y >= self.block.height - 2 && (full || !in_cavity) {
            for (dx, dy, dz) in DOWN_MOVES {
                push_if(
                    &mut out,
                    GridPos::new(agent.x + dx, agent.y + dy, agent.z + dz),
                    true,
                );
            }
            let trench_x = self.block.width / 2;
            if (agent.x - trench_x).abs() > 0 {
                let dir_x = (trench_x - agent.x).signum();
                push_if(
                    &mut out,
                    GridPos::new(agent.x + dir_x, agent.y, agent.z),
                    false,
                );
            } else if agent.z + 1 < self.block.depth {
                push_if(&mut out, GridPos::new(agent.x, agent.y, agent.z + 1), false);
            }
            return out;
        }

        if full {
            for (dx, dy, dz) in DOWN_MOVES {
                push_if(
                    &mut out,
                    GridPos::new(agent.x + dx, agent.y + dy, agent.z + dz),
                    true,
                );
            }
            for (dx, dy, dz) in ALL_HORIZ_MOVES {
                let p = GridPos::new(agent.x + dx, agent.y + dy, agent.z + dz);
                if !self.is_forbidden_backtrack(agent, p) {
                    push_if(&mut out, p, true);
                }
            }
        } else {
            let local_nbrs = agent.frame.local_neighbors(pos);
            for lp in [4usize, 5, 6, 7, 8, 9, 10, 11, 0, 3] {
                let p = local_nbrs[lp];
                if !self.is_forbidden_backtrack(agent, p) {
                    push_if(&mut out, p, true);
                }
            }
        }
        out
    }

    #[inline]
    fn can_move_further(&self, agent: &Agent) -> bool {
        if agent.y >= self.block.height - 2 {
            return true;
        }

        for (dx, dy, dz) in DOWN_MOVES {
            if self
                .grid
                .is_cavity(agent.x + dx, agent.y + dy, agent.z + dz)
            {
                return true;
            }
        }

        for (dx, dy, dz) in ALL_HORIZ_MOVES {
            let nx = agent.x + dx;
            let ny = agent.y + dy;
            let nz = agent.z + dz;
            if agent.last_pos != Some(GridPos::new(nx, ny, nz)) && self.grid.is_cavity(nx, ny, nz) {
                return true;
            }
        }
        false
    }

    #[inline]
    fn can_move_further_for_agent(&self, agent: &Agent) -> bool {
        if self.uses_legacy_move_rules() {
            return self.can_move_further(agent);
        }
        if !self.grid.is_cavity(agent.x, agent.y, agent.z) && agent.y >= self.block.height - 2 {
            return true;
        }
        let pos = agent.pos();
        if matches!(self.orientation, OrientationModel::Full) {
            if agent.y >= self.block.height - 2 {
                return true;
            }
            for (dx, dy, dz) in DOWN_MOVES {
                let p = GridPos::new(agent.x + dx, agent.y + dy, agent.z + dz);
                if self.lattice_step_ok(pos, p) && self.grid.is_cavity(p.x, p.y, p.z) {
                    return true;
                }
            }
            for (dx, dy, dz) in ALL_HORIZ_MOVES {
                let p = GridPos::new(agent.x + dx, agent.y + dy, agent.z + dz);
                if self.lattice_step_ok(pos, p)
                    && !self.is_forbidden_backtrack(agent, p)
                    && self.grid.is_cavity(p.x, p.y, p.z)
                {
                    return true;
                }
            }
            false
        } else {
            let local_nbrs = agent.frame.local_neighbors(pos);
            for lp in [4usize, 5, 6, 7, 8, 9, 10, 11, 0, 3] {
                let p = local_nbrs[lp];
                if !self.is_forbidden_backtrack(agent, p) && self.grid.is_cavity(p.x, p.y, p.z) {
                    return true;
                }
            }
            false
        }
    }

    /// A solidification as one validated occupancy transition. Returns `true` when the
    /// particle was solidified. Refused when it already is, and, under
    /// `ConnectivityPolicy::Connected`, when taking it out of the contact graph would split
    /// the configuration (counted in `connectivity_rejections`; the particle stays active
    /// and is tried again later). Every solidification of the simulator goes through here.
    fn solidify(&mut self, agent_id: u32, remove_from_active: bool) -> bool {
        if self.agents[agent_id as usize].state == AgentState::Solidified {
            return false;
        }
        if matches!(self.connectivity, ConnectivityPolicy::Connected)
            && !self.solidify_preserves_connectivity(agent_id)
        {
            self.connectivity_rejections += 1;
            return false;
        }
        self.make_solid(agent_id, remove_from_active);
        true
    }

    /// The state change of a solidification, without the connectivity check of `solidify`.
    /// A coordinate solidifies once: a particle that sits on a cell which already is solid
    /// (two particles held it for a moment, as at a funnel mouth during a push) is absorbed
    /// into that solid node and adds neither a solid node nor a count.
    fn make_solid(&mut self, agent_id: u32, remove_from_active: bool) {
        if self.agents[agent_id as usize].state == AgentState::Solidified {
            return;
        }
        if matches!(self.push_order, PushOrder::Outward) {
            // A solidified particle leaves its push chain: nobody may move into its
            // cell, and nothing ahead of it will be pushed any more.
            self.break_chain(agent_id);
        }
        let (x, y, z, tx, ty, tz) = {
            let agent = &mut self.agents[agent_id as usize];
            if agent.state == AgentState::Solidified {
                return;
            }
            agent.state = AgentState::Solidified;
            (
                agent.x,
                agent.y,
                agent.z,
                agent.target_x,
                agent.target_y,
                agent.target_z,
            )
        };
        let already_solid = self.grid.is_wall(x, y, z);
        self.grid.remove_cavity(x, y, z);
        self.grid.set_wall(x, y, z);
        self.grid.clear_occupant_if(x, y, z, agent_id);
        if tx != x || ty != y || tz != z {
            self.grid.clear_occupant_if(tx, ty, tz, agent_id);
        }
        self.weak_pending.remove(&agent_id);

        if remove_from_active {
            if let Some(pos) = self.active_ids.iter().position(|&id| id == agent_id) {
                self.active_ids.remove(pos);
            }
        }

        if already_solid {
            return;
        }
        self.solidified_world.push(grid_to_world(x, y, z).to_f32());
        self.solidified_count += 1;

        if self.solidified_count.is_multiple_of(10) {
            self.logs.push(format!(
                "Milestone: {} particles solidified.",
                self.solidified_count
            ));
        }
    }

    // -------------------------------------------------------------------------
    // S#28: Discrete activation schedulers
    // -------------------------------------------------------------------------

    /// Moves a particle to `target`. With `defer_solidify` the solidification the move may
    /// call for is left to the caller (a batch of moves is finished before anyone solidifies).
    fn commit_discrete_move(&mut self, agent_id: u32, target: MoveTarget, defer_solidify: bool) {
        let old_pos = self.agents[agent_id as usize].pos();
        let new_pos = target.pos();
        self.grid
            .clear_occupant_if(old_pos.x, old_pos.y, old_pos.z, agent_id);
        self.record_move_memory(agent_id, old_pos, new_pos, target.is_falling);
        {
            let a = &mut self.agents[agent_id as usize];
            a.prev_x = old_pos.x;
            a.prev_y = old_pos.y;
            a.prev_z = old_pos.z;
            a.x = new_pos.x;
            a.y = new_pos.y;
            a.z = new_pos.z;
            a.target_x = new_pos.x;
            a.target_y = new_pos.y;
            a.target_z = new_pos.z;
            a.state = AgentState::Contracted;
            a.progress = 0.0;
        }
        self.grid
            .set_occupant(new_pos.x, new_pos.y, new_pos.z, agent_id);

        if !defer_solidify && self.should_solidify_discrete(agent_id) {
            let _ = self.solidify(agent_id, true);
        }
    }

    #[inline]
    fn should_solidify_discrete(&self, agent_id: u32) -> bool {
        let a = &self.agents[agent_id as usize];
        a.state != AgentState::Solidified
            && self.grid.is_cavity(a.x, a.y, a.z)
            && !self.can_move_further_for_agent(a)
    }

    fn shuffle_ids(&mut self, slice: &mut [u32]) {
        let len = slice.len();
        for i in (1..len).rev() {
            let j = self.rng.next_index(i + 1);
            slice.swap(i, j);
        }
    }

    /// Records that `id` was activated in the current epoch.
    fn mark_activated(&mut self, id: u32) {
        if self.fair_epoch_done.len() < self.agents.len() {
            self.fair_epoch_done.resize(self.agents.len(), false);
        }
        self.fair_epoch_done[id as usize] = true;
    }

    /// Ends the epoch when every particle active now has been activated at least once since
    /// the last epoch ended, and starts the next one. An epoch is full coverage, not a tick:
    /// `scheduler_rounds` counts ticks, `scheduler_epochs` counts these.
    fn close_epoch_if_covered(&mut self) {
        if self.active_ids.is_empty() {
            return;
        }
        if self.fair_epoch_done.len() < self.agents.len() {
            self.fair_epoch_done.resize(self.agents.len(), false);
        }
        if self
            .active_ids
            .iter()
            .all(|&id| self.fair_epoch_done[id as usize])
        {
            self.scheduler_epochs += 1;
            for &id in &self.active_ids {
                self.fair_epoch_done[id as usize] = false;
            }
        }
    }

    /// The particles an asynchronous tick activates: half (rounded up, at least one) of
    /// those not yet activated in this epoch, in a seeded order. Under `WeakAsync` a particle
    /// that still has a move pending from an earlier tick is not chosen again, and a lone pick
    /// gets a peer so that two looks overlap.
    fn select_fair_async_subset(&mut self) -> Vec<u32> {
        if self.active_ids.is_empty() {
            return Vec::new();
        }
        if self.fair_epoch_done.len() < self.agents.len() {
            self.fair_epoch_done.resize(self.agents.len(), false);
        }
        let weak = matches!(self.scheduler, SchedulerMode::WeakAsync);

        let mut unactivated: Vec<u32> = self
            .active_ids
            .iter()
            .copied()
            .filter(|&id| {
                !self.fair_epoch_done[id as usize] && !(weak && self.weak_pending.contains_key(&id))
            })
            .collect();
        if unactivated.is_empty() {
            return unactivated;
        }

        self.shuffle_ids(&mut unactivated);
        let k = unactivated.len().div_ceil(2).max(1);
        unactivated.truncate(k);

        if weak && unactivated.len() == 1 && self.active_ids.len() >= 2 {
            let chosen0 = unactivated[0];
            if let Some(&peer) = self
                .active_ids
                .iter()
                .find(|&&id| id != chosen0 && !self.weak_pending.contains_key(&id))
            {
                unactivated.push(peer);
            }
        }
        unactivated
    }

    /// Of the simultaneous moves of a `Synchronous` round, the ones to carry out under
    /// `ConnectivityPolicy::Connected`: the whole batch when the configuration after all of
    /// them is as connected as before, otherwise the moves one by one in order, each kept only
    /// if the configuration after it and all those kept before it still is. The moves are
    /// judged together, as the particles move together, never against a stale graph.
    fn validated_batch(&mut self, winners: Vec<(u32, MoveTarget)>) -> Vec<(u32, MoveTarget)> {
        let all: Vec<(u32, GridPos)> = winners.iter().map(|&(id, t)| (id, t.pos())).collect();
        if self.moves_preserve_connectivity(&all) {
            return winners;
        }
        let mut kept: Vec<(u32, MoveTarget)> = Vec::with_capacity(winners.len());
        let mut kept_moves: Vec<(u32, GridPos)> = Vec::with_capacity(winners.len());
        for (id, t) in winners {
            kept_moves.push((id, t.pos()));
            if self.moves_preserve_connectivity(&kept_moves) {
                kept.push((id, t));
            } else {
                kept_moves.pop();
                self.connectivity_rejections += 1;
            }
        }
        kept
    }

    /// Executes a single discrete scheduler round (returns the number of particle activations).
    pub fn step_discrete(&mut self) -> u64 {
        if self.active_ids.is_empty() {
            self.scheduler_rounds += 1;
            self.last_conflicts.clear();
            return 0;
        }
        self.last_conflicts.clear();

        let activated = match self.scheduler {
            SchedulerMode::Continuous => return 0,
            SchedulerMode::Sequential => {
                let len = self.active_ids.len();
                let idx = if matches!(self.algorithm, AlgorithmMode::Randomized) {
                    self.random_decisions += 1;
                    self.rng.next_index(len)
                } else {
                    let i = self.scheduler_cursor % len;
                    self.scheduler_cursor = (i + 1) % len;
                    i
                };
                let id = self.active_ids[idx];
                self.mark_activated(id);
                if let Some(target) = self.select_move_target(id, true) {
                    self.commit_discrete_move(id, target, false);
                } else if self.should_solidify_discrete(id) {
                    let _ = self.solidify(id, true);
                }
                1
            }
            SchedulerMode::Synchronous => self.step_synchronous(),
            SchedulerMode::StrongAsync => {
                let chosen = self.select_fair_async_subset();
                let activated = chosen.len() as u64;
                for id in chosen {
                    self.mark_activated(id);
                    if self.agents[id as usize].state == AgentState::Solidified {
                        continue;
                    }
                    if let Some(target) = self.select_move_target(id, true) {
                        self.commit_discrete_move(id, target, false);
                    } else if self.should_solidify_discrete(id) {
                        let _ = self.solidify(id, true);
                    }
                }
                activated
            }
            SchedulerMode::WeakAsync => self.step_weak_async(),
        };
        self.scheduler_rounds += 1;
        self.scheduler_activations += activated;
        self.close_epoch_if_covered();
        activated
    }

    /// One `Synchronous` round: every particle looks at the round-start configuration, target
    /// conflicts are resolved, and the winning moves are validated and carried out together.
    fn step_synchronous(&mut self) -> u64 {
        let ids = self.active_ids.clone();
        let mut proposals: BTreeMap<GridPos, Vec<(u32, MoveTarget)>> = BTreeMap::new();
        let mut to_solidify: Vec<u32> = Vec::new();

        // Phase 1: Simultaneous Look & Compute on frozen round-start snapshot.
        for &id in &ids {
            self.mark_activated(id);
            if let Some(target) = self.select_move_target(id, true) {
                proposals
                    .entry(target.pos())
                    .or_default()
                    .push((id, target));
            } else if self.should_solidify_discrete(id) {
                to_solidify.push(id);
            }
        }

        // Phase 2: Deterministic (or randomized) target-conflict resolution.
        let mut winners: Vec<(u32, MoveTarget)> = Vec::with_capacity(proposals.len());
        for (pos, contenders) in proposals {
            let (winner_id, winner_target) = if contenders.len() == 1 {
                contenders[0]
            } else {
                self.conflict_aborts += (contenders.len() - 1) as u64;
                if matches!(self.algorithm, AlgorithmMode::Randomized) {
                    self.random_decisions += 1;
                    let pick = self.rng.next_index(contenders.len());
                    contenders[pick]
                } else {
                    contenders[0]
                }
            };
            if contenders.len() > 1 {
                self.last_conflicts.push(ConflictRecord {
                    cell: pos,
                    contenders: contenders.iter().map(|&(id, _)| id).collect(),
                    winner: Some(winner_id),
                });
            }
            if self.agents[winner_id as usize].state == AgentState::Solidified {
                continue;
            }
            winners.push((winner_id, winner_target));
        }

        // Phase 3: commit. Under `Connected` the batch is validated as a whole first, and
        // the solidifications wait until every move of the round is made.
        let connected = matches!(self.connectivity, ConnectivityPolicy::Connected);
        if connected {
            winners = self.validated_batch(winners);
        }
        let mut moved: Vec<u32> = Vec::new();
        for (id, target) in winners {
            self.commit_discrete_move(id, target, connected);
            moved.push(id);
        }
        if connected {
            to_solidify.extend(moved);
        }
        for id in to_solidify {
            if self.should_solidify_discrete(id) {
                let _ = self.solidify(id, true);
            }
        }
        ids.len() as u64
    }

    /// One `WeakAsync` tick. An activation is a Look (the particle picks its move on the
    /// configuration it sees) and its Act is a later tick: the move stays pending while
    /// others act, and is checked against the live configuration only when it is carried
    /// out, so looks and acts of different particles overlap across ticks and a move can
    /// have gone stale (a conflict abort). The looks of this tick see the configuration
    /// before this tick's acts, which are the moves looked at in earlier ticks.
    fn step_weak_async(&mut self) -> u64 {
        let chosen = self.select_fair_async_subset();
        let activated = chosen.len() as u64;

        // Look phase.
        let mut looked: Vec<(u32, Option<MoveTarget>)> = Vec::with_capacity(chosen.len());
        for &id in &chosen {
            self.mark_activated(id);
            let action = if self.agents[id as usize].state == AgentState::Solidified {
                None
            } else {
                self.select_move_target(id, true)
            };
            looked.push((id, action));
        }

        // Act phase: the moves looked at in earlier ticks, in a seeded adversarial order.
        let mut acting: Vec<(u32, MoveTarget)> =
            std::mem::take(&mut self.weak_pending).into_iter().collect();
        for i in (1..acting.len()).rev() {
            let j = self.rng.next_index(i + 1);
            acting.swap(i, j);
        }
        for (id, target) in acting {
            if self.agents[id as usize].state == AgentState::Solidified {
                continue;
            }
            // Stale-snapshot check on the live grid.
            let occ = self.grid.occupant(target.x, target.y, target.z);
            if self.grid.is_wall(target.x, target.y, target.z) || (occ != NO_AGENT && occ != id) {
                self.conflict_aborts += 1;
                self.last_conflicts.push(ConflictRecord {
                    cell: target.pos(),
                    contenders: vec![id],
                    winner: (occ != NO_AGENT && occ != id).then_some(occ),
                });
                continue;
            }
            if matches!(self.connectivity, ConnectivityPolicy::Connected)
                && !self.move_preserves_connectivity(id, target.pos())
            {
                self.connectivity_rejections += 1;
                continue;
            }
            self.commit_discrete_move(id, target, false);
        }

        // The looks of this tick wait to be carried out; a particle with no move may solidify.
        for (id, action) in looked {
            if self.agents[id as usize].state == AgentState::Solidified {
                continue;
            }
            match action {
                Some(target) => {
                    self.weak_pending.insert(id, target);
                }
                None => {
                    if self.should_solidify_discrete(id) {
                        let _ = self.solidify(id, true);
                    }
                }
            }
        }
        activated
    }

    // -------------------------------------------------------------------------
    // Main simulation tick
    // -------------------------------------------------------------------------

    /// Advances the simulation by `dt` seconds.
    pub fn update(&mut self, dt: f64) {
        self.sim_time += dt;
        if self.is_auto_filling && !self.funnels.is_empty() {
            self.spawn_timer += dt;
            if self.spawn_timer >= self.spawn_interval {
                self.spawn_timer = 0.0;
                let funnel_count = self.funnels.len();
                for i in 0..funnel_count {
                    let f = self.funnels[i];
                    self.inject_particle(f);
                }
            }
        }

        if !matches!(self.communication, CommunicationModel::Implicit) {
            self.run_auto_communication_round();
        }

        if matches!(self.scheduler, SchedulerMode::Continuous) {
            // Rounds are only counted while something can happen.
            let round_running = !self.active_ids.is_empty()
                && (self.is_auto_filling
                    || self
                        .active_ids
                        .iter()
                        .any(|&id| !self.agents[id as usize].is_idle()));
            let outward = matches!(self.push_order, PushOrder::Outward);
            // Single-pass in-place compaction: zero heap allocations, exact creation order.
            let mut write = 0;
            let len = self.active_ids.len();
            let speed = self.agent_speed;
            for read in 0..len {
                let id = self.active_ids[read];
                // Recheck the destination before handing over occupancy: an expansion
                // never completes into a solidified (wall) cell, so a cell is never held,
                // and later solidified, a second time.
                {
                    let a = self.agents[id as usize];
                    if a.state == AgentState::Expanding
                        && a.target_pos() != a.pos()
                        && self.grid.is_wall(a.target_x, a.target_y, a.target_z)
                    {
                        self.retract_expansion(id, NO_AGENT);
                        if outward {
                            self.release_followers(id);
                        }
                    }
                }
                let hold = outward && self.must_hold(&self.agents[id as usize]);
                let was_contracting = self.agents[id as usize].state == AgentState::Contracting;
                let handed_off = self.agents[id as usize].advance_phase_held(dt, speed, hold);
                if was_contracting && self.agents[id as usize].state == AgentState::Contracted {
                    self.round_contracted += 1;
                }
                if let Some(old) = handed_off {
                    self.grid.clear_occupant_if(old.x, old.y, old.z, id);
                    let a = &self.agents[id as usize];
                    self.grid.set_occupant(a.x, a.y, a.z, id);
                }

                let should_solidify = {
                    let a = &self.agents[id as usize];
                    a.is_idle() && a.planned.is_none() && !self.can_move_further_for_agent(a)
                };
                // A solidified particle is dropped from the compacted list; one the
                // connectivity policy refuses to solidify stays.
                let solidified = should_solidify && self.solidify(id, false);
                if !solidified {
                    self.active_ids[write] = id;
                    write += 1;
                }
            }
            self.active_ids.truncate(write);
            if outward {
                self.start_pointed_expansions();
            }
            if round_running {
                self.advance_round_clock(dt);
            }
        } else {
            let _ = self.step_discrete();
        }

        // S#26: Optional periodic trapped/stranded agent scan.
        if self.detect_trapped && !self.active_ids.is_empty() {
            self.trapped_scan_timer += dt;
            if self.trapped_scan_timer >= self.trapped_scan_interval {
                self.trapped_scan_timer = 0.0;
                let _ = self.scan_for_stranded_agent();
            }
        }

        // S#26: Drain forced solidification queue if active.
        if !self.solidify_queue.is_empty() {
            let _ = self.process_solidify_queue(dt);
        }

        // S#26: Optional automatic completion detection.
        if self.auto_complete {
            let _ = self.check_simulation_complete();
        }

        // S#31: Track connected components when connectivity policy is active.
        if !matches!(self.connectivity, ConnectivityPolicy::Unchecked) {
            self.refresh_connectivity_telemetry(true);
        }
    }

    /// Injects one particle at every placed funnel (used by manual injection schedules).
    pub fn inject_all_funnels(&mut self) {
        let n = self.funnels.len();
        for i in 0..n {
            let f = self.funnels[i];
            self.inject_particle(f);
        }
    }
}

#[path = "visuals.rs"]
mod visuals;

#[cfg(test)]
#[path = "push_wave_tests.rs"]
mod push_wave_tests;

#[cfg(test)]
#[path = "contact_graph_tests.rs"]
mod contact_graph_tests;

#[cfg(test)]
#[path = "audit_fix_tests.rs"]
mod audit_fix_tests;

#[cfg(test)]
#[path = "visuals_tests.rs"]
mod visuals_tests;

#[cfg(test)]
#[path = "fillable_cavity_tests.rs"]
mod fillable_cavity_tests;
