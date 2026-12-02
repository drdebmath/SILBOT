//! The SILBOT engine handle the page drives: simulation, WebGL2 scene, camera and canvas input.
//!
//! The chrome (toolbar, settings, HUD, inspector, shortcuts, links) is the page's, built on the
//! shared visual kit in `web/kit/`. This side owns what must be exact or fast: the simulator, the
//! instanced 3D scene, picking, the turn beats of the discrete schedulers, and the data the page
//! draws from (`stats_json`, `inspect_json`, `overlay`, `caption_json`).

use crate::camera::{pick_active_agent, pick_structure_node, Aabb, CameraPreset, OrbitCamera};
use crate::explain::{
    cell, classify_move, communication_note, explain_agent, memory_note, orientation_note,
    scheduler_name,
};
use crate::math::Vec3;
use crate::renderer::{RenderOptions, StructureViewMode, WebGlRenderer};
use crate::scene::{
    agent_color, pack_structure, pal, push_sphere, push_tube, tint, ColorBy, Slot, CHANNEL_LIGHT,
};
use crate::shaders::PALETTE_SLOTS;
use serde_json::{json, Map, Value};
use silbot_core::config::validate_request;
use silbot_core::lattice::grid_to_world;
use silbot_core::{
    hcp_neighbors, AgentState, AlgorithmMode, CommunicationModel, ConnectivityPolicy, GridPos,
    OrientationModel, Preset, SchedulerMode, ShapePreset, SimConfig, Simulator, SolidNode,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use web_sys::{Event, HtmlCanvasElement, PointerEvent, WheelEvent, Window};

/// Simulated seconds of one tick: the fine step, and one round of a discrete scheduler.
const TICK_DT: f64 = 0.05;
/// Floats per overlay mark (see `SilbotApp::overlay`).
const MARK_FLOATS: usize = 9;

// What `frame` reports changed since the last call.
const EV_SELECTION: u32 = 1;
const EV_LOGS: u32 = 2;
const EV_HOVER: u32 = 4;
const EV_CAPTION: u32 = 8;
const EV_RUN: u32 = 16;
const EV_ENDED: u32 = 32;

// Where each beat of a turn starts, as a fraction of the turn: who, look, decide, move.
const BEAT_STARTS: [f64; 4] = [0.0, 0.2, 0.45, 0.7];

#[derive(Clone, Copy, Debug)]
struct ActivePointer {
    id: i32,
    button: i16,
    shift: bool,
    start_x: f32,
    start_y: f32,
    x: f32,
    y: f32,
    moved: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Playback {
    /// Simulated seconds per wall-clock second.
    Rate(f64),
    /// Wall-clock seconds per turn of a discrete scheduler, played as four beats.
    PerTurn(f64),
}

#[derive(Clone, Copy, Debug)]
struct MoveRec {
    id: u32,
    from: GridPos,
    to: GridPos,
}

/// One round of a discrete scheduler, replayed as who / look / decide / move.
struct Turn {
    /// The simulator as it was before the round: drawn during the first three beats.
    before: Simulator,
    elapsed: f64,
    duration: f64,
    who: Vec<u32>,
    moves: Vec<MoveRec>,
    head: String,
    beats: [String; 4],
    shown_beat: usize,
}

impl Turn {
    fn beat(&self) -> usize {
        let f = if self.duration > 0.0 {
            self.elapsed / self.duration
        } else {
            1.0
        };
        BEAT_STARTS.iter().rposition(|&s| f >= s).unwrap_or(0)
    }

    /// Progress of the move beat, `0..=1`.
    #[allow(clippy::cast_possible_truncation)]
    fn move_t(&self) -> f32 {
        let f = if self.duration > 0.0 {
            self.elapsed / self.duration
        } else {
            1.0
        };
        (((f - BEAT_STARTS[3]) / (1.0 - BEAT_STARTS[3])).clamp(0.0, 1.0)) as f32
    }
}

#[derive(Clone, Copy, Debug)]
struct ViewOptions {
    color_by: ColorBy,
    gizmos: bool,
    circuits: bool,
    holes: bool,
    local_view: bool,
    labels: bool,
    trapped: bool,
    /// S8: who contended for a cell, and the moves looked at and not yet made.
    conflicts: bool,
    /// S8: the bonds the selection's pending move would break.
    bond_preview: bool,
    /// S8: the pins of the selection's faces (reconfigurable circuits).
    pins: bool,
    /// S8: an expanded particle as a capsule, with the cell it reserves.
    capsules: bool,
}

/// What the set of particles in sight depends on: the run, the beat, the camera and the cutaway.
#[derive(Clone, Debug, Default, PartialEq)]
struct SightKey {
    generation: u64,
    beat: usize,
    count: usize,
    camera: [i32; 6],
    clip: [i32; 3],
    mode: &'static str,
}

pub(crate) struct AppState {
    window: Window,
    canvas: HtmlCanvasElement,
    // Model: the settings as the panel has them, and what the running simulation was built from.
    settings: Map<String, Value>,
    cfg: SimConfig,
    preset: Preset,
    dirty: bool,
    sim: Simulator,
    solid_nodes: Vec<SolidNode>,
    solid_bounds: Aabb,
    // Scene
    camera: OrbitCamera,
    renderer: WebGlRenderer,
    render_opts: RenderOptions,
    view: ViewOptions,
    slice_pct: [f32; 3],
    agents_buf: Vec<f32>,
    scratch: Vec<f32>,
    cavity_coords_scratch: Vec<GridPos>,
    cavity_world_scratch: Vec<[f32; 3]>,
    /// Where each active particle is drawn this frame, by id.
    shown: Vec<(u32, [f32; 3])>,
    /// Counts simulator changes, so derived data is recomputed only when the state moved.
    generation: u64,
    derived_generation: u64,
    marks_dirty: bool,
    /// The hole whose cycle is drawn in full (`SilbotApp::cycle_hole`).
    hole_focus: Option<usize>,
    trapped: HashSet<u32>,
    component_of: HashMap<u32, usize>,
    // Run
    playing: bool,
    playback: Playback,
    rate_accum: f64,
    turn: Option<Turn>,
    seq_cursor: usize,
    ended: bool,
    // Interaction
    embed: bool,
    pointers: Vec<ActivePointer>,
    hovered_funnel: Option<([f32; 3], bool)>,
    hovered_agent: Option<u32>,
    hover: Option<(String, f32, f32)>,
    selected: Option<u32>,
    logs: Vec<String>,
    events: u32,
    viewport_w: f32,
    viewport_h: f32,
    /// What the page's panels cover at each edge, in CSS pixels: top, right, bottom, left.
    insets: [f32; 4],
    /// The particles the structure does not hide from the camera, with what they were worked out for.
    in_sight: RefCell<(SightKey, Vec<u32>)>,
    last_ts: Option<f64>,
    frame_count: u64,
    last_frame_ms: f64,
    /// Instances in the last drawn scene: hole marks, local-view cells, bonds (15 floats each).
    scene_counts: [usize; 4],
}

fn total_agents(sim: &Simulator) -> usize {
    sim.active_agent_count() + sim.solidified_count()
}

fn is_discrete(sim: &Simulator) -> bool {
    !matches!(sim.scheduler(), SchedulerMode::Continuous)
}

fn world_of(p: GridPos) -> [f32; 3] {
    grid_to_world(p.x, p.y, p.z).to_f32()
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Builds the core's configuration from the page's settings (`web/settings.js`): the keys are
/// the fields of `SimConfig`, plus `preset` and `memory_bits`, which are folded in here.
fn build_config(settings: &Map<String, Value>) -> Result<(SimConfig, Preset), String> {
    let mut m = settings.clone();
    let preset_key = m
        .remove("preset")
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| "default".to_owned());
    let preset = Preset::from_key(&preset_key);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let bits = m
        .remove("memory_bits")
        .and_then(|v| v.as_f64())
        .map_or(4, |b| b.clamp(1.0, 16.0).round() as u8);
    if m.get("memory").and_then(Value::as_str) == Some("constant_bits") {
        m.insert("memory".to_owned(), json!({ "constant_bits": bits }));
    }
    let mut cfg: SimConfig =
        serde_json::from_value(Value::Object(m)).map_err(|e| format!("settings: {e}"))?;
    cfg.seed = cfg.seed.max(1);
    let (preset_cfg, _, _) = preset.build(cfg.seed);
    if preset_cfg.cavity_cells.is_some() {
        cfg.cavity_cells = preset_cfg.cavity_cells;
    }
    // The fillable cavity fills completely; the particles left over at the funnel then solidify,
    // so the run ends with `cavity_filled` instead of waiting for them.
    if matches!(preset, Preset::FillableCavity) {
        cfg.auto_complete = true;
    }
    // The same bounds as the CLI and the headless runner: a settings object that names an
    // impossible block is an error shown to the reader, not an allocation.
    validate_request(&cfg, &[], None).map_err(|e| format!("settings: {e}"))?;
    Ok((cfg, preset))
}

impl AppState {
    fn log(&mut self, message: &str) {
        self.logs.push(message.to_owned());
        self.events |= EV_LOGS;
    }

    fn collect_logs(&mut self) {
        let drained = self.sim.drain_logs();
        if !drained.is_empty() {
            self.logs.extend(drained);
            self.events |= EV_LOGS;
        }
    }

    fn pristine(&self) -> bool {
        total_agents(&self.sim) == 0
    }

    fn finished(&self) -> bool {
        self.sim.is_complete()
            || (self.sim.remaining_cavity_cells() == 0 && self.sim.active_agent_count() == 0)
    }

    /// Why the run ended: `cavity_filled` when no cavity cell is left, `stalled` when the run
    /// completed with cavity cells still empty (every funnel blocked and every particle trapped,
    /// so the rest solidified where it stood), `running` before the end.
    fn end_reason(&self) -> &'static str {
        if !self.finished() {
            "running"
        } else if self.sim.remaining_cavity_cells() == 0 {
            "cavity_filled"
        } else {
            "stalled"
        }
    }

    fn state_name(&self) -> &'static str {
        if self.ended {
            "ended"
        } else if self.playing {
            "running"
        } else if self.pristine() && self.sim.sim_time() == 0.0 {
            "ready"
        } else {
            "paused"
        }
    }

    /// Funnels a preset starts with, moved to the shape's own entry when the cavity is not the tunnel.
    fn preset_funnels(&self, preset: Preset) -> (Vec<GridPos>, bool) {
        let (_, funnels, auto) = preset.build(self.cfg.seed);
        if funnels.is_empty() {
            return (funnels, auto);
        }
        if matches!(self.cfg.shape, ShapePreset::DefaultTunnel) || self.cfg.cavity_cells.is_some() {
            (funnels, auto)
        } else {
            (vec![self.sim.default_funnel_pos()], auto)
        }
    }

    /// Builds a new run from the current settings. `keep_funnels` keeps the funnels now placed
    /// (a reset); otherwise the preset's own are placed (a new scenario).
    fn rebuild(&mut self, keep_funnels: bool) -> Result<(), String> {
        let (cfg, preset) = build_config(&self.settings)?;
        let prev_funnels = self.sim.funnels().to_vec();
        // Funnels sit on the rim of one cavity: another shape gets its own.
        let same_cavity = cfg.shape == self.cfg.shape && cfg.cavity_cells == self.cfg.cavity_cells;
        let keep_funnels = keep_funnels && same_cavity;
        self.cfg = cfg;
        self.preset = preset;
        self.sim = Simulator::try_new(&self.cfg).map_err(|e| format!("settings: {e}"))?;
        self.solid_nodes = self.sim.build_structure();
        self.solid_bounds = Aabb::from_nodes(&self.solid_nodes);
        let (outer, inner) = pack_structure(&self.solid_nodes);
        self.renderer.set_structure(&outer, &inner);

        let (funnels, auto) = if keep_funnels && !prev_funnels.is_empty() {
            (prev_funnels, true)
        } else {
            self.preset_funnels(preset)
        };
        for f in funnels {
            self.sim.place_funnel_at_node(f);
        }
        self.sim
            .toggle_auto_fill(auto && !self.sim.funnels().is_empty());

        self.playing = false;
        self.ended = false;
        self.dirty = false;
        self.turn = None;
        self.rate_accum = 0.0;
        self.seq_cursor = 0;
        self.selected = None;
        self.hole_focus = None;
        self.hovered_funnel = None;
        self.hovered_agent = None;
        self.hover = None;
        self.trapped.clear();
        self.component_of.clear();
        self.generation += 1;
        self.marks_dirty = true;
        self.update_clip_bounds();
        self.collect_logs();
        self.events |= EV_RUN | EV_SELECTION | EV_CAPTION | EV_HOVER;
        self.render_frame();
        Ok(())
    }

    /// One `update` of the core. In the sequential scheduler it also returns the particle that was
    /// activated, by mirroring the core's round-robin cursor over the active list.
    fn sim_update(&mut self, dt: f64) -> Option<u32> {
        let mirror = matches!(self.sim.scheduler(), SchedulerMode::Sequential)
            && matches!(self.sim.algorithm(), AlgorithmMode::Deterministic);
        let pre: Vec<u32> = if mirror {
            self.sim.active_agent_entries().map(|(id, _)| id).collect()
        } else {
            Vec::new()
        };
        let total_before = total_agents(&self.sim);
        self.sim.update(dt);
        self.generation += 1;
        let mut who = None;
        if mirror {
            // Particles injected in this tick join the end of the active list before the activation.
            let spawned = total_agents(&self.sim).saturating_sub(total_before);
            let len = pre.len() + spawned;
            if len > 0 {
                let i = self.seq_cursor % len;
                self.seq_cursor = (i + 1) % len;
                #[allow(clippy::cast_possible_truncation)]
                let id = if i < pre.len() {
                    pre[i]
                } else {
                    (total_before + (i - pre.len())) as u32
                };
                who = Some(id);
            }
        }
        self.collect_logs();
        if !self.ended && self.finished() {
            self.ended = true;
            self.playing = false;
            self.events |= EV_ENDED | EV_RUN;
        }
        who
    }

    /// Runs one round of a discrete scheduler and keeps what happened, to replay it as beats.
    #[allow(clippy::too_many_lines)]
    fn begin_turn(&mut self, duration: f64) {
        let before = self.sim.clone();
        let total_before = total_agents(&before);
        let pre_active: Vec<u32> = before.active_agent_entries().map(|(id, _)| id).collect();
        let telemetry_before = before.telemetry();
        let seq_who = self.sim_update(TICK_DT);
        let telemetry = self.sim.telemetry();

        let mut moves = Vec::new();
        let mut solidified: Vec<u32> = Vec::new();
        #[allow(clippy::cast_possible_truncation)]
        for id in 0..total_agents(&self.sim) as u32 {
            if (id as usize) >= total_before {
                continue;
            }
            let (Some(a), Some(b)) = (self.sim.agent(id), before.agent(id)) else {
                continue;
            };
            if b.state == AgentState::Solidified {
                continue;
            }
            if b.pos() != a.pos() {
                moves.push(MoveRec {
                    id,
                    from: b.pos(),
                    to: a.pos(),
                });
            }
            if a.state == AgentState::Solidified {
                solidified.push(id);
            }
        }
        let spawned = total_agents(&self.sim).saturating_sub(total_before);
        if pre_active.is_empty() {
            // Nobody to activate yet (the fill has not reached the block): a round with nothing to
            // explain, so it is not played as beats.
            self.end_turn();
            return;
        }
        let round = telemetry.scheduler_rounds;
        let activations = telemetry
            .scheduler_activations
            .saturating_sub(telemetry_before.scheduler_activations);
        let conflicts = telemetry
            .conflict_aborts
            .saturating_sub(telemetry_before.conflict_aborts);
        let rejections = telemetry
            .connectivity_rejections
            .saturating_sub(telemetry_before.connectivity_rejections);
        let height = self.sim.block().height;
        let mode = self.sim.scheduler();
        let plural = |n: usize| if n == 1 { "" } else { "s" };

        let (who, head, beats) = match (mode, seq_who) {
            (SchedulerMode::Sequential, Some(w)) => {
                let (mut free, mut held, mut wall, mut outside) = (0, 0, 0, 0);
                if let Some(view) = before.sense_agent_neighbors(w) {
                    for n in view {
                        if n.occupant.is_some() {
                            held += 1;
                        } else if n.is_wall {
                            wall += 1;
                        } else if n.is_cavity {
                            free += 1;
                        } else {
                            outside += 1;
                        }
                    }
                }
                let beyond = if outside > 0 {
                    format!(" ({outside} lie outside the cavity)")
                } else {
                    String::new()
                };
                let mv = moves.iter().find(|m| m.id == w);
                let became_wall = solidified.contains(&w);
                let decide = match mv {
                    Some(m) => format!("Decide: {}.", classify_move(m.from, m.to, height).rule()),
                    None if became_wall => {
                        "Decide: no cell below or beside it is free cavity, so it solidifies.".to_owned()
                    }
                    None if rejections > 0 => {
                        "Decide: its only move would split the particle system, so it stays.".to_owned()
                    }
                    None => "Decide: the cell its rule picks is taken, so it stays.".to_owned(),
                };
                let action = match (mv, became_wall) {
                    (Some(m), true) => format!(
                        "Move: it steps to {} and, with no further move there, becomes wall.",
                        cell(m.to)
                    ),
                    (Some(m), false) => format!("Move: it steps to {}.", cell(m.to)),
                    (None, true) => "Move: it becomes wall where it stands.".to_owned(),
                    (None, false) => "Move: nothing moves this round.".to_owned(),
                };
                (
                    vec![w],
                    format!("Round {round} · Particle {w}"),
                    [
                        format!("Who: the sequential scheduler activates particle {w}; every other particle waits."),
                        format!("Look: of its 12 neighbour cells, {free} are free cavity, {held} hold particles and {wall} are wall{beyond}."),
                        decide,
                        action,
                    ],
                )
            }
            (SchedulerMode::Synchronous, _) => (
                pre_active.clone(),
                format!("Round {round} · all particles"),
                [
                    format!(
                        "Who: all {} particle{} are activated together.",
                        pre_active.len(),
                        plural(pre_active.len())
                    ),
                    "Look: each reads its own 12 neighbour cells from the same snapshot.".to_owned(),
                    format!(
                        "Decide: {} choose a move and {} solidify; {} lost a contested cell and stay.",
                        moves.len(),
                        solidified.len(),
                        conflicts
                    ),
                    format!(
                        "Move: {} particle{} move at once.",
                        moves.len(),
                        plural(moves.len())
                    ),
                ],
            ),
            _ => {
                let mut acted: Vec<u32> = moves.iter().map(|m| m.id).collect();
                for &id in &solidified {
                    if !acted.contains(&id) {
                        acted.push(id);
                    }
                }
                let look = match mode {
                    SchedulerMode::WeakAsync => {
                        "Look: they read a snapshot that may be stale by the time they move."
                    }
                    SchedulerMode::StrongAsync => {
                        "Look: each looks and moves atomically, one after another."
                    }
                    _ => "Look: each reads its 12 neighbour cells.",
                };
                (
                    acted,
                    format!("Round {round} · {activations} particle{}", plural(usize::try_from(activations).unwrap_or(2))),
                    [
                        format!(
                            "Who: the {} scheduler activates {activations} of {} particles.",
                            scheduler_name(mode),
                            pre_active.len() + spawned
                        ),
                        look.to_owned(),
                        format!(
                            "Decide: {} move and {} solidify; {} gave up on a conflict.",
                            moves.len(),
                            solidified.len(),
                            conflicts
                        ),
                        format!(
                            "Move: {} particle{} step to their cells.",
                            moves.len(),
                            plural(moves.len())
                        ),
                    ],
                )
            }
        };

        self.turn = Some(Turn {
            before,
            elapsed: 0.0,
            duration: duration.max(0.05),
            who,
            moves,
            head,
            beats,
            shown_beat: 0,
        });
        self.events |= EV_CAPTION;
    }

    fn end_turn(&mut self) {
        if self.turn.take().is_some() {
            self.events |= EV_CAPTION;
        }
    }

    fn set_playing(&mut self, on: bool) {
        if on {
            // After the end, Play starts a new run. A paused run goes on with the settings it was
            // built from: changed ones wait for Reset (the page's "Reset to apply").
            if self.ended {
                let _ = self.rebuild(true);
            }
            if self.sim.funnels().is_empty() {
                let pos = self.sim.default_funnel_pos();
                self.sim.place_funnel_at_node(pos);
                self.collect_logs();
            }
            if self.pristine() && !self.sim.is_auto_filling() {
                self.sim.toggle_auto_fill(true);
                self.log("Auto-fill started. Injecting particles...");
            }
        }
        if self.playing != on {
            self.playing = on;
            self.last_ts = None;
            self.events |= EV_RUN;
        }
    }

    fn step_ticks(&mut self, ticks: u32, with_beats: bool) {
        self.set_playing(false);
        self.end_turn();
        if with_beats && ticks == 1 && is_discrete(&self.sim) {
            let duration = match self.playback {
                Playback::PerTurn(d) => d,
                Playback::Rate(_) => 1.0,
            };
            self.begin_turn(duration);
        } else {
            for _ in 0..ticks {
                let _ = self.sim_update(TICK_DT);
            }
        }
        self.events |= EV_RUN;
        self.render_frame();
    }

    fn toggle_funnel(&mut self, pos: GridPos) {
        let exists = self
            .sim
            .funnels()
            .iter()
            .any(|f| f.x == pos.x && f.z == pos.z);
        if exists {
            self.sim.remove_funnel_at(pos.x, pos.z);
        } else {
            self.sim.place_funnel_at_node(pos);
        }
        self.generation += 1;
        self.collect_logs();
        self.events |= EV_RUN;
    }

    fn update_clip_bounds(&mut self) {
        let min = self.solid_bounds.min;
        let max = self.solid_bounds.max;
        let margin = 0.6_f32;
        let calc = |lo: f32, hi: f32, pct: f32| -> f32 {
            if pct >= 99.5 {
                hi + 10.0
            } else {
                (lo - margin) + ((hi - lo) + 2.0 * margin) * (pct / 100.0)
            }
        };
        self.render_opts.clip_max = [
            calc(min.x, max.x, self.slice_pct[0]),
            calc(min.y, max.y, self.slice_pct[1]),
            calc(min.z, max.z, self.slice_pct[2]),
        ];
    }

    /// Brings the whole block into the part of the view the panels leave free.
    fn fit_camera(&mut self) {
        let [top, right, bottom, left] = self.insets;
        let free_w = 1.0 - (left + right) / self.viewport_w.max(1.0);
        let free_h = 1.0 - (top + bottom) / self.viewport_h.max(1.0);
        self.camera
            .fit(self.solid_bounds.min, self.solid_bounds.max, free_w, free_h);
    }

    fn include_structure_flags(&self) -> (bool, bool) {
        match self.render_opts.view_mode {
            StructureViewMode::Full => (true, true),
            StructureViewMode::Shell | StructureViewMode::XRay => (false, true),
            StructureViewMode::AgentsOnly => (false, false),
        }
    }

    /// What is under the pointer: an active particle, or a structure node.
    fn pick(&self, client_x: f32, client_y: f32) -> (Option<u32>, Option<SolidNode>) {
        let rect = self.canvas.get_bounding_client_rect();
        #[allow(clippy::cast_possible_truncation)]
        let (lx, ly) = (client_x - rect.left() as f32, client_y - rect.top() as f32);
        let Some(ray) = self
            .camera
            .screen_ray(lx, ly, self.viewport_w, self.viewport_h)
        else {
            return (None, None);
        };
        let (inc_outer, inc_inner) = self.include_structure_flags();
        let agent_hit = pick_active_agent(ray, &self.sim);
        let struct_hit = pick_structure_node(
            ray,
            self.solid_bounds,
            &self.solid_nodes,
            self.render_opts.clip_max,
            inc_outer,
            inc_inner,
        );
        match (agent_hit, struct_hit) {
            (Some((id, ta)), Some((_, ts))) if ta < ts => (Some(id), None),
            (Some((id, _)), None) => (Some(id), None),
            (_, Some((idx, _))) => (None, Some(self.solid_nodes[idx])),
            _ => (None, None),
        }
    }

    fn set_hover(&mut self, hover: Option<(String, f32, f32)>) {
        if self.hover.is_some() || hover.is_some() {
            self.events |= EV_HOVER;
        }
        self.hover = hover;
    }

    fn clear_hover(&mut self) {
        self.hovered_funnel = None;
        self.hovered_agent = None;
        self.set_hover(None);
        let _ = self.canvas.class_list().remove_1("clickable");
    }

    fn handle_hover(&mut self, client_x: f32, client_y: f32) {
        match self.pick(client_x, client_y) {
            (Some(id), _) => {
                self.hovered_funnel = None;
                self.hovered_agent = Some(id);
                let _ = self.canvas.class_list().add_1("clickable");
                let state = self.sim.agent(id).map_or("", |a| state_label(a.state));
                self.set_hover(Some((
                    format!("Particle {id} · {state} · click to inspect"),
                    client_x,
                    client_y,
                )));
            }
            (None, Some(node)) if node.is_top_clickable && !self.embed => {
                let exists = self
                    .sim
                    .funnels()
                    .iter()
                    .any(|f| f.x == node.pos.x && f.z == node.pos.z);
                self.hovered_agent = None;
                self.hovered_funnel = Some((node.world, exists));
                let _ = self.canvas.class_list().add_1("clickable");
                let action = if exists {
                    "click to remove the funnel"
                } else {
                    "click to place a funnel"
                };
                self.set_hover(Some((
                    format!("Cell {} · {action}", cell(node.pos)),
                    client_x,
                    client_y,
                )));
            }
            _ => self.clear_hover(),
        }
    }

    fn handle_tap(&mut self, client_x: f32, client_y: f32) {
        match self.pick(client_x, client_y) {
            (Some(id), _) => {
                self.selected = Some(id);
                self.events |= EV_SELECTION;
            }
            (None, Some(node)) if node.is_top_clickable && !self.embed => {
                self.toggle_funnel(node.pos);
            }
            _ => {
                if self.selected.take().is_some() {
                    self.events |= EV_SELECTION;
                }
            }
        }
        self.render_frame();
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn resize(&mut self) {
        let w = self
            .window
            .inner_width()
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(1280.0)
            .max(1.0);
        let h = self
            .window
            .inner_height()
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(800.0)
            .max(1.0);
        let dpr = self.window.device_pixel_ratio().clamp(1.0, 2.0);
        let px_w = (w * dpr).round() as u32;
        let px_h = (h * dpr).round() as u32;
        if self.canvas.width() != px_w {
            self.canvas.set_width(px_w);
        }
        if self.canvas.height() != px_h {
            self.canvas.set_height(px_h);
        }
        self.viewport_w = w as f32;
        self.viewport_h = h as f32;
        self.camera.aspect = (w / h) as f32;
        self.renderer.resize(px_w as i32, px_h as i32);
    }

    fn tick(&mut self, ts_ms: f64) {
        let dt_wall = match self.last_ts {
            Some(prev) => ((ts_ms - prev) / 1000.0).clamp(0.0, 0.1),
            None => 0.0,
        };
        self.last_ts = Some(ts_ms);
        let perf_start = self.window.performance().map_or(0.0, |p| p.now());
        #[allow(clippy::cast_possible_truncation)]
        let _ = self.renderer.advance_palette(dt_wall as f32);

        // A turn in progress plays to its end even when paused, so a single step shows its beats.
        let mut turn_done = false;
        if let Some(turn) = self.turn.as_mut() {
            turn.elapsed += dt_wall;
            let beat = turn.beat();
            if beat != turn.shown_beat {
                turn.shown_beat = beat;
                self.events |= EV_CAPTION;
            }
            turn_done = turn.elapsed >= turn.duration;
        }
        if turn_done {
            let keep_caption = !self.playing;
            if keep_caption {
                // Paused after a single step: leave the last beat on screen.
                if let Some(turn) = self.turn.as_mut() {
                    turn.elapsed = turn.duration;
                }
            } else {
                self.turn = None;
            }
        }

        if self.playing && dt_wall > 0.0 {
            let discrete = is_discrete(&self.sim);
            match self.playback {
                Playback::PerTurn(seconds) if discrete => {
                    if self.turn.is_none() {
                        self.begin_turn(seconds);
                    }
                }
                Playback::Rate(rate) | Playback::PerTurn(rate) => {
                    if self.turn.is_some() {
                        self.end_turn();
                    }
                    let rate = if matches!(self.playback, Playback::PerTurn(_)) {
                        1.0
                    } else {
                        rate
                    };
                    if discrete {
                        // One round per tick of simulated time, whatever the frame rate.
                        self.rate_accum += dt_wall * rate;
                        let mut rounds = 0;
                        while self.rate_accum >= TICK_DT && rounds < 64 && self.playing {
                            self.rate_accum -= TICK_DT;
                            let _ = self.sim_update(TICK_DT);
                            rounds += 1;
                        }
                        if rounds == 64 {
                            self.rate_accum = 0.0;
                        }
                    } else {
                        // Sub-step high speeds so movement and timers stay accurate.
                        let mut rem = dt_wall * rate;
                        let mut substeps = 0;
                        while rem > 1e-9 && substeps < 64 && self.playing {
                            let step_dt = rem.min(TICK_DT);
                            let _ = self.sim_update(step_dt);
                            rem -= step_dt;
                            substeps += 1;
                        }
                    }
                }
            }
        }

        self.render_frame();
        if let Some(perf) = self.window.performance() {
            self.last_frame_ms = perf.now() - perf_start;
        }
        self.frame_count += 1;
    }

    /// Trapped particles and connected components, recomputed when the simulation has moved.
    fn refresh_derived(&mut self) {
        if self.derived_generation == self.generation {
            return;
        }
        // The trapped test walks a push closure per particle: a few times a second is plenty.
        if !self.frame_count.is_multiple_of(12) && self.derived_generation != 0 {
            return;
        }
        self.derived_generation = self.generation;
        self.trapped.clear();
        let active = self.sim.active_agent_count();
        if self.view.trapped && active > 0 && active <= 400 {
            let ids: Vec<u32> = self
                .sim
                .active_agent_entries()
                .filter(|(_, a)| a.is_idle())
                .map(|(id, _)| id)
                .collect();
            for id in ids {
                if self.sim.check_trapped(id) {
                    self.trapped.insert(id);
                }
            }
        }
        self.component_of.clear();
        let wants_components = matches!(self.view.color_by, ColorBy::Component)
            || !matches!(self.sim.connectivity(), ConnectivityPolicy::Unchecked);
        if wants_components && active > 0 {
            self.component_of = label_components(&self.sim);
        }
    }

    #[allow(clippy::too_many_lines)]
    fn render_frame(&mut self) {
        self.refresh_derived();
        let (beat, move_t) = self
            .turn
            .as_ref()
            .map_or((usize::MAX, 1.0), |t| (t.beat(), t.move_t()));
        // During who / look / decide the scene still shows the round's starting configuration.
        let scene: &Simulator = match &self.turn {
            Some(turn) if beat < 3 => &turn.before,
            _ => &self.sim,
        };

        self.renderer
            .sync_solidified(scene.solidified_world_positions());
        self.renderer.sync_funnels(scene.funnel_world_positions());

        // Active particles, coloured from the palette.
        self.agents_buf.clear();
        self.shown.clear();
        for (id, agent) in scene.active_agent_entries() {
            let pose = agent.render_pose();
            let mut position = pose.position;
            if beat == 3 {
                if let Some(m) = self
                    .turn
                    .as_ref()
                    .and_then(|t| t.moves.iter().find(|m| m.id == id))
                {
                    position = lerp3(world_of(m.from), world_of(m.to), move_t);
                }
            }
            let color = agent_color(
                agent,
                self.view.color_by,
                self.trapped.contains(&id),
                self.component_of.get(&id).copied(),
            );
            self.agents_buf.extend_from_slice(&[
                position[0],
                position[1],
                position[2],
                pose.rotation[0],
                pose.rotation[1],
                pose.rotation[2],
                pose.rotation[3],
                pose.scale[0],
                pose.scale[1],
                pose.scale[2],
                color[0],
                color[1],
                color[2],
                0.2,
                0.3,
            ]);
            self.shown.push((id, position));
        }
        self.renderer.sync_agents(&self.agents_buf);

        if self.render_opts.show_cavity {
            scene.collect_cavity_world_positions(
                &mut self.cavity_coords_scratch,
                &mut self.cavity_world_scratch,
            );
            self.renderer
                .sync_cavity_markers(&self.cavity_world_scratch, true);
        }

        // Hole boundaries: a suspect-coloured mark on every cavity cell that rims a hole.
        if self.marks_dirty {
            self.marks_dirty = false;
            self.scratch.clear();
            if self.view.holes {
                for &p in self.sim.hole_boundary_cells() {
                    push_sphere(
                        &mut self.scratch,
                        world_of(p),
                        0.3,
                        pal(Slot::Suspect),
                        0.5,
                        0.1,
                    );
                }
            }
            // One hole's cycle in full (the HUD's Holes row cycles through them): its rim cells
            // large and in the accent colour, and the hole's own cells as small ghosts.
            if self.view.holes {
                if let Some(g) = self.hole_focus.and_then(|i| self.sim.hole_groups().get(i)) {
                    for &p in &g.rim {
                        push_sphere(
                            &mut self.scratch,
                            world_of(p),
                            0.46,
                            pal(Slot::Accent),
                            0.4,
                            0.1,
                        );
                    }
                    for &p in g.cells.iter().take(400) {
                        push_sphere(
                            &mut self.scratch,
                            world_of(p),
                            0.2,
                            pal(Slot::Suspect),
                            0.6,
                            0.0,
                        );
                    }
                }
            }
            self.renderer.sync_marks(&self.scratch);
            self.scene_counts[0] = self.scratch.len() / silbot_core::SPHERE_INSTANCE_FLOATS;
        }

        // The 12 neighbour cells of the selection, and of the acting particles while they look.
        self.scratch.clear();
        let mut lookers: Vec<u32> = Vec::new();
        if self.view.local_view {
            if let Some(id) = self.selected {
                lookers.push(id);
            }
        }
        if beat == 1 {
            if let Some(turn) = &self.turn {
                for &id in turn.who.iter().take(4) {
                    if !lookers.contains(&id) {
                        lookers.push(id);
                    }
                }
            }
        }
        for id in &lookers {
            let Some(agent) = scene.agent(*id) else {
                continue;
            };
            if agent.state == AgentState::Solidified {
                continue;
            }
            let Some(view) = scene.sense_agent_neighbors(*id) else {
                continue;
            };
            for n in view {
                let color = if n.occupant.is_some() {
                    pal(Slot::Done)
                } else if n.is_wall {
                    pal(Slot::Wall)
                } else if n.is_cavity {
                    pal(Slot::Accent)
                } else {
                    continue;
                };
                push_sphere(&mut self.scratch, world_of(n.pos), 0.5, color, 0.4, 0.1);
            }
        }
        self.renderer.sync_local_view(&self.scratch);
        self.scene_counts[1] = self.scratch.len() / silbot_core::SPHERE_INSTANCE_FLOATS;

        // Bonds: circuits as tubes (a beeping circuit glows), or the selection's local links.
        self.scratch.clear();
        match scene.communication() {
            CommunicationModel::Circuits if self.view.circuits => {
                pack_circuit_bonds(scene, &self.shown, &mut self.scratch);
            }
            CommunicationModel::Local | CommunicationModel::Circuits => {
                if let Some(id) = self.selected {
                    if let (Some(view), Some(&(_, from))) = (
                        scene.sense_agent_neighbors(id),
                        self.shown.iter().find(|(sid, _)| *sid == id),
                    ) {
                        for n in view {
                            if let Some(other) = n.occupant {
                                if let Some(&(_, to)) =
                                    self.shown.iter().find(|(sid, _)| *sid == other)
                                {
                                    push_tube(&mut self.scratch, from, to, 0.07, pal(Slot::Accent));
                                }
                            }
                        }
                    }
                }
            }
            CommunicationModel::Implicit => {}
        }
        // The tubes so far are the bonds; what follows (S8) is counted apart.
        self.scene_counts[2] = self.scratch.len() / silbot_core::SPHERE_INSTANCE_FLOATS;
        // S8: the pins of the selection's faces; an expanded particle as a capsule.
        if self.view.pins && matches!(scene.communication(), CommunicationModel::Circuits) {
            if let Some(id) = self.selected {
                if let (Some(agent), Some(p)) = (scene.agent(id), self.shown_pos(id)) {
                    pack_pin_dots(scene, id, agent.pos(), p, &mut self.scratch);
                }
            }
        }
        if self.view.capsules && self.shown.len() <= 400 {
            for (_, agent) in scene.active_agent_entries() {
                if agent.state != AgentState::Expanding {
                    continue;
                }
                let (from, to) = (world_of(agent.pos()), world_of(agent.target_pos()));
                // The capsule spans the node it leaves and the one it reserves; the reserved
                // node is a ghost, so the page tells "about to be held" from "held".
                push_tube(&mut self.scratch, from, to, 0.3, pal(Slot::Moving));
                push_sphere(&mut self.scratch, to, 0.55, pal(Slot::Accent), 0.5, 0.0);
            }
        }
        self.renderer.sync_bonds(&self.scratch);
        self.scene_counts[3] =
            self.scratch.len() / silbot_core::SPHERE_INSTANCE_FLOATS - self.scene_counts[2];

        let selected_world = self.selected.and_then(|id| {
            self.shown
                .iter()
                .find(|(sid, _)| *sid == id)
                .map(|&(_, p)| p)
        });
        self.renderer
            .sync_overlays(self.hovered_funnel, selected_world);
        self.renderer.render(&self.camera, self.render_opts);
    }

    fn shown_pos(&self, id: u32) -> Option<[f32; 3]> {
        self.shown
            .iter()
            .find(|(sid, _)| *sid == id)
            .map(|&(_, p)| p)
    }

    fn screen(&self, world: [f32; 3]) -> Option<[f32; 2]> {
        self.camera
            .world_to_screen(world, self.viewport_w, self.viewport_h)
    }

    /// The particle that pushed `id` into its move, and the one `id` pushes ahead.
    fn push_links(&self, id: u32) -> (Option<u32>, Option<u32>) {
        let Some(agent) = self.sim.agent(id) else {
            return (None, None);
        };
        if agent.state != AgentState::Expanding {
            return (None, None);
        }
        let mut behind = None;
        let mut ahead = None;
        for (other, a) in self.sim.active_agent_entries() {
            if other == id || a.state != AgentState::Expanding {
                continue;
            }
            if a.target_pos() == agent.pos() {
                behind = Some(other);
            }
            if a.pos() == agent.target_pos() {
                ahead = Some(other);
            }
        }
        (behind, ahead)
    }

    /// The particles a number or a gizmo can be read on: those no structure node hides from the
    /// camera. Worked out again only when the run, the camera or the cutaway has changed.
    #[allow(clippy::cast_possible_truncation)]
    fn particles_in_sight(&self) -> Vec<u32> {
        if self.shown.len() > 100 {
            return Vec::new();
        }
        let q = |v: f32| (v * 200.0).round() as i32;
        let c = &self.camera;
        let key = SightKey {
            generation: self.generation,
            beat: self.turn.as_ref().map_or(usize::MAX, Turn::beat),
            count: self.shown.len(),
            camera: [
                q(c.theta),
                q(c.phi),
                q(c.radius),
                q(c.target.x),
                q(c.target.y),
                q(c.target.z),
            ],
            clip: self.render_opts.clip_max.map(q),
            mode: self.render_opts.view_mode.key(),
        };
        let mut cache = self.in_sight.borrow_mut();
        if cache.0 != key {
            let eye = c.eye();
            let (inc_outer, inc_inner) = self.include_structure_flags();
            let seen = self
                .shown
                .iter()
                .filter(|&&(_, p)| {
                    let to = Vec3::from_array(p).sub(eye);
                    let dist = to.length();
                    let ray = crate::math::Ray {
                        origin: eye,
                        dir: to.normalize(),
                    };
                    pick_structure_node(
                        ray,
                        self.solid_bounds,
                        &self.solid_nodes,
                        self.render_opts.clip_max,
                        inc_outer,
                        inc_inner,
                    )
                    .is_none_or(|(_, t)| t > dist - 0.3)
                })
                .map(|&(id, _)| id)
                .collect();
            *cache = (key, seen);
        }
        cache.1.clone()
    }

    /// The 2D marks of this frame, projected to CSS pixels (see `SilbotApp::overlay`).
    #[allow(clippy::too_many_lines, clippy::cast_precision_loss)]
    fn build_overlay(&self) -> Vec<f32> {
        let mut out: Vec<f32> = Vec::new();
        let radius_px = |world: [f32; 3], scale: f32| -> f32 {
            (self.camera.pixels_per_unit(world, self.viewport_h)
                * silbot_core::config::SPHERE_RADIUS
                * scale)
                .clamp(5.0, 90.0)
        };
        let ring = |out: &mut Vec<f32>, world: [f32; 3], scale: f32, style: f32, dashed: f32| {
            if let Some([x, y]) = self.screen(world) {
                out.extend_from_slice(&[
                    1.0,
                    x,
                    y,
                    radius_px(world, scale),
                    0.0,
                    style,
                    dashed,
                    0.0,
                    0.0,
                ]);
            }
        };
        let line =
            |out: &mut Vec<f32>, a: [f32; 3], b: [f32; 3], style: f32, dashed: f32, arrow: f32| {
                if let (Some([x1, y1]), Some([x2, y2])) = (self.screen(a), self.screen(b)) {
                    out.extend_from_slice(&[2.0, x1, y1, x2, y2, style, dashed, arrow, 0.0]);
                }
            };
        let label = |out: &mut Vec<f32>, world: [f32; 3], style: f32, value: f32| {
            if let Some([x, y]) = self.screen(world) {
                out.extend_from_slice(&[3.0, x, y, 0.0, 0.0, style, value, 0.0, 0.0]);
            }
        };
        let beat = self.turn.as_ref().map_or(usize::MAX, Turn::beat);
        let in_sight = self.particles_in_sight();

        // Trapped particles: a caution ring.
        if self.view.trapped {
            for &id in self.trapped.iter().take(80) {
                if let Some(p) = self.shown_pos(id) {
                    ring(&mut out, p, 1.25, 3.0, 0.0);
                }
            }
        }

        // The turn: who acts, then where it goes.
        if let Some(turn) = &self.turn {
            for &id in turn.who.iter().take(160) {
                let p = if beat < 3 {
                    turn.before.agent(id).map(|a| world_of(a.pos()))
                } else {
                    self.shown_pos(id)
                };
                if let Some(p) = p {
                    ring(&mut out, p, 1.45, 2.0, 0.0);
                }
            }
            if beat >= 2 {
                for m in turn.moves.iter().take(160) {
                    line(&mut out, world_of(m.from), world_of(m.to), 0.0, 1.0, 1.0);
                }
            }
        }

        // Orientation: a three-arm gizmo in each particle's own frame. A solid arm is a direction
        // the particles share, a dashed one is private to the particle.
        if self.view.gizmos {
            let model = self.sim.orientation();
            let everyone = !matches!(model, OrientationModel::Full) && self.shown.len() <= 100;
            // Arms: local port 0 (its direction), port 1 (the turn that shows its chirality) and
            // port 6 (the side it calls +Z). An arm is solid when what it shows is shared.
            let shared = match model {
                OrientationModel::Full => [true, true, true],
                OrientationModel::Direction => [true, false, true],
                OrientationModel::Chirality => [false, true, false],
                OrientationModel::None => [false, false, false],
            };
            for &(id, p) in &self.shown {
                if self.selected != Some(id) && !(everyone && in_sight.contains(&id)) {
                    continue;
                }
                let Some(agent) = self.sim.agent(id) else {
                    continue;
                };
                let cells = agent.frame.local_neighbors(agent.pos());
                let origin = world_of(agent.pos());
                for (arm, &port) in [0usize, 1, 6].iter().enumerate() {
                    let to = world_of(cells[port]);
                    let dir = Vec3::new(to[0] - origin[0], to[1] - origin[1], to[2] - origin[2])
                        .normalize()
                        .scale(0.95);
                    let tip = [p[0] + dir.x, p[1] + dir.y, p[2] + dir.z];
                    line(
                        &mut out,
                        p,
                        tip,
                        5.0,
                        if shared[arm] { 0.0 } else { 1.0 },
                        0.0,
                    );
                    if self.selected == Some(id) {
                        label(&mut out, tip, 6.0, port as f32);
                    }
                }
            }
        }

        // S8: who contended for a cell in the last tick (the cell in danger style, the winner's line
        // solid, the others dashed), and the moves looked at and not yet made (weak_async).
        if self.view.conflicts {
            for c in self.sim.last_conflicts().iter().take(60) {
                let cell = world_of(c.cell);
                ring(&mut out, cell, 1.0, 4.0, 1.0);
                for &id in &c.contenders {
                    if let Some(p) = self.shown_pos(id) {
                        let won = c.winner == Some(id);
                        line(&mut out, p, cell, 4.0, if won { 0.0 } else { 1.0 }, 1.0);
                    }
                }
            }
            for id in self.sim.weak_pending_ids().into_iter().take(80) {
                if let Some(p) = self.shown_pos(id) {
                    ring(&mut out, p, 1.35, 2.0, 1.0);
                }
            }
        }
        // S8: the bonds the selection's pending move would break.
        if self.view.bond_preview {
            if let Some((id, p)) = self.selected.and_then(|i| Some((i, self.shown_pos(i)?))) {
                if let Some(to) = self.sim.pending_move(id) {
                    for other in self.sim.bonds_broken_by_move(id, to) {
                        if let Some(q) = self.shown_pos(other) {
                            line(&mut out, p, q, 4.0, 1.0, 0.0);
                            ring(&mut out, q, 1.1, 4.0, 1.0);
                        }
                    }
                }
            }
        }

        // The selection: its ring, and the push chain it is part of.
        if let Some(id) = self.selected {
            if let Some(p) = self.shown_pos(id) {
                ring(&mut out, p, 1.2, 0.0, 0.0);
                let mut cursor = id;
                for _ in 0..24 {
                    let (_, ahead) = self.push_links(cursor);
                    let (Some(next), Some(a)) = (ahead, self.shown_pos(cursor)) else {
                        break;
                    };
                    let Some(b) = self.shown_pos(next) else { break };
                    line(&mut out, a, b, 5.0, 1.0, 1.0);
                    cursor = next;
                }
                if let Some(agent) = self.sim.agent(id) {
                    if agent.state == AgentState::Expanding {
                        line(
                            &mut out,
                            world_of(agent.pos()),
                            world_of(agent.target_pos()),
                            0.0,
                            1.0,
                            1.0,
                        );
                    }
                }
            } else if let Some(agent) = self.sim.agent(id) {
                // Solidified: no longer in the active list, but still the selection.
                ring(&mut out, world_of(agent.pos()), 1.2, 0.0, 1.0);
            }
        }
        if let Some(id) = self.hovered_agent {
            if self.selected != Some(id) {
                if let Some(p) = self.shown_pos(id) {
                    ring(&mut out, p, 1.2, 1.0, 0.0);
                }
            }
        }

        // Particle numbers, while there are few enough to read, on the particles in sight.
        if self.view.labels && self.shown.len() <= 60 {
            for &(id, p) in &self.shown {
                if in_sight.contains(&id) {
                    label(&mut out, p, 5.0, id as f32);
                }
            }
        }
        out
    }

    #[allow(clippy::too_many_lines)]
    fn inspect(&self) -> Value {
        let Some(id) = self.selected else {
            return Value::Null;
        };
        let Some(info) = self.sim.inspect_agent(id) else {
            return Value::Null;
        };
        let Some(agent) = self.sim.agent(id) else {
            return Value::Null;
        };
        let trapped = self.trapped.contains(&id) || (agent.is_idle() && self.sim.check_trapped(id));
        let (behind, ahead) = self.push_links(id);
        let why = explain_agent(&self.sim, id, trapped, behind, ahead);
        let state_key = match info.state {
            AgentState::Solidified => "solid",
            AgentState::Expanding | AgentState::Contracting => "moving",
            AgentState::Contracted if trapped => "held",
            AgentState::Contracted => "idle",
        };
        let mut neighbors = Vec::new();
        let (mut free, mut held, mut wall, mut outside) = (0, 0, 0, 0);
        if let Some(view) = self.sim.sense_agent_neighbors(id) {
            for n in view {
                let kind = if n.occupant.is_some() {
                    held += 1;
                    "particle"
                } else if n.is_wall {
                    wall += 1;
                    "wall"
                } else if n.is_cavity {
                    free += 1;
                    "free"
                } else {
                    outside += 1;
                    "outside"
                };
                neighbors.push(json!({
                    "local": n.local_port,
                    "global": n.global_port,
                    "pos": [n.pos.x, n.pos.y, n.pos.z],
                    "kind": kind,
                    "occupant": n.occupant,
                    "msg": n.received_msg,
                    "hole": self.sim.is_hole_boundary(n.pos),
                }));
            }
        }
        let moving = matches!(info.state, AgentState::Expanding);
        let target_port = if moving {
            silbot_core::hcp_port_between(info.pos, info.target)
                .map(|g| agent.frame.global_to_local_port(g))
        } else {
            None
        };
        let circuits: Vec<u32> = self
            .sim
            .last_circuits()
            .iter()
            .filter(|c| c.member_agents.contains(&id))
            .map(|c| c.id)
            .collect();
        let memory = self.sim.memory();
        json!({
            "id": id,
            "state": info.state.as_str(),
            "state_key": state_key,
            "state_label": state_label(info.state),
            "channel": CHANNEL_LIGHT[usize::from(agent.color_idx) % CHANNEL_LIGHT.len()] + 1,
            "pos": [info.pos.x, info.pos.y, info.pos.z],
            "world": world_of(info.pos),
            "hole_boundary": self.sim.is_hole_boundary(info.pos),
            "pending": self.sim.pending_move(id).map(|to| json!({ "cell": [to.x, to.y, to.z], "breaks": self.sim.bonds_broken_by_move(id, to) })),
            "pins": self.sim.pin_dots(id).iter().fold([0u32; 3], |mut a, d| { a[0] += 1; a[1] += u32::from(d.bonded); a[2] += u32::from(d.beeped); a }),
            "neighbors": neighbors,
            "counts": { "free": free, "particle": held, "wall": wall, "outside": outside },
            "orientation": self.sim.orientation(),
            "orientation_note": orientation_note(self.sim.orientation()),
            "frame": { "yaw": info.frame.yaw, "chirality": info.frame.chirality, "z_sign": info.frame.z_sign },
            "memory": memory,
            "memory_note": memory_note(memory),
            "memory_bits": memory.bit_limit(),
            "mem_state": info.mem_state,
            "last_pos": info.last_pos.map(|p| [p.x, p.y, p.z]),
            "pref": [info.pref_dir_x, info.pref_dir_z],
            "communication": self.sim.communication(),
            "communication_note": communication_note(self.sim.communication()),
            "received_beeps": info.received_beeps,
            "circuits": circuits,
            "component": self.component_of.get(&id).map(|c| c + 1),
            "trapped": trapped,
            "target": if moving { Some([info.target.x, info.target.y, info.target.z]) } else { None },
            "target_port": target_port,
            "progress": info.progress,
            "can_move_further": info.can_move_further,
            "pushed_by": behind,
            "pushes": ahead,
            "next": why.as_ref().map(|w| w.next),
            "why": why.as_ref().map(|w| w.text.clone()),
            "why_head": why.as_ref().map(|w| w.head),
        })
    }

    #[allow(clippy::cast_precision_loss)]
    fn stats(&self) -> Value {
        let initial = self.sim.initial_cavity_cells();
        let remaining = self.sim.remaining_cavity_cells();
        let fill = if initial > 0 {
            (initial.saturating_sub(remaining)) as f64 / initial as f64
        } else {
            1.0
        };
        let (mut idle, mut moving) = (0usize, 0usize);
        for a in self.sim.active_agents() {
            if a.is_idle() {
                idle += 1;
            } else {
                moving += 1;
            }
        }
        let playback = match self.playback {
            Playback::Rate(r) => json!(r),
            Playback::PerTurn(s) => json!(format!("turn:{s}")),
        };
        json!({
            "state": self.state_name(),
            "playing": self.playing,
            "ended": self.ended,
            "end_reason": self.end_reason(),
            "dirty": self.dirty,
            "pristine": self.pristine(),
            "discrete": is_discrete(&self.sim),
            "playback": playback,
            "time": self.sim.sim_time(),
            "fill": fill,
            "active_agents": self.sim.active_agent_count(),
            "idle": idle,
            "moving": moving,
            "trapped": self.trapped.len(),
            "solidified_count": self.sim.solidified_count(),
            "remaining_cavity": remaining,
            "initial_cavity": initial,
            "structure_nodes": self.solid_nodes.len(),
            "funnels": self.sim.funnels().len(),
            "is_auto_filling": self.sim.is_auto_filling(),
            "view_mode": self.render_opts.view_mode.key(),
            "color_by": self.view.color_by.key(),
            "preset": self.preset.key(),
            "selected": self.selected,
            "components": self.component_of.values().copied().max().map_or(0, |c| c + 1),
            "circuits": self.sim.last_circuits().len(),
            "beeping_circuits": self.sim.last_circuits().iter().filter(|c| c.beeped).count(),
            "holes": self.sim.hole_groups().iter().map(|g| json!({ "cells": g.cells.len(), "rim": g.rim.len() })).collect::<Vec<_>>(),
            "hole_focus": self.hole_focus,
            "conflicts": self.sim.last_conflicts().len(),
            "pending_looks": self.sim.weak_pending_ids().len(),
            "telemetry": self.sim.telemetry(),
            "turn": self.turn.is_some(),
            "frames": self.frame_count,
            "scene": { "particles": self.shown.len(), "hole_marks": self.scene_counts[0], "local_view": self.scene_counts[1], "bonds": self.scene_counts[2], "pins_and_capsules": self.scene_counts[3] },
            "last_frame_ms": self.last_frame_ms,
        })
    }
}

fn state_label(state: AgentState) -> &'static str {
    match state {
        AgentState::Contracted => "idle",
        AgentState::Expanding => "expanding",
        AgentState::Contracting => "contracting",
        AgentState::Solidified => "solidified",
    }
}

