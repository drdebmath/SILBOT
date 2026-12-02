//! WebAssembly entrypoints for SILBOT:
//! 1. `start_app(seed)` — full interactive 3D WebGL2 programmable matter simulator in pure Rust.
//! 2. `WasmSimulator` — headless simulation handle for Node/browser parity tests and benchmarks.

mod app;
mod camera;
mod math;
mod mesh;
mod renderer;
mod shaders;

pub use app::SilbotApp;

use serde::{Deserialize, Serialize};
use silbot_core::{BlockConfig, GridPos, SimConfig, Simulator};
use std::collections::HashSet;
use wasm_bindgen::prelude::*;

/// Starts the full pure-Rust WebGL2 interactive SILBOT simulator on the page.
/// Pass an optional integer seed (e.g. from `?seed=42`) for reproducible runs.
///
/// # Errors
/// Returns a JS error if WebGL2 or required DOM elements are missing.
#[wasm_bindgen]
pub fn start_app(seed: Option<u32>) -> Result<SilbotApp, JsValue> {
    app::mount_app(seed)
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
    cavity_cells: Option<Vec<[i32; 3]>>,
    funnels: Option<Vec<FunnelInput>>,
    inject_steps: Option<Vec<usize>>,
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

    let sim_cfg = SimConfig {
        seed,
        cavity_cells: req.cavity_cells,
        ..SimConfig::default()
    };
    let mut sim = Simulator::new(&sim_cfg);

    let funnels: Vec<GridPos> = match req.funnels {
        Some(list) if !list.is_empty() => list.iter().map(FunnelInput::to_grid_pos).collect(),
        _ => vec![GridPos::new(
            sim.block().width / 2,
            sim.block().height - 2,
            0,
        )],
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
        if sim.remaining_cavity_cells() == 0 && sim.active_agent_count() == 0 {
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
    };

    Ok(serde_json::to_string(&result)?)
}
