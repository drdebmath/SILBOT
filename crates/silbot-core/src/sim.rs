//! Chain-push programmable matter simulator engine.

use crate::agent::{Agent, AgentState};
use crate::config::{BlockConfig, GridPos, SimConfig, CHANNEL_COLORS};
use crate::grid::{CellGrid, NO_AGENT};
use crate::lattice::{build_default_cavity, grid_to_world};
use crate::rng::Rng;
use crate::structure::{build_solid_nodes, SolidNode};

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
}

const DIAG_FALLS: [(i32, i32, i32); 4] = [(0, -1, 1), (0, -1, -1), (1, -1, 0), (-1, -1, 0)];
const DOWN_MOVES: [(i32, i32, i32); 5] = [
    (0, -1, 0),
    (0, -1, 1),
    (0, -1, -1),
    (1, -1, 0),
    (-1, -1, 0),
];
const ALL_HORIZ_MOVES: [(i32, i32, i32); 4] = [(0, 0, 1), (0, 0, -1), (1, 0, 0), (-1, 0, 0)];

#[derive(Clone, Copy, Debug)]
struct MoveTarget {
    x: i32,
    y: i32,
    z: i32,
    is_falling: bool,
}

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
}

impl Simulator {
    /// Creates a new simulator from `config`.
    #[must_use]
    pub fn new(config: &SimConfig) -> Self {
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
                let (cavity, entries) = build_default_cavity(config.block);
                (cavity, entries.len())
            }
        };

        let grid = CellGrid::new(config.block, &cavity_cells);
        let initial_cavity_cells = grid.cavity_count();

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
        }
    }

    /// Builds the static solid structure nodes for rendering and raycasting.
    #[must_use]
    pub fn build_structure(&self) -> Vec<SolidNode> {
        build_solid_nodes(self.block, &self.grid)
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
            can_move_further: self.can_move_further(a),
            color_hex: a.color_hex(),
        })
    }

    /// Collects world positions of all currently unfilled cavity cells.
    pub fn collect_cavity_world_positions(&self, coords_scratch: &mut Vec<GridPos>, out: &mut Vec<[f32; 3]>) {
        self.grid.collect_cavity_coords(coords_scratch);
        out.clear();
        out.reserve(coords_scratch.len());
        for &c in coords_scratch.iter() {
            out.push(grid_to_world(c.x, c.y, c.z).to_f32());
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
        self.grid.ensure_contains(node.x, node.y, node.z);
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
        // Preserve exact RNG draw order from JS: color, prefDirZ, prefDirX.
        let color_idx = self.rng.next_index(CHANNEL_COLORS.len()) as u8;
        let pref_dir_z = self.rng.next_sign();
        let pref_dir_x = self.rng.next_sign();

        let id = self.agents.len() as u32;
        self.agents
            .push(Agent::new(x, y, z, color_idx, pref_dir_z, pref_dir_x));
        self.grid.set_occupant(x, y, z, id);
        self.active_ids.push(id);
        Some(id)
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
        let agent = &mut self.agents[agent_id as usize];
        agent.state = AgentState::Expanding;
        agent.last_pos = if is_falling {
            None
        } else {
            Some(GridPos::new(agent.x, agent.y, agent.z))
        };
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
        self.grid.set_occupant(target_x, target_y, target_z, agent_id);
        true
    }

    /// Injects one particle at `funnel_node`, triggering a recursive push chain if occupied.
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

        let feed_y = spawn_y + 1;
        if self.is_node_blocked(funnel_node.x, feed_y, funnel_node.z, NO_AGENT, false) {
            return;
        }
        if !self.trigger_push(blocking) {
            return;
        }

        if let Some(agent_id) = self.create_agent_at(funnel_node.x, feed_y, funnel_node.z) {
            self.begin_expansion(agent_id, funnel_node.x, spawn_y, funnel_node.z, false, true);
        }
    }

    fn trigger_push(&mut self, agent_id: u32) -> bool {
        self.grid.begin_visit();
        self.trigger_push_inner(agent_id)
    }

    fn trigger_push_inner(&mut self, agent_id: u32) -> bool {
        let agent = self.agents[agent_id as usize];
        if !agent.is_idle() {
            return false;
        }
        if !self.grid.mark_visited(agent.x, agent.y, agent.z) {
            return false;
        }

        let Some(target) = self.find_move_target(&agent) else {
            if !self.can_move_further(&agent) {
                self.make_solid(agent_id, true);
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

    #[inline]
    fn can_move_further(&self, agent: &Agent) -> bool {
        if agent.y >= self.block.height - 2 {
            return true;
        }

        for (dx, dy, dz) in DOWN_MOVES {
            if self.grid.is_cavity(agent.x + dx, agent.y + dy, agent.z + dz) {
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

    fn make_solid(&mut self, agent_id: u32, remove_from_active: bool) {
        let (x, y, z, tx, ty, tz) = {
            let agent = &mut self.agents[agent_id as usize];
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
        self.grid.remove_cavity(x, y, z);
        self.grid.set_wall(x, y, z);
        self.grid.clear_occupant_if(x, y, z, agent_id);
        if tx != x || ty != y || tz != z {
            self.grid.clear_occupant_if(tx, ty, tz, agent_id);
        }

        if remove_from_active {
            if let Some(pos) = self.active_ids.iter().position(|&id| id == agent_id) {
                self.active_ids.remove(pos);
            }
        }

        self.solidified_world
            .push(grid_to_world(x, y, z).to_f32());
        self.solidified_count += 1;

        if self.solidified_count.is_multiple_of(10) {
            self.logs.push(format!(
                "Milestone: {} particles solidified.",
                self.solidified_count
            ));
        }
    }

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

        // Single-pass in-place compaction: zero heap allocations, exact creation order.
        let mut write = 0;
        let len = self.active_ids.len();
        let speed = self.agent_speed;
        for read in 0..len {
            let id = self.active_ids[read];
            let handed_off = self.agents[id as usize].advance_phase(dt, speed);
            if let Some(old) = handed_off {
                self.grid.clear_occupant_if(old.x, old.y, old.z, id);
                let a = &self.agents[id as usize];
                self.grid.set_occupant(a.x, a.y, a.z, id);
            }

            let should_solidify = {
                let a = &self.agents[id as usize];
                a.is_idle() && !self.can_move_further(a)
            };
            if should_solidify {
                self.make_solid(id, false);
            } else {
                self.active_ids[write] = id;
                write += 1;
            }
        }
        self.active_ids.truncate(write);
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