/// Connected components of the particle contact graph: each active particle's component index,
/// numbered in creation order. An expanding particle touches through both of its cells.
fn label_components(sim: &Simulator) -> HashMap<u32, usize> {
    let mut at: HashMap<GridPos, u32> = HashMap::new();
    for (id, a) in sim.active_agent_entries() {
        at.insert(a.pos(), id);
        if a.state == AgentState::Expanding {
            at.entry(a.target_pos()).or_insert(id);
        }
    }
    let mut component: HashMap<u32, usize> = HashMap::new();
    let mut next = 0usize;
    let mut stack: Vec<u32> = Vec::new();
    for (start, _) in sim.active_agent_entries() {
        if component.contains_key(&start) {
            continue;
        }
        component.insert(start, next);
        stack.push(start);
        while let Some(u) = stack.pop() {
            let Some(a) = sim.agent(u) else { continue };
            let mut cells = vec![a.pos()];
            if a.state == AgentState::Expanding {
                cells.push(a.target_pos());
            }
            for c in cells {
                for n in hcp_neighbors(c) {
                    if let Some(&v) = at.get(&n) {
                        if v != u && !component.contains_key(&v) {
                            component.insert(v, next);
                            stack.push(v);
                        }
                    }
                }
            }
        }
        next += 1;
    }
    component
}

