//! The page's "Fillable cavity" scenario is the 3D scenario that fills its whole cavity.
//!
//! Its funnel stands on the top cavity cell, so the first particle drops into the cavity. The
//! "Narrow shaft" does not fill (its funnel stands one cell above the top and its wings jam),
//! and nor does the default tunnel: the JS-parity engine does not complete a fill of it. Both,
//! and the recorded parity fixtures, are unchanged.
use super::Simulator;
use crate::config::{Preset, SimConfig};

/// Runs the preset as the page does (auto-fill on, "finish by itself" on). Returns the steps of
/// `dt = 0.1` that the run took to finish, and the finished simulator.
fn fill(seed: u32) -> (usize, Simulator) {
    let (preset_cfg, funnels, auto) = Preset::FillableCavity.build(seed);
    assert!(auto, "the scenario starts filling");
    let mut sim = Simulator::new(&SimConfig {
        auto_complete: true,
        ..preset_cfg
    });
    for f in funnels {
        assert!(sim.place_funnel_at_node(f));
    }
    sim.toggle_auto_fill(true);
    for step in 1..=40_000 {
        sim.update(0.1);
        if sim.is_complete() {
            return (step, sim);
        }
    }
    panic!("seed {seed}: the cavity did not fill in 40,000 steps");
}

#[test]
fn the_fillable_cavity_fills_every_cavity_cell() {
    let (steps, sim) = fill(42);
    assert_eq!(sim.remaining_cavity_cells(), 0, "a cavity cell is left");
    assert_eq!(sim.active_agent_count(), 0, "a particle is still active");
    assert!(sim.solidified_count() >= 48);
    assert_eq!(steps, 1868, "the run is deterministic");
}

#[test]
fn the_fillable_cavity_fills_for_other_seeds_too() {
    for seed in [1, 7, 99, 12345] {
        let (_, sim) = fill(seed);
        assert_eq!(sim.remaining_cavity_cells(), 0, "seed {seed}");
        assert_eq!(sim.active_agent_count(), 0, "seed {seed}");
    }
}

#[test]
fn the_funnel_stands_on_a_cavity_cell() {
    let (cfg, funnels, _) = Preset::FillableCavity.build(42);
    let cells = cfg.cavity_cells.expect("the scenario brings its cavity");
    assert_eq!(cells.len(), 48);
    for f in funnels {
        assert!(
            cells.contains(&[f.x, f.y, f.z]),
            "the funnel is not on a cavity cell"
        );
    }
}
