//! Bit-for-bit parity tests against recorded runs of the original JS simulator.

use serde::Deserialize;
use silbot_core::{GridPos, SimConfig, Simulator};
use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;

#[derive(Deserialize)]
struct RunFixture {
    config: FixtureConfig,
    expected: ExpectedResult,
}

#[derive(Deserialize)]
struct FixtureConfig {
    seed: Option<u32>,
    steps: Option<usize>,
    dt: Option<f64>,
    auto_fill: Option<bool>,
    trace_every: Option<usize>,
    max_trace: Option<usize>,
    include_agents: Option<bool>,
    cavity_cells: Option<Vec<[i32; 3]>>,
    funnels: Option<Vec<[i32; 3]>>,
    inject_steps: Option<Vec<usize>>,
}

#[derive(Deserialize)]
struct ExpectedResult {
    initial_cavity_cells: usize,
    entry_nodes_count: usize,
    solidified_count: usize,
    remaining_cavity_cells: usize,
    active_agents: usize,
    occupied_cells: usize,
    logs: Vec<String>,
    trace: Option<Vec<TracePoint>>,
    agents: Option<Vec<ExpectedAgent>>,
}

#[derive(Deserialize, Debug, PartialEq)]
struct TracePoint {
    step: usize,
    active: usize,
    solidified: usize,
    remaining_cavity: usize,
}

#[derive(Deserialize, Debug, PartialEq)]
struct ExpectedAgent {
    x: i32,
    y: i32,
    z: i32,
    state: String,
    target: [i32; 3],
}

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("fixtures")
}