/// The pins of one particle's faces as small dots on the faces: a bonded pin is solid, one that
/// carried a beep is lit, a free one is faint. The pins of an edge sit side by side across the face.
fn pack_pin_dots(sim: &Simulator, id: u32, cell: GridPos, at: [f32; 3], out: &mut Vec<f32>) {
    let origin = world_of(cell);
    let ports = silbot_core::hcp_neighbors(cell);
    let n = f32::from(sim.pins_per_edge());
    for d in sim.pin_dots(id) {
        let to = world_of(ports[usize::from(d.port)]);
        let dir = Vec3::new(to[0] - origin[0], to[1] - origin[1], to[2] - origin[2]).normalize();
        // A direction across the face, to spread the pins of the edge.
        let up = if dir.y.abs() > 0.9 {
            Vec3::new(1.0, 0.0, 0.0)
        } else {
            Vec3::new(0.0, 1.0, 0.0)
        };
        let side = dir.cross(up).normalize();
        let off = (f32::from(d.pin) - (n - 1.0) * 0.5) * 0.16;
        let p = [
            at[0] + dir.x * 0.5 + side.x * off,
            at[1] + dir.y * 0.5 + side.y * off,
            at[2] + dir.z * 0.5 + side.z * off,
        ];
        let (slot, size) = if d.beeped {
            (Slot::Accent, 0.34)
        } else if d.bonded {
            (Slot::Done, 0.26)
        } else {
            (Slot::Wall, 0.16)
        };
        push_sphere(out, p, size, pal(slot), 0.4, 0.1);
    }
}

