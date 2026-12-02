//! `silbot run [config.json]` — deterministic headless simulation (reads stdin JSON when omitted).
//! `silbot bench [--steps N] [--dt D] [--seed S]` — measure throughput on this machine.

use serde::{Deserialize, Serialize};
use silbot_core::{BlockConfig, GridPos, SimConfig, Simulator};
use std::collections::HashSet;
use std::io::Read;
use std::time::Instant;

#[derive(Deserialize, Default)]
#[serde(default)]
struct RunRequest {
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

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let res = match args.first().map(String::as_str) {
        None => run_headless(None),
        Some("run") => run_headless(args.get(1).map(String::as_str)),
        Some("bench") => run_bench(&args[1..]),
        _ => Err("usage: silbot [run [config.json]] | silbot bench [--steps N] [--dt D] [--seed S]".to_owned()),
    };
    if let Err(err) = res {
        eprintln!("{err}");
        std::process::exit(2);
    }
}

#[allow(clippy::cast_precision_loss)]
fn run_headless(path: Option<&str>) -> Result<(), String> {
    let raw = match path {
        Some(p) => std::fs::read_to_string(p).map_err(|e| format!("{p}: {e}"))?,
        None => {
            let mut buf = String::new();
            std::io::stdin()
                .read_to_string(&mut buf)
                .map_err(|e| format!("stdin: {e}"))?;
            buf
        }
    };
    let trimmed = raw.trim();
    let req: RunRequest = if trimmed.is_empty() {
        RunRequest::default()
    } else {
        serde_json::from_str(trimmed).map_err(|e| format!("invalid JSON config: {e}"))?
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

    let json = serde_json::to_string(&result).map_err(|e| e.to_string())?;
    println!("{json}");
    Ok(())
}

fn flag<T: std::str::FromStr>(args: &[String], name: &str, default: T) -> Result<T, String> {
    match args.iter().position(|a| a == name) {
        None => Ok(default),
        Some(i) => args
            .get(i + 1)
            .and_then(|v| v.parse().ok())
            .ok_or_else(|| format!("{name} needs a value")),
    }
}

#[allow(clippy::cast_precision_loss)]
fn run_bench(args: &[String]) -> Result<(), String> {
    let steps: usize = flag(args, "--steps", 100_000)?;
    let dt: f64 = flag(args, "--dt", 0.1)?;
    let seed: u32 = flag(args, "--seed", 42)?;

    let mut sim = Simulator::new(&SimConfig {
        seed,
        ..SimConfig::default()
    });
    sim.place_funnel_at_node(GridPos::new(3, 10, 5));
    sim.place_funnel_at_node(GridPos::new(10, 10, 15));
    sim.place_funnel_at_node(GridPos::new(7, 10, 0));
    sim.toggle_auto_fill(true);

    let start = Instant::now();
    let mut agent_steps: u64 = 0;
    for _ in 0..steps {
        sim.update(dt);
        agent_steps += sim.active_agent_count() as u64;
    }
    let elapsed = start.elapsed().as_secs_f64();
    println!(
        "steps={} dt={} wall={:.4}s steps/s={:.0} agent_steps={} agent_steps/s={:.0} active={} solidified={}",
        steps,
        dt,
        elapsed,
        (steps as f64) / elapsed,
        agent_steps,
        (agent_steps as f64) / elapsed,
        sim.active_agent_count(),
        sim.solidified_count(),
    );
    Ok(())
}