fn check_run_fixture(filename: &str) {
    let path = fixtures_dir().join(filename);
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
    let fx: RunFixture = serde_json::from_str(&raw).expect("valid fixture json");

    let cfg = fx.config;
    let seed = cfg.seed.unwrap_or(42);
    let steps = cfg.steps.unwrap_or(500).clamp(1, 200_000);
    let dt = cfg.dt.unwrap_or(0.1).clamp(0.001, 1.0);
    let auto_fill = cfg.auto_fill.unwrap_or(true);
    let trace_every = cfg.trace_every.unwrap_or(0);
    let max_trace = cfg.max_trace.unwrap_or(200).clamp(1, 500);

    let sim_cfg = SimConfig {
        seed,
        cavity_cells: cfg.cavity_cells,
        ..SimConfig::default()
    };
    let mut sim = Simulator::new(&sim_cfg);

    let funnels: Vec<GridPos> = match cfg.funnels {
        Some(list) if !list.is_empty() => list
            .into_iter()
            .map(|[x, y, z]| GridPos::new(x, y, z))
            .collect(),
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

    let manual_injects: HashSet<usize> = cfg.inject_steps.unwrap_or_default().into_iter().collect();
    let mut trace = Vec::new();
    for step in 1..=steps {
        if manual_injects.contains(&step) {
            sim.inject_all_funnels();
        }
        sim.update(dt);
        if trace_every > 0 && step % trace_every == 0 && trace.len() < max_trace {
            trace.push(TracePoint {
                step,
                active: sim.active_agent_count(),
                solidified: sim.solidified_count(),
                remaining_cavity: sim.remaining_cavity_cells(),
            });
        }
        if sim.remaining_cavity_cells() == 0 && sim.active_agent_count() == 0 {
            break;
        }
    }

    let exp = fx.expected;
    assert_eq!(
        sim.initial_cavity_cells(),
        exp.initial_cavity_cells,
        "{filename}: initial_cavity_cells"
    );
    assert_eq!(
        sim.entry_nodes_count(),
        exp.entry_nodes_count,
        "{filename}: entry_nodes_count"
    );
    assert_eq!(
        sim.solidified_count(),
        exp.solidified_count,
        "{filename}: solidified_count"
    );
    assert_eq!(
        sim.remaining_cavity_cells(),
        exp.remaining_cavity_cells,
        "{filename}: remaining_cavity_cells"
    );
    assert_eq!(
        sim.active_agent_count(),
        exp.active_agents,
        "{filename}: active_agents"
    );
    assert_eq!(
        sim.occupied_cells(),
        exp.occupied_cells,
        "{filename}: occupied_cells"
    );
    let logs: Vec<String> = sim.logs().iter().take(100).cloned().collect();
    assert_eq!(logs, exp.logs, "{filename}: logs");

    if let Some(exp_trace) = exp.trace {
        assert_eq!(trace, exp_trace, "{filename}: trace");
    }
    if cfg.include_agents.unwrap_or(false) {
        if let Some(exp_agents) = exp.agents {
            let actual: Vec<ExpectedAgent> = sim
                .active_agents()
                .take(200)
                .map(|a| ExpectedAgent {
                    x: a.x,
                    y: a.y,
                    z: a.z,
                    state: a.state.as_str().to_owned(),
                    target: [a.target_x, a.target_y, a.target_z],
                })
                .collect();
            assert_eq!(actual, exp_agents, "{filename}: agents");
        }
    }
}

#[test]
fn parity_default_500() {
    check_run_fixture("default_500.json");
}

#[test]
fn parity_default_5000() {
    check_run_fixture("default_5000.json");
}

#[test]
fn parity_side_funnel_5000() {
    check_run_fixture("side_funnel_5000.json");
}

#[test]
fn parity_multi_funnel_5000() {
    check_run_fixture("multi_funnel_5000.json");
}

#[test]
fn parity_manual_inject() {
    check_run_fixture("manual_inject.json");
}

#[test]
fn parity_small_cavity_fill() {
    check_run_fixture("small_cavity_fill.json");
}

#[derive(Deserialize)]
struct StructureSnapshot {
    cavity_count: usize,
    entry_nodes_count: usize,
    solid_count: usize,
    top_clickable_count: usize,
    color_counts: BTreeMap<String, usize>,
    sample_nodes: Vec<SampleNode>,
}

#[derive(Deserialize)]
struct SampleNode {
    index: usize,
    node: SampleGridNode,
    world: [f64; 3],
    color: u32,
}

#[derive(Deserialize)]
struct SampleGridNode {
    x: i32,
    y: i32,
    z: i32,
    #[serde(rename = "isCutEdge")]
    is_cut_edge: bool,
}

#[test]
fn parity_structure_snapshot() {
    let path = fixtures_dir().join("structure_snapshot.json");
    let raw = std::fs::read_to_string(&path).expect("read structure_snapshot.json");
    let snap: StructureSnapshot = serde_json::from_str(&raw).expect("valid snapshot");

    let sim = Simulator::new(&SimConfig::default());
    let nodes = sim.build_structure();

    assert_eq!(sim.initial_cavity_cells(), snap.cavity_count);
    assert_eq!(sim.entry_nodes_count(), snap.entry_nodes_count);
    assert_eq!(nodes.len(), snap.solid_count);
    assert_eq!(
        nodes.iter().filter(|n| n.is_top_clickable).count(),
        snap.top_clickable_count
    );

    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for n in &nodes {
        *counts.entry(format!("0x{:x}", n.color_hex)).or_insert(0) += 1;
    }
    assert_eq!(counts, snap.color_counts);

    for sample in snap.sample_nodes {
        let actual = nodes[sample.index];
        assert_eq!(actual.pos.x, sample.node.x);
        assert_eq!(actual.pos.y, sample.node.y);
        assert_eq!(actual.pos.z, sample.node.z);
        assert_eq!(actual.is_cut_edge, sample.node.is_cut_edge);
        assert_eq!(actual.color_hex, sample.color);
        for axis in 0..3 {
            assert!(
                (f64::from(actual.world[axis]) - sample.world[axis]).abs() < 1e-5,
                "axis {axis} mismatch at idx {}",
                sample.index
            );
        }
    }
}