/// Circuits as tubes along the bonded pin edges the core reports (`CircuitSummary::bonds`): a
/// tube joins two particles only where a pin of one is wired to the matching pin of the other.
/// Particles that merely share a circuit through a partition set are not joined. A circuit that
/// carried a beep glows. Several pins between one pair are drawn side by side.
fn pack_circuit_bonds(sim: &Simulator, shown: &[(u32, [f32; 3])], out: &mut Vec<f32>) {
    let circuits = sim.last_circuits();
    if circuits.is_empty() || shown.len() > 1200 {
        return;
    }
    let pos_of: HashMap<u32, [f32; 3]> = shown.iter().copied().collect();
    // Per pair of particles: the circuits (by index) that bond them, one entry per pin.
    let mut by_pair: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
    for (i, circuit) in circuits.iter().enumerate() {
        for bond in &circuit.bonds {
            by_pair.entry((bond.from, bond.to)).or_default().push(i);
        }
    }
    for ((a, b), pins) in by_pair {
        let (Some(&from), Some(&to)) = (pos_of.get(&a), pos_of.get(&b)) else {
            continue;
        };
        let count = pins.len();
        let side = side_axis(from, to);
        for (n, &i) in pins.iter().enumerate() {
            let circuit = &circuits[i];
            let glow = if circuit.beeped { 1.0 } else { 0.0 };
            #[allow(clippy::cast_precision_loss)]
            let shift = (n as f32 - (count as f32 - 1.0) / 2.0) * 0.1;
            let (radius, f, t) = if count == 1 {
                (0.11, from, to)
            } else {
                (
                    0.05,
                    [
                        from[0] + side[0] * shift,
                        from[1] + side[1] * shift,
                        from[2] + side[2] * shift,
                    ],
                    [
                        to[0] + side[0] * shift,
                        to[1] + side[1] * shift,
                        to[2] + side[2] * shift,
                    ],
                )
            };
            push_tube(
                out,
                f,
                t,
                radius,
                tint(Slot::light(circuit.id as usize), 1.0, glow),
            );
        }
    }
}

