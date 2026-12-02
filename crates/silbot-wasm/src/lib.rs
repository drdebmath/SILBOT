//! WebAssembly entrypoints for SILBOT:
//! 1. `start_app(canvas, seed)` — the interactive 3D WebGL2 programmable matter simulator: the
//!    engine handle the page drives.
//! 2. `run_headless_json(config_json)` — headless simulation runner for Node/browser parity tests.
//! 3. `PlanarEngine`, `planar_presets()` — the planar paper model (LESC / CHLE) for `web/planar.html`.

mod app;
mod camera;
mod explain;
mod math;
mod mesh;
mod planar;
mod renderer;
mod scene;
mod shaders;

pub use app::SilbotApp;
pub use planar::{planar_presets, PlanarEngine};

use serde::{Deserialize, Serialize};
use silbot_core::{
    AlgorithmMode, BlockConfig, CommunicationModel, ConnectivityPolicy, GridPos, MemoryModel,
    OrientationModel, PinConfigPolicy, PushOrder, SchedulerMode, ShapePreset, SimConfig,
    SimTelemetry, Simulator,
};
use std::collections::HashSet;
use wasm_bindgen::prelude::*;

/// Mounts the interactive SILBOT simulator on `canvas`: the simulation, the WebGL2 scene, the
/// camera and the canvas input. The page (`web/app.js`, on the shared visual kit) owns the
/// chrome and drives the handle from its animation loop.
/// Pass an optional integer seed (e.g. from `?seed=42`) for reproducible runs.
///
/// # Errors
/// Returns a JS error if WebGL2 is not available.
#[wasm_bindgen]
pub fn start_app(
    canvas: web_sys::HtmlCanvasElement,
    seed: Option<u32>,
) -> Result<SilbotApp, JsValue> {
    app::mount_app(canvas, seed)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct HeadlessRequest {
    seed: Option<u32>,
    steps: Option<usize>,
    dt: Option<f64>,
    auto_fill: Option<bool>,
    trace_every: Option<usize>,
    max_trace: Option<usize>,
    include_agents: Option<bool>,
    include_telemetry: Option<bool>,
    block: Option<BlockConfig>,
    cavity_cells: Option<Vec<[i32; 3]>>,
    funnels: Option<Vec<FunnelInput>>,
    inject_steps: Option<Vec<usize>>,
    spawn_interval: Option<f64>,
    agent_speed: Option<f64>,
    fall_multiplier: Option<f64>,
    move_multiplier: Option<f64>,
    // S#26: PR #2 mechanics
    detect_trapped: Option<bool>,
    trapped_scan_interval: Option<f64>,
    solidify_queue_interval: Option<f64>,
    auto_complete: Option<bool>,
    force_solidify_at_step: Option<usize>,
    remove_funnels_at_step: Option<usize>,
    // S#27–S#31: Mobility Matters programmable-matter axes
    orientation: Option<OrientationModel>,
    scheduler: Option<SchedulerMode>,
    communication: Option<CommunicationModel>,
    circuit_pins_per_edge: Option<u8>,
    pin_policy: Option<PinConfigPolicy>,
    memory: Option<MemoryModel>,
    algorithm: Option<AlgorithmMode>,
    shape: Option<ShapePreset>,
    connectivity: Option<ConnectivityPolicy>,
    push_order: Option<PushOrder>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum FunnelInput {
    Tuple([i32; 3]),
    Obj { x: i32, y: i32, z: i32 },
}

impl FunnelInput {
    fn to_grid_pos(&self) -> GridPos {
        match *self {
            Self::Tuple([x, y, z]) | Self::Obj { x, y, z } => GridPos::new(x, y, z),
        }
    }
}

#[derive(Serialize)]
struct TraceEntry {
    step: usize,
    t: f64,
    active: usize,
    solidified: usize,
    remaining_cavity: usize,
}

#[derive(Serialize)]
struct AgentSummary {
    x: i32,
    y: i32,
    z: i32,
    state: &'static str,
    target: [i32; 3],
}

#[derive(Serialize)]
struct RunResult {
    ok: bool,
    seed: u32,
    steps_requested: usize,
    dt: f64,
    block: BlockConfig,
    funnels: Vec<GridPos>,
    initial_cavity_cells: usize,
    entry_nodes_count: usize,
    solidified_count: usize,
    remaining_cavity_cells: usize,
    fill_fraction: f64,
    active_agents: usize,
    occupied_cells: usize,
    logs: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    trace: Vec<TraceEntry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    agents: Option<Vec<AgentSummary>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    telemetry: Option<SimTelemetry>,
}

/// Runs a headless SILBOT simulation from JSON config and returns JSON summary,
/// matching `silbot-cli run` bit-for-bit.
///
/// # Errors
/// Returns a JS error if `config_json` is malformed.
#[wasm_bindgen]
#[allow(clippy::cast_precision_loss)]
pub fn run_headless_json(config_json: &str) -> Result<String, JsError> {
    let trimmed = config_json.trim();
    let req: HeadlessRequest = if trimmed.is_empty() {
        HeadlessRequest::default()
    } else {
        serde_json::from_str(trimmed)?
    };

    let seed = req.seed.unwrap_or(42);
    let steps = req.steps.unwrap_or(500).clamp(1, 200_000);
    let dt = req.dt.unwrap_or(0.1).clamp(0.001, 1.0);
    let auto_fill = req.auto_fill.unwrap_or(true);
    let trace_every = req.trace_every.unwrap_or(0);
    let max_trace = req.max_trace.unwrap_or(200).clamp(1, 500);

    let defaults = SimConfig::default();
    let sim_cfg = SimConfig {
        seed,
        block: req.block.unwrap_or(defaults.block),
        cavity_cells: req.cavity_cells,
        spawn_interval: req.spawn_interval.unwrap_or(defaults.spawn_interval),
        agent_speed: req.agent_speed.unwrap_or(defaults.agent_speed),
        fall_multiplier: req.fall_multiplier.unwrap_or(defaults.fall_multiplier),
        move_multiplier: req.move_multiplier.unwrap_or(defaults.move_multiplier),
        detect_trapped: req.detect_trapped.unwrap_or(defaults.detect_trapped),
        trapped_scan_interval: req
            .trapped_scan_interval
            .unwrap_or(defaults.trapped_scan_interval),
        solidify_queue_interval: req
            .solidify_queue_interval
            .unwrap_or(defaults.solidify_queue_interval),
        auto_complete: req.auto_complete.unwrap_or(defaults.auto_complete),
        orientation: req.orientation.unwrap_or(defaults.orientation),
        scheduler: req.scheduler.unwrap_or(defaults.scheduler),
        communication: req.communication.unwrap_or(defaults.communication),
        circuit_pins_per_edge: req
            .circuit_pins_per_edge
            .unwrap_or(defaults.circuit_pins_per_edge),
        pin_policy: req.pin_policy.unwrap_or(defaults.pin_policy),
        memory: req.memory.unwrap_or(defaults.memory),
        algorithm: req.algorithm.unwrap_or(defaults.algorithm),
        shape: req.shape.unwrap_or(defaults.shape),
        connectivity: req.connectivity.unwrap_or(defaults.connectivity),
        push_order: req.push_order.unwrap_or(defaults.push_order),
    };
    let mut sim = Simulator::new(&sim_cfg);

    let funnels: Vec<GridPos> = match req.funnels {
        Some(list) if !list.is_empty() => list.iter().map(FunnelInput::to_grid_pos).collect(),
        _ => vec![sim.default_funnel_pos()],
    };
    for f in funnels {
        sim.place_funnel_at_node(f);
    }
    sim.toggle_auto_fill(auto_fill);

    let manual_injects: HashSet<usize> = req.inject_steps.unwrap_or_default().into_iter().collect();
    let mut trace = Vec::new();
    for step in 1..=steps {
        if manual_injects.contains(&step) {
            sim.inject_all_funnels();
        }
        if req.remove_funnels_at_step == Some(step) {
            let _ = sim.remove_funnels();
        }
        if req.force_solidify_at_step == Some(step) {
            let _ = sim.force_solidify_all();
        }
        sim.update(dt);
        if trace_every > 0 && step % trace_every == 0 && trace.len() < max_trace {
            let t = ((step as f64) * dt * 10_000.0).round() / 10_000.0;
            trace.push(TraceEntry {
                step,
                t,
                active: sim.active_agent_count(),
                solidified: sim.solidified_count(),
                remaining_cavity: sim.remaining_cavity_cells(),
            });
        }
        if (sim.remaining_cavity_cells() == 0 && sim.active_agent_count() == 0) || sim.is_complete()
        {
            break;
        }
    }

    let initial = sim.initial_cavity_cells();
    let remaining = sim.remaining_cavity_cells();
    let fill_fraction = if initial > 0 {
        ((((initial - remaining) as f64) / (initial as f64)) * 10_000.0).round() / 10_000.0
    } else {
        1.0
    };

    let agents = if req.include_agents.unwrap_or(false) {
        Some(
            sim.active_agents()
                .take(200)
                .map(|a| AgentSummary {
                    x: a.x,
                    y: a.y,
                    z: a.z,
                    state: a.state.as_str(),
                    target: [a.target_x, a.target_y, a.target_z],
                })
                .collect(),
        )
    } else {
        None
    };

    let include_telemetry = req.include_telemetry.unwrap_or(false)
        || !sim_cfg.uses_default_assumptions()
        || req.force_solidify_at_step.is_some()
        || req.remove_funnels_at_step.is_some();
    let telemetry = if include_telemetry {
        Some(sim.telemetry())
    } else {
        None
    };

    let result = RunResult {
        ok: true,
        seed,
        steps_requested: steps,
        dt,
        block: sim.block(),
        funnels: sim.funnels().to_vec(),
        initial_cavity_cells: initial,
        entry_nodes_count: sim.entry_nodes_count(),
        solidified_count: sim.solidified_count(),
        remaining_cavity_cells: remaining,
        fill_fraction,
        active_agents: sim.active_agent_count(),
        occupied_cells: sim.occupied_cells(),
        logs: sim.logs().iter().take(100).cloned().collect(),
        trace,
        agents,
        telemetry,
    };

    Ok(serde_json::to_string(&result)?)
}