/// A unit vector across the bond `from`→`to`, to lay parallel tubes side by side.
fn side_axis(from: [f32; 3], to: [f32; 3]) -> [f32; 3] {
    let d = [to[0] - from[0], to[1] - from[1], to[2] - from[2]];
    // Cross with the vertical axis, or with +X when the bond itself is nearly vertical.
    let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let helper = if d[1].abs() > 0.9 * length {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let c = [
        d[1] * helper[2] - d[2] * helper[1],
        d[2] * helper[0] - d[0] * helper[2],
        d[0] * helper[1] - d[1] * helper[0],
    ];
    let len = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
    if len < 1e-6 {
        [1.0, 0.0, 0.0]
    } else {
        [c[0] / len, c[1] / len, c[2] / len]
    }
}

/// Interactive WASM app handle exposed to the page as `window.silbot.app`.
#[wasm_bindgen]
pub struct SilbotApp {
    state: Rc<RefCell<AppState>>,
    _listeners: Vec<Box<dyn std::any::Any>>,
}

#[wasm_bindgen]
impl SilbotApp {
    /// Advances the run by the wall-clock time since the last call, and draws. Returns what
    /// changed, as bits: 1 selection, 2 log lines, 4 hover, 8 caption, 16 run state, 32 ended.
    pub fn frame(&self, ts_ms: f64) -> u32 {
        let mut s = self.state.borrow_mut();
        s.tick(ts_ms);
        std::mem::take(&mut s.events)
    }

    /// Draws the current state now (before reading the canvas back for an image).
    pub fn render(&self) {
        self.state.borrow_mut().render_frame();
    }

    pub fn resize(&self) {
        let mut s = self.state.borrow_mut();
        s.resize();
        s.render_frame();
    }

    /// The space the page's panels take at each edge, in CSS pixels: the picture is centred in
    /// what they leave free.
    pub fn set_insets(&self, top: f32, right: f32, bottom: f32, left: f32) {
        let mut s = self.state.borrow_mut();
        let (w, h) = (s.viewport_w.max(1.0), s.viewport_h.max(1.0));
        s.insets = [top, right, bottom, left];
        s.camera.center_ndc = [
            ((left - right) / w).clamp(-0.6, 0.6),
            ((bottom - top) / h).clamp(-0.6, 0.6),
        ];
    }

    /// The scene's colours, from the page's design tokens: `rgb` per palette slot in `[0, 1]`.
    pub fn set_palette(&self, rgb: &[f32], animate: bool) {
        let mut s = self.state.borrow_mut();
        s.renderer.set_palette(rgb, animate);
        s.render_frame();
    }

    /// The palette in use, as `#rrggbb` per slot (JSON array), for the page checks.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn palette_json(&self) -> String {
        let s = self.state.borrow();
        let hex: Vec<String> = s
            .renderer
            .palette_target()
            .chunks(3)
            .take(PALETTE_SLOTS)
            .map(|c| {
                let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
                format!("#{:02x}{:02x}{:02x}", b(c[0]), b(c[1]), b(c[2]))
            })
            .collect();
        json!(hex).to_string()
    }

    /// Embed mode: the wheel scrolls the host page (Ctrl + wheel zooms), and clicks place no funnel.
    pub fn set_embed(&self, on: bool) {
        self.state.borrow_mut().embed = on;
    }

    // ── Transport ───────────────────────────────────────────────────────────

    /// Plays or pauses; returns whether it now plays. Play places the default funnel when there is
    /// none, starts the fill, and starts a new run after one has ended.
    pub fn play(&self, on: bool) -> bool {
        let mut s = self.state.borrow_mut();
        s.set_playing(on);
        s.playing
    }

    /// `unit` is `tick` (one tick; one round of a discrete scheduler, shown as beats) or `second`
    /// (twenty ticks at once). The run stays paused.
    pub fn step(&self, unit: &str, count: u32) {
        let mut s = self.state.borrow_mut();
        let count = count.clamp(1, 2000);
        if unit == "second" {
            s.step_ticks(count * 20, false);
        } else {
            s.step_ticks(count, count == 1);
        }
    }

    /// Advances the core directly, with no drawing between updates (for checks and benchmarks).
    pub fn advance(&self, steps: u32, dt: f64) {
        let mut s = self.state.borrow_mut();
        s.end_turn();
        for _ in 0..steps {
            let _ = s.sim_update(dt);
        }
        s.events |= EV_RUN;
        s.render_frame();
    }

    /// A new run with the current settings, keeping the funnels in place.
    pub fn reset(&self) -> Result<(), JsError> {
        self.state
            .borrow_mut()
            .rebuild(true)
            .map_err(|e| JsError::new(&e))
    }

    /// Playback speed: a number (simulated seconds per second) or `turn:<seconds>` (four beats per
    /// round of a discrete scheduler).
    pub fn set_speed(&self, value: &str) {
        let mut s = self.state.borrow_mut();
        s.playback = match value.strip_prefix("turn:") {
            Some(seconds) => {
                Playback::PerTurn(seconds.parse::<f64>().unwrap_or(1.0).clamp(0.05, 20.0))
            }
            None => Playback::Rate(value.parse::<f64>().unwrap_or(1.0).clamp(0.05, 200.0)),
        };
        if matches!(s.playback, Playback::Rate(_)) && s.playing {
            s.end_turn();
        }
    }

    // ── Settings ────────────────────────────────────────────────────────────

    /// One setting changed (`web/settings.js`): `key` and its value as JSON. Returns `live` (applied
    /// to the running simulation), `rebuilt` (a new run was built) or `dirty` (the run continues
    /// with the old value until Reset).
    pub fn on_setting(&self, key: &str, json_value: &str) -> Result<String, JsError> {
        let value: Value = serde_json::from_str(json_value)?;
        let mut s = self.state.borrow_mut();
        let previous = s.settings.insert(key.to_owned(), value.clone());
        if previous.as_ref() == Some(&value) {
            return Ok("live".to_owned());
        }
        if let Err(e) = build_config(&s.settings) {
            match previous {
                Some(p) => s.settings.insert(key.to_owned(), p),
                None => s.settings.remove(key),
            };
            return Err(JsError::new(&e));
        }
        match key {
            "spawn_interval" => {
                let v = value.as_f64().unwrap_or(0.3).clamp(0.01, 10.0);
                s.sim.set_spawn_interval(v);
                s.cfg.spawn_interval = v;
                Ok("live".to_owned())
            }
            "agent_speed" => {
                let v = value.as_f64().unwrap_or(1.2).clamp(0.05, 20.0);
                s.sim.set_agent_speed(v);
                s.cfg.agent_speed = v;
                Ok("live".to_owned())
            }
            "preset" => {
                s.rebuild(false).map_err(|e| JsError::new(&e))?;
                Ok("rebuilt".to_owned())
            }
            _ if s.pristine() => {
                s.rebuild(true).map_err(|e| JsError::new(&e))?;
                Ok("rebuilt".to_owned())
            }
            _ => {
                s.dirty = true;
                s.events |= EV_RUN;
                Ok("dirty".to_owned())
            }
        }
    }

    /// Every setting at once (a link, Defaults): `json` is an object by key. Builds a new run with
    /// the preset's own funnels.
    pub fn apply_settings(&self, json: &str) -> Result<(), JsError> {
        let value: Value = serde_json::from_str(json)?;
        let Value::Object(map) = value else {
            return Err(JsError::new("settings must be an object"));
        };
        let mut s = self.state.borrow_mut();
        let previous = s.settings.clone();
        for (k, v) in map {
            s.settings.insert(k, v);
        }
        if let Err(e) = s.rebuild(false) {
            s.settings = previous;
            return Err(JsError::new(&e));
        }
        Ok(())
    }

    /// The configuration the running simulation was built from: the fields of the core's
    /// `SimConfig`, with `preset`, `funnels` and `auto_fill`. `silbot-cli run` takes it as it is.
    #[must_use]
    pub fn config_json(&self) -> String {
        let s = self.state.borrow();
        let mut v = serde_json::to_value(&s.cfg).unwrap_or(Value::Null);
        if let Value::Object(m) = &mut v {
            if m.get("cavity_cells").is_some_and(Value::is_null) {
                m.remove("cavity_cells");
            }
            m.insert("preset".to_owned(), json!(s.preset.key()));
            m.insert(
                "funnels".to_owned(),
                json!(s
                    .sim
                    .funnels()
                    .iter()
                    .map(|f| [f.x, f.y, f.z])
                    .collect::<Vec<_>>()),
            );
            // A run not yet started fills as soon as Play is pressed: the configuration says so.
            m.insert(
                "auto_fill".to_owned(),
                json!(s.sim.is_auto_filling() || s.pristine()),
            );
        }
        v.to_string()
    }

    // ── Funnels and injection ───────────────────────────────────────────────

    /// Turns automatic injection on or off; returns whether it is now on.
    pub fn set_autofill(&self, on: bool) -> bool {
        let mut s = self.state.borrow_mut();
        if s.sim.funnels().is_empty() {
            return false;
        }
        if s.sim.is_auto_filling() != on {
            s.sim.toggle_auto_fill(on);
            s.log(if on {
                "Auto-fill started. Injecting particles..."
            } else {
                "Auto-fill stopped."
            });
            s.events |= EV_RUN;
        }
        on
    }

    /// Injects one particle at every funnel.
    pub fn inject(&self) {
        let mut s = self.state.borrow_mut();
        if s.sim.funnels().is_empty() {
            return;
        }
        s.sim.inject_all_funnels();
        s.generation += 1;
        s.collect_logs();
        s.events |= EV_RUN;
        s.render_frame();
    }

    /// Funnels now placed, as `[[x, y, z], …]`.
    #[must_use]
    pub fn funnels_json(&self) -> String {
        let s = self.state.borrow();
        json!(s
            .sim
            .funnels()
            .iter()
            .map(|f| [f.x, f.y, f.z])
            .collect::<Vec<_>>())
        .to_string()
    }

    /// Replaces the funnels with `[[x, y, z], …]`.
    pub fn set_funnels(&self, json: &str) -> Result<(), JsError> {
        let list: Vec<[i32; 3]> = serde_json::from_str(json)?;
        let mut s = self.state.borrow_mut();
        s.sim.clear_funnels();
        for [x, y, z] in list.into_iter().take(32) {
            s.sim.place_funnel_at_node(GridPos::new(x, y, z));
        }
        s.generation += 1;
        s.collect_logs();
        s.events |= EV_RUN;
        s.render_frame();
        Ok(())
    }

    /// PR #2 controls: `clear_funnels` (remove them), `remove_funnels` (remove them and stop the
    /// fill, as at completion), `force_solidify` (queue every active particle, bottom-up).
    /// Returns how many funnels or particles it touched.
    pub fn action(&self, name: &str) -> u32 {
        let mut s = self.state.borrow_mut();
        #[allow(clippy::cast_possible_truncation)]
        let n = match name {
            "clear_funnels" => {
                let n = s.sim.funnels().len();
                s.sim.clear_funnels();
                n as u32
            }
            "remove_funnels" => s.sim.remove_funnels() as u32,
            "force_solidify" => s.sim.force_solidify_all() as u32,
            _ => 0,
        };
        s.generation += 1;
        s.collect_logs();
        s.events |= EV_RUN;
        s.render_frame();
        n
    }

    // ── View ────────────────────────────────────────────────────────────────

    /// One view option changed (`web/settings.js`, the View panel): never restarts the run.
    pub fn set_view(&self, key: &str, json_value: &str) -> Result<(), JsError> {
        let value: Value = serde_json::from_str(json_value)?;
        let mut s = self.state.borrow_mut();
        let flag = value.as_bool().unwrap_or(false);
        #[allow(clippy::cast_possible_truncation)]
        let pct = value.as_f64().map_or(100.0, |v| v.clamp(0.0, 100.0)) as f32;
        match key {
            "structure" => {
                s.render_opts.view_mode =
                    StructureViewMode::from_key(value.as_str().unwrap_or("full"));
            }
            "cavity_markers" => s.render_opts.show_cavity = flag,
            "slice_x" => s.slice_pct[0] = pct,
            "slice_y" => s.slice_pct[1] = pct,
            "slice_z" => s.slice_pct[2] = pct,
            "color_by" => s.view.color_by = ColorBy::from_key(value.as_str().unwrap_or("state")),
            "gizmos" => s.view.gizmos = flag,
            "circuits" => s.view.circuits = flag,
            "holes" => s.view.holes = flag,
            "local_view" => s.view.local_view = flag,
            "labels" => s.view.labels = flag,
            "trapped" => s.view.trapped = flag,
            "conflicts" => s.view.conflicts = flag,
            "bond_preview" => s.view.bond_preview = flag,
            "pins" => s.view.pins = flag,
            "capsules" => s.view.capsules = flag,
            _ => return Err(JsError::new(&format!("unknown view option {key}"))),
        }
        s.update_clip_bounds();
        s.marks_dirty = true;
        s.derived_generation = 0;
        s.render_frame();
        Ok(())
    }

    /// `iso`, `top`, `front` or `side`: looks at the block from there, fitted to the free view.
    pub fn camera_preset(&self, name: &str) {
        let mut s = self.state.borrow_mut();
        let preset = match name {
            "top" => CameraPreset::Top,
            "front" => CameraPreset::Front,
            "side" => CameraPreset::Side,
            _ => CameraPreset::Iso,
        };
        let block = s.sim.block();
        s.camera.apply_preset(block, preset);
        s.fit_camera();
        s.render_frame();
    }

    /// Looks at the block from direction `(x, y, z)` (the view cube's faces), fitted to the free view.
    pub fn look_from(&self, x: f32, y: f32, z: f32) {
        let mut s = self.state.borrow_mut();
        s.camera.look_from(Vec3::new(x, y, z));
        s.fit_camera();
        s.render_frame();
    }

    /// Multiplies the camera distance (`< 1` zooms in).
    pub fn zoom_by(&self, factor: f32) {
        let mut s = self.state.borrow_mut();
        s.camera.zoom_ratio(factor);
        s.render_frame();
    }

    /// `[theta, phi, radius, target x, y, z]`.
    #[must_use]
    pub fn camera(&self) -> Box<[f32]> {
        let s = self.state.borrow();
        let c = &s.camera;
        Box::new([c.theta, c.phi, c.radius, c.target.x, c.target.y, c.target.z])
    }

    /// Restores a camera read with `camera`.
    pub fn set_camera(&self, v: &[f32]) {
        if v.len() < 6 || v.iter().any(|x| !x.is_finite()) {
            return;
        }
        let mut s = self.state.borrow_mut();
        s.camera.theta = v[0];
        s.camera.phi = v[1].clamp(0.02, std::f32::consts::PI - 0.02);
        s.camera.radius = v[2].clamp(3.0, 200.0);
        s.camera.target = Vec3::new(v[3], v[4], v[5]);
        s.render_frame();
    }

    // ── Selection and inspection ────────────────────────────────────────────

    /// Moves the hole whose cycle is drawn in full to the next one (none, hole 1, hole 2, ... none).
    /// Returns its index, or -1 when no hole is focused. A shape without a hole stays at -1.
    pub fn cycle_hole(&self) -> i32 {
        let mut s = self.state.borrow_mut();
        let count = s.sim.hole_groups().len();
        s.hole_focus = match s.hole_focus {
            None if count > 0 => Some(0),
            Some(i) if i + 1 < count => Some(i + 1),
            _ => None,
        };
        s.marks_dirty = true;
        s.render_frame();
        s.hole_focus
            .and_then(|i| i32::try_from(i).ok())
            .unwrap_or(-1)
    }

    /// Selects particle `id`; a negative id clears the selection.
    pub fn select(&self, id: i32) {
        let mut s = self.state.borrow_mut();
        let next = u32::try_from(id).ok().filter(|&i| s.sim.agent(i).is_some());
        if s.selected != next {
            s.selected = next;
            s.events |= EV_SELECTION;
        }
        s.render_frame();
    }

    /// The selected particle's id, or -1.
    #[must_use]
    pub fn selected(&self) -> i32 {
        self.state
            .borrow()
            .selected
            .and_then(|id| i32::try_from(id).ok())
            .unwrap_or(-1)
    }

    /// Turns the camera to look at the selected particle.
    pub fn center_on_selected(&self) {
        let mut s = self.state.borrow_mut();
        let Some(p) = s
            .selected
            .and_then(|id| s.sim.agent(id))
            .map(|a| world_of(a.pos()))
        else {
            return;
        };
        s.camera.target = Vec3::from_array(p);
        s.render_frame();
    }

    /// Everything the inspector shows about the selection, or `null`.
    #[must_use]
    pub fn inspect_json(&self) -> String {
        self.state.borrow().inspect().to_string()
    }

    /// Ids of the active particles, in creation order.
    #[must_use]
    pub fn agent_ids(&self) -> Box<[u32]> {
        let s = self.state.borrow();
        s.sim.active_agent_entries().map(|(id, _)| id).collect()
    }

    /// Where particle `id` is on screen, `[x, y]` in CSS pixels, or empty when it is not in view.
    #[must_use]
    pub fn agent_screen(&self, id: u32) -> Box<[f32]> {
        let s = self.state.borrow();
        s.sim
            .agent(id)
            .and_then(|a| s.screen(a.render_pose().position))
            .map_or_else(|| Box::new([]) as Box<[f32]>, |p| Box::new(p))
    }

    /// A clickable top-rim node clear of the page's panels, `[x, y]` in CSS pixels, or empty.
    #[must_use]
    pub fn find_clickable_top_node_screen(&self) -> Box<[f32]> {
        let s = self.state.borrow();
        let (inc_outer, inc_inner) = s.include_structure_flags();
        for node in &s.solid_nodes {
            if !node.is_top_clickable || node.pos.y < s.sim.block().height - 1 {
                continue;
            }
            let Some([sx, sy]) = s.screen(node.world) else {
                continue;
            };
            if sx <= 330.0 || sx >= s.viewport_w - 270.0 || sy <= 90.0 || sy >= s.viewport_h - 110.0
            {
                continue;
            }
            let Some(ray) = s.camera.screen_ray(sx, sy, s.viewport_w, s.viewport_h) else {
                continue;
            };
            if let Some((hit, _)) = pick_structure_node(
                ray,
                s.solid_bounds,
                &s.solid_nodes,
                s.render_opts.clip_max,
                inc_outer,
                inc_inner,
            ) {
                let h = s.solid_nodes[hit];
                if h.is_top_clickable && h.pos == node.pos {
                    return Box::new([sx, sy]);
                }
            }
        }
        Box::new([])
    }

    // ── What the page draws from ────────────────────────────────────────────

    /// The run's numbers and state, for the HUD, the legend and the test handle.
    #[must_use]
    pub fn stats_json(&self) -> String {
        self.state.borrow().stats().to_string()
    }

    /// The 2D marks of this frame, nine floats each, in CSS pixels:
    /// `[kind, x, y, x2 | radius, y2, style, dashed | value, arrow, 0]` with kind 1 a ring
    /// (radius in the fourth slot), 2 a line, 3 a label (its number in the seventh slot).
    /// Styles: 0 selection, 1 hover, 2 acting, 3 caution, 4 danger, 5 neutral, 6 port number.
    #[must_use]
    pub fn overlay(&self) -> Box<[f32]> {
        let s = self.state.borrow();
        let marks = s.build_overlay();
        debug_assert_eq!(marks.len() % MARK_FLOATS, 0);
        marks.into_boxed_slice()
    }

    /// The turn caption: `{ head, beats: [who, look, decide, move], beat }`, or `null` when no
    /// turn is on screen.
    #[must_use]
    pub fn caption_json(&self) -> String {
        let s = self.state.borrow();
        s.turn.as_ref().map_or_else(
            || "null".to_owned(),
            |t| json!({ "head": t.head, "beats": t.beats, "beat": t.beat() }).to_string(),
        )
    }

    /// The hover label: `{ text, x, y }` or `null`.
    #[must_use]
    pub fn hover_json(&self) -> String {
        let s = self.state.borrow();
        s.hover.as_ref().map_or_else(
            || "null".to_owned(),
            |(text, x, y)| json!({ "text": text, "x": x, "y": y }).to_string(),
        )
    }

    /// Log lines since the last call, as a JSON array.
    #[must_use]
    pub fn take_logs(&self) -> String {
        let mut s = self.state.borrow_mut();
        json!(std::mem::take(&mut s.logs)).to_string()
    }
}

fn default_settings() -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("preset".to_owned(), json!("default"));
    m
}

/// Mounts the simulator on `canvas` (`#canvas`); the page drives it from its animation loop.
#[allow(clippy::too_many_lines)]
pub fn mount_app(canvas: HtmlCanvasElement, seed_opt: Option<u32>) -> Result<SilbotApp, JsValue> {
    let window = web_sys::window().ok_or("no global window")?;

    let seed = seed_opt.unwrap_or(42).max(1);
    let mut settings = default_settings();
    settings.insert("seed".to_owned(), json!(seed));
    let (cfg, preset) = build_config(&settings).map_err(|e| JsValue::from_str(&e))?;
    let sim = Simulator::new(&cfg);
    let solid_nodes = sim.build_structure();
    let solid_bounds = Aabb::from_nodes(&solid_nodes);
    let (outer_shell, inner_rim) = pack_structure(&solid_nodes);
    let renderer =
        WebGlRenderer::new(&canvas, &outer_shell, &inner_rim).map_err(|e| JsValue::from_str(&e))?;
    let camera = OrbitCamera::for_block(sim.block(), 16.0 / 10.0);

    let mut initial = AppState {
        window: window.clone(),
        canvas: canvas.clone(),
        settings,
        cfg,
        preset,
        dirty: false,
        sim,
        solid_nodes,
        solid_bounds,
        camera,
        renderer,
        render_opts: RenderOptions {
            view_mode: StructureViewMode::Full,
            show_cavity: false,
            clip_max: [1000.0, 1000.0, 1000.0],
        },
        view: ViewOptions {
            color_by: ColorBy::State,
            gizmos: true,
            circuits: true,
            holes: true,
            local_view: true,
            labels: true,
            trapped: true,
            conflicts: true,
            bond_preview: true,
            pins: true,
            capsules: true,
        },
        slice_pct: [100.0, 100.0, 100.0],
        agents_buf: Vec::with_capacity(4096),
        scratch: Vec::with_capacity(1024),
        cavity_coords_scratch: Vec::new(),
        cavity_world_scratch: Vec::new(),
        shown: Vec::with_capacity(256),
        generation: 1,
        derived_generation: 0,
        marks_dirty: true,
        hole_focus: None,
        trapped: HashSet::new(),
        component_of: HashMap::new(),
        playing: false,
        playback: Playback::Rate(1.0),
        rate_accum: 0.0,
        turn: None,
        seq_cursor: 0,
        ended: false,
        embed: false,
        pointers: Vec::with_capacity(4),
        hovered_funnel: None,
        hovered_agent: None,
        hover: None,
        selected: None,
        logs: Vec::new(),
        events: 0,
        viewport_w: 1280.0,
        viewport_h: 800.0,
        insets: [0.0; 4],
        in_sight: RefCell::new((SightKey::default(), Vec::new())),
        last_ts: None,
        frame_count: 0,
        last_frame_ms: 0.0,
        scene_counts: [0; 4],
    };

    initial.resize();
    initial.update_clip_bounds();
    initial.log("Ready. Click a rim node on top to place a funnel, or press Play.");
    initial.render_frame();

    let state = Rc::new(RefCell::new(initial));
    let mut listeners: Vec<Box<dyn std::any::Any>> = Vec::new();

    // ── Canvas multi-touch & mouse pointer controls ─────────────────────────
    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
            let mut s = st.borrow_mut();
            #[allow(clippy::cast_precision_loss)]
            let (x, y) = (e.client_x() as f32, e.client_y() as f32);
            s.pointers.retain(|p| p.id != e.pointer_id());
            s.pointers.push(ActivePointer {
                id: e.pointer_id(),
                button: e.button(),
                shift: e.shift_key(),
                start_x: x,
                start_y: y,
                x,
                y,
                moved: false,
            });
            if s.pointers.len() > 1 {
                for p in &mut s.pointers {
                    p.moved = true;
                }
            }
            let _ = s.canvas.set_pointer_capture(e.pointer_id());
            let _ = s.canvas.class_list().add_1("panning");
            s.clear_hover();
        });
        canvas.add_event_listener_with_callback("pointerdown", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
            let mut s = st.borrow_mut();
            #[allow(clippy::cast_precision_loss)]
            let (x, y) = (e.client_x() as f32, e.client_y() as f32);

            if s.pointers.is_empty() {
                if e.pointer_type() == "mouse" {
                    s.handle_hover(x, y);
                }
                return;
            }

            if s.pointers.len() == 1 {
                if s.pointers[0].id != e.pointer_id() {
                    return;
                }
                let dx = x - s.pointers[0].x;
                let dy = y - s.pointers[0].y;
                s.pointers[0].x = x;
                s.pointers[0].y = y;
                if (x - s.pointers[0].start_x).hypot(y - s.pointers[0].start_y) > 5.0 {
                    s.pointers[0].moved = true;
                }
                let vh = s.viewport_h;
                if s.pointers[0].button == 0 && !s.pointers[0].shift {
                    s.camera.orbit(dx, dy, vh);
                } else {
                    s.camera.pan(dx, dy, vh);
                }
                return;
            }

            // 2-finger pinch-to-zoom + 2-finger pan
            let prev_p0 = (s.pointers[0].x, s.pointers[0].y);
            let prev_p1 = (s.pointers[1].x, s.pointers[1].y);
            let prev_mid = ((prev_p0.0 + prev_p1.0) * 0.5, (prev_p0.1 + prev_p1.1) * 0.5);
            let prev_dist = (prev_p0.0 - prev_p1.0).hypot(prev_p0.1 - prev_p1.1);

            if let Some(p) = s.pointers.iter_mut().find(|p| p.id == e.pointer_id()) {
                p.x = x;
                p.y = y;
                p.moved = true;
            }

            let cur_p0 = (s.pointers[0].x, s.pointers[0].y);
            let cur_p1 = (s.pointers[1].x, s.pointers[1].y);
            let cur_mid = ((cur_p0.0 + cur_p1.0) * 0.5, (cur_p0.1 + cur_p1.1) * 0.5);
            let cur_dist = (cur_p0.0 - cur_p1.0).hypot(cur_p0.1 - cur_p1.1);

            let vh = s.viewport_h;
            s.camera
                .pan(cur_mid.0 - prev_mid.0, cur_mid.1 - prev_mid.1, vh);
            if cur_dist > 10.0 && prev_dist > 10.0 {
                s.camera.zoom_ratio(prev_dist / cur_dist);
            }
        });
        canvas.add_event_listener_with_callback("pointermove", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
            let mut s = st.borrow_mut();
            let removed = s
                .pointers
                .iter()
                .position(|p| p.id == e.pointer_id())
                .map(|i| s.pointers.remove(i));
            let _ = s.canvas.release_pointer_capture(e.pointer_id());
            if s.pointers.is_empty() {
                let _ = s.canvas.class_list().remove_1("panning");
            }
            if let Some(p) = removed {
                if s.pointers.is_empty() && p.button == 0 && !p.moved {
                    #[allow(clippy::cast_precision_loss)]
                    s.handle_tap(e.client_x() as f32, e.client_y() as f32);
                }
            }
        });
        canvas.add_event_listener_with_callback("pointerup", cb.as_ref().unchecked_ref())?;
        canvas.add_event_listener_with_callback("pointercancel", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
            st.borrow_mut().clear_hover();
        });
        canvas.add_event_listener_with_callback("pointerleave", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    {
        let cb = Closure::<dyn FnMut(Event)>::new(move |e: Event| e.prevent_default());
        canvas.add_event_listener_with_callback("contextmenu", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(WheelEvent)>::new(move |e: WheelEvent| {
            let mut s = st.borrow_mut();
            // Embedded in an article, the wheel belongs to the page around it.
            if s.embed && !e.ctrl_key() {
                return;
            }
            e.prevent_default();
            #[allow(clippy::cast_possible_truncation)]
            s.camera.zoom(e.delta_y() as f32);
        });
        // Not passive: it must be able to keep the page from scrolling.
        let opts = web_sys::AddEventListenerOptions::new();
        opts.set_passive(false);
        canvas.add_event_listener_with_callback_and_add_event_listener_options(
            "wheel",
            cb.as_ref().unchecked_ref(),
            &opts,
        )?;
        listeners.push(Box::new(cb));
    }

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
            st.borrow_mut().resize();
        });
        window.add_event_listener_with_callback("resize", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    Ok(SilbotApp {
        state,
        _listeners: listeners,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use silbot_core::{CommunicationModel, PinConfigPolicy, SimConfig};

    fn settings(extra: Value) -> Map<String, Value> {
        let mut m = default_settings();
        if let Value::Object(e) = extra {
            for (k, v) in e {
                m.insert(k, v);
            }
        }
        m
    }

    #[test]
    fn the_page_settings_are_bounded_like_the_cli() {
        assert!(build_config(&settings(json!({}))).is_ok());
        for bad in [
            json!({"block": {"width": 2_000_000_000, "height": 5, "depth": 5}}),
            json!({"block": {"width": -3, "height": 5, "depth": 5}}),
            json!({"cavity_cells": [[2_000_000_000, 1, 1]]}),
        ] {
            assert!(
                build_config(&settings(bad.clone())).is_err(),
                "{bad} must be refused"
            );
        }
    }

    #[test]
    fn the_fillable_cavity_scenario_brings_its_cavity_and_finishes_by_itself() {
        let (cfg, preset) = build_config(&settings(json!({"preset": "fill"}))).unwrap();
        assert_eq!(preset.key(), "fill");
        assert_eq!(cfg.cavity_cells.map(|c| c.len()), Some(48));
        assert!(cfg.auto_complete, "the scenario ends by itself");
        let (plain, _) = build_config(&settings(json!({"preset": "shaft"}))).unwrap();
        assert!(!plain.auto_complete, "the narrow shaft is unchanged");
    }

    #[test]
    fn circuit_tubes_follow_the_bonded_pin_edges_only() {
        let mut sim = Simulator::new(&SimConfig {
            seed: 12,
            communication: CommunicationModel::Circuits,
            circuit_pins_per_edge: 2,
            pin_policy: PinConfigPolicy::AllConnected,
            ..SimConfig::default()
        });
        let mut shown = Vec::new();
        for x in 5..8 {
            let p = GridPos::new(x, 5, 5);
            let id = sim.spawn_agent_at(p).expect("spawn");
            shown.push((id, world_of(p)));
        }
        sim.step_communication();
        // One circuit per pin index runs through all three particles (the ends share it), but
        // only the two real bonds are drawn, two pins each.
        let mut out = Vec::new();
        pack_circuit_bonds(&sim, &shown, &mut out);
        let tubes = out.len() / silbot_core::SPHERE_INSTANCE_FLOATS;
        let bonds: usize = sim.last_circuits().iter().map(|c| c.bonds.len()).sum();
        assert_eq!(bonds, 4);
        assert_eq!(
            tubes, bonds,
            "one tube per bonded pin, none between the two ends"
        );
    }
}
