//! `PushOrder::Outward` and round reporting, adapted from the 3D tests of
//! sohilthakur11/SILBOT-xx (commit 113bd3a, `simulator.rs`). Their engine has
//! separate `Waiting` / `FinishingExpansion` states; here "fully expanded toward
//! a node" is an `Expanding` agent holding at `progress == 1.0`.

use super::{Simulator, NO_AGENT};
use crate::agent::AgentState;
use crate::config::{GridPos, PushOrder, SimConfig};

fn column_sim(cells: &[[i32; 3]], push_order: PushOrder) -> Simulator {
    Simulator::new(&SimConfig {
        seed: 1,
        cavity_cells: Some(cells.to_vec()),
        push_order,
        ..SimConfig::default()
    })
}

fn has_left(a: AgentState) -> bool {
    matches!(a, AgentState::Contracted | AgentState::Solidified)
}

/// A vertical column x = 5, z = 5 with cells y = 1..=4 and three particles at
/// y = 4, 3, 2: pushing the top one moves the chain down by one node.
#[test]
fn expansion_wave_starts_at_the_pushed_particle() {
    let cells = [[5, 1, 5], [5, 2, 5], [5, 3, 5], [5, 4, 5]];
    let mut sim = column_sim(&cells, PushOrder::Outward);
    let first = sim.spawn_agent_at(GridPos::new(5, 4, 5)).unwrap();
    let second = sim.spawn_agent_at(GridPos::new(5, 3, 5)).unwrap();
    let third = sim.spawn_agent_at(GridPos::new(5, 2, 5)).unwrap();
    let ids = [first, second, third];

    assert!(sim.trigger_push(first));
    // Only the pushed particle expands; the others wait to be pointed.
    let a = |sim: &Simulator, i: usize| sim.agents[ids[i] as usize];
    assert_eq!(a(&sim, 0).state, AgentState::Expanding);
    assert_eq!(a(&sim, 0).target_pos(), GridPos::new(5, 3, 5));
    assert_eq!(a(&sim, 1).state, AgentState::Contracted);
    assert_eq!(a(&sim, 1).planned, Some(GridPos::new(5, 2, 5)));
    assert_eq!(a(&sim, 2).state, AgentState::Contracted);
    assert_eq!(a(&sim, 2).planned, Some(GridPos::new(5, 1, 5)));
    assert_eq!(
        sim.grid.occupant(5, 1, 5),
        third,
        "free end not reserved for the last particle"
    );

    // Record the update at which each particle starts expanding / arrives.
    let mut started = [Some(0), None, None];
    let mut arrived: [Option<usize>; 3] = [None; 3];
    for step in 1..200 {
        sim.update(0.05);
        for i in 0..3 {
            let now = a(&sim, i);
            if started[i].is_none() && now.state == AgentState::Expanding {
                // Nobody expands unless the particle behind is fully expanded toward it.
                let behind = a(&sim, i - 1);
                assert!(behind.is_fully_expanded(), "step {step}: particle {i}");
                assert_eq!(behind.target_pos(), now.pos());
                started[i] = Some(step);
            }
            if arrived[i].is_none() && started[i].is_some() && has_left(now.state) {
                arrived[i] = Some(step);
            }
        }
        assert_no_shared_node(&sim);
    }
    // Expansions run outward from the pushed particle...
    assert!(
        started[0] < started[1] && started[1] < started[2],
        "{started:?}"
    );
    // ...and contractions run back from the free end.
    assert!(arrived[2].is_some());
    assert!(
        arrived[2] < arrived[1] && arrived[1] < arrived[0],
        "{arrived:?}"
    );
    assert_eq!(a(&sim, 0).pos(), GridPos::new(5, 3, 5));
    assert_eq!(a(&sim, 1).pos(), GridPos::new(5, 2, 5));
    assert_eq!(a(&sim, 2).pos(), GridPos::new(5, 1, 5));
}

/// The same column under the default order: the deepest particle starts at once
/// with nothing expanded toward it, and the push fails at the top (JS parity).
#[test]
fn simultaneous_order_is_unchanged() {
    let cells = [[5, 1, 5], [5, 2, 5], [5, 3, 5], [5, 4, 5]];
    let mut sim = column_sim(&cells, PushOrder::Simultaneous);
    let first = sim.spawn_agent_at(GridPos::new(5, 4, 5)).unwrap();
    sim.spawn_agent_at(GridPos::new(5, 3, 5)).unwrap();
    let third = sim.spawn_agent_at(GridPos::new(5, 2, 5)).unwrap();
    assert!(!sim.trigger_push(first));
    assert_eq!(sim.agents[first as usize].state, AgentState::Contracted);
    assert_eq!(sim.agents[third as usize].state, AgentState::Expanding);
    assert!(sim.agents.iter().all(|a| a.planned.is_none()));
}

#[test]
fn blocked_push_chain_does_not_start_partial_expansions() {
    let cells = [[5, 1, 5], [5, 2, 5], [5, 3, 5]];
    let mut sim = column_sim(&cells, PushOrder::Outward);
    let first = sim.spawn_agent_at(GridPos::new(5, 3, 5)).unwrap();
    sim.spawn_agent_at(GridPos::new(5, 2, 5)).unwrap();
    sim.spawn_agent_at(GridPos::new(5, 1, 5)).unwrap();

    assert!(!sim.trigger_push(first));
    // The bottom particle has nowhere to go and solidifies (as in the default
    // order); nobody expands and nothing stays planned.
    assert!(sim
        .agents
        .iter()
        .all(|a| a.state != AgentState::Expanding && a.planned.is_none()));
}

/// No two live particles ever stand on the same node.
fn assert_no_shared_node(sim: &Simulator) {
    let mut seen: Vec<GridPos> = sim
        .active_agents()
        .filter(|a| a.state != AgentState::Solidified)
        .map(crate::agent::Agent::pos)
        .collect();
    let n = seen.len();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len(), n, "two particles on one node");
}

/// Across a whole fill, a particle may only start expanding if it is at the
/// funnel (the new particle, or the one in the mouth) or another particle is
/// expanded toward its node. The fill uses the cavity and funnel of
/// `fixtures/small_cavity_fill.json`: the JS-parity engine does not complete a
/// fill of the default tunnel (the recorded `default_5000` run has no particle
/// solidified), in either push order.
#[test]
fn no_particle_expands_without_being_pointed() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../../../fixtures/small_cavity_fill.json")).unwrap();
    let config = &fixture["config"];
    let cells: Vec<[i32; 3]> = serde_json::from_value(config["cavity_cells"].clone()).unwrap();
    let funnel: [i32; 3] = serde_json::from_value(config["funnels"][0].clone()).unwrap();
    let mut sim = Simulator::new(&SimConfig {
        seed: 99,
        cavity_cells: Some(cells),
        push_order: PushOrder::Outward,
        auto_complete: true,
        ..SimConfig::default()
    });
    let funnel = GridPos::new(funnel[0], funnel[1], funnel[2]);
    assert!(sim.place_funnel_at_node(funnel));
    let mouth = GridPos::new(funnel.x, funnel.y + 1, funnel.z);
    let feed = GridPos::new(funnel.x, funnel.y + 2, funnel.z);
    sim.toggle_auto_fill(true);

    let mut was_expanding: Vec<bool> = Vec::new();
    let (mut checked, mut chained) = (0, 0);
    for _ in 0..20_000 {
        sim.update(0.1);
        was_expanding.resize(sim.agents.len(), false);
        for (id, a) in sim.agents.iter().enumerate() {
            let now = a.state == AgentState::Expanding;
            if now && !was_expanding[id] {
                if a.pos() != mouth && a.pos() != feed {
                    let pointed = sim.agents.iter().enumerate().any(|(j, b)| {
                        j != id && b.state == AgentState::Expanding && b.target_pos() == a.pos()
                    });
                    assert!(pointed, "agent {id} expanded from {:?} unpushed", a.pos());
                    checked += 1;
                }
                if a.waits_for != NO_AGENT {
                    chained += 1;
                }
            }
            was_expanding[id] = now;
        }
        assert_no_shared_node(&sim);
        assert_no_two_particles_share_a_cell(&sim, "whole fill");
        if sim.is_complete() {
            break;
        }
    }
    assert!(sim.is_complete(), "never finished");
    assert!(checked > 20, "only {checked} pushed expansions seen");
    assert!(chained > 0, "no push chain longer than one particle");
    assert_eq!(sim.remaining_cavity_cells(), 0);
    assert!(sim.round_number() > 0);
}

#[test]
fn round_status_counts_expansions_and_contractions() {
    let cells = [[5, 1, 5], [5, 2, 5], [5, 3, 5]];
    let mut sim = Simulator::new(&SimConfig {
        seed: 1,
        cavity_cells: Some(cells.to_vec()),
        fall_multiplier: 1.2,
        move_multiplier: 1.2,
        ..SimConfig::default()
    });
    let id = sim.spawn_agent_at(GridPos::new(5, 3, 5)).unwrap();
    assert!(sim.begin_expansion(id, 5, 2, 5, true, false));

    // One round is the time one action takes (plus a hair: 1/1.44 * 1.2 * 1.2
    // rounds to just below 1.0 in f64).
    let round = sim.round_duration() * (1.0 + 1e-9);
    sim.update(round);
    let r = sim.last_round();
    assert_eq!(sim.round_number(), 1);
    assert_eq!((r.number, r.expanded, r.contracted), (1, 1, 0));
    assert_eq!((r.expanded_now, r.contracted_now), (1, 0));
    assert_eq!(sim.state_counts(), [0, 0, 0, 1, 0]);

    sim.update(round);
    let r = sim.last_round();
    assert_eq!((r.number, r.expanded, r.contracted), (2, 0, 1));
    assert_eq!((r.expanded_now, r.contracted_now), (0, 1));
    assert_eq!(sim.state_counts(), [1, 0, 0, 0, 0]);

    // Nothing left to do: rounds stop being counted.
    sim.update(round);
    assert_eq!(sim.round_number(), 2);
    assert_eq!(sim.agents[id as usize].pos(), GridPos::new(5, 2, 5));
}

/// A frame longer than a round closes every round it covers. (Unlike the fork,
/// our engine does not split frames into sub-steps: that would change the
/// recorded JS runs, so a particle still advances at most one phase per frame.)
#[test]
fn long_frames_close_every_round() {
    let cells = [[5, 1, 5], [5, 2, 5], [5, 3, 5]];
    let mut sim = column_sim(&cells, PushOrder::Simultaneous);
    let id = sim.spawn_agent_at(GridPos::new(5, 3, 5)).unwrap();
    assert!(sim.begin_expansion(id, 5, 2, 5, false, false));
    sim.update(2.0 * sim.round_duration());
    assert_eq!(sim.round_number(), 2);
    assert_eq!(sim.last_round().number, 2);
}

/// A held agent keeps `progress == 1.0` and hands off on the first update after
/// the hold is released.
#[test]
fn hold_keeps_an_expanding_agent_fully_expanded() {
    let mut a = crate::agent::Agent::new(0, 2, 0, 0, 1, 1);
    a.state = AgentState::Expanding;
    a.target_y = 1;
    a.speed_multiplier = 1.0;
    assert_eq!(a.advance_phase_held(2.0, 1.0, true), None);
    assert!(a.is_fully_expanded());
    assert_eq!(a.advance_phase_held(2.0, 1.0, true), None);
    assert_eq!(a.progress.to_bits(), 1.0f64.to_bits());
    assert_eq!(
        a.advance_phase_held(0.1, 1.0, false),
        Some(GridPos::new(0, 2, 0))
    );
    assert_eq!(a.state, AgentState::Contracting);
    assert_eq!(a.waits_for, NO_AGENT);
}

/// Runs `f` on a worker thread and fails if it takes longer than `secs` (a hang
/// must fail the test, not stall the suite).
fn within_seconds<T: Send + 'static>(secs: u64, f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(std::time::Duration::from_secs(secs))
        .expect("did not finish: the round clock stalled the simulation")
}

/// Review finding 2: with a round shorter than the closing tolerance (1e-9 s)
/// the round loop never ended, so the default 3D runner hung on
/// `{"steps":10,"agent_speed":1e12,"spawn_interval":0.01}`. Rounds are
/// reporting only and must never stall or change the run.
#[test]
fn tiny_rounds_do_not_stall_the_default_runner() {
    let (rounds, spawned) = within_seconds(20, || {
        let mut sim = Simulator::new(&SimConfig {
            agent_speed: 1e12,
            spawn_interval: 0.01,
            ..SimConfig::default()
        });
        // As `silbot run` does: the default funnel, auto-fill on, 10 frames of 0.1 s.
        let funnel = sim.default_funnel_pos();
        assert!(sim.place_funnel_at_node(funnel));
        sim.toggle_auto_fill(true);
        for _ in 0..10 {
            sim.update(0.1);
        }
        (sim.round_number(), sim.agents.len())
    });
    // 1 s at 1e-12 s per round: about 1e12 rounds, counted in O(1) per frame.
    assert!(rounds > 100_000_000_000, "{rounds}");
    assert!(spawned > 0, "the run itself must go on");
}

/// Non-finite or non-positive round durations (agent_speed 0, negative, or a
/// zero multiplier) and non-finite frame times never close a round and never loop.
#[test]
fn degenerate_round_durations_are_ignored() {
    for (speed, fall, mv) in [
        (0.0, 5.0, 1.2),
        (-1.0, 5.0, 1.2),
        (1.0, 0.0, 1.2),
        (1.0, -5.0, 1.2),
        (f64::INFINITY, 5.0, 1.2),
        (f64::MAX, 5.0, 1.2),
    ] {
        let n = within_seconds(20, move || {
            let cells = [[5, 1, 5], [5, 2, 5], [5, 3, 5]];
            let mut sim = Simulator::new(&SimConfig {
                seed: 1,
                cavity_cells: Some(cells.to_vec()),
                agent_speed: speed,
                fall_multiplier: fall,
                move_multiplier: mv,
                ..SimConfig::default()
            });
            let id = sim.spawn_agent_at(GridPos::new(5, 3, 5)).unwrap();
            let _ = sim.begin_expansion(id, 5, 2, 5, true, false);
            sim.update(0.1);
            sim.update(f64::INFINITY);
            sim.update(0.1);
            sim.round_number()
        });
        let d = 1.0 / (speed * fall.min(mv));
        if !(d.is_finite() && d > 0.0) {
            assert_eq!(n, 0, "speed {speed} fall {fall} move {mv}");
        }
    }
}

/// No two particles, live or solidified, ever stand on the same cell, and the
/// grid agrees: every live particle's node holds it (or the particle expanding
/// into it), and no solidified cell holds a live particle.
fn assert_no_two_particles_share_a_cell(sim: &Simulator, what: &str) {
    let mut seen: Vec<(GridPos, usize)> = sim
        .agents
        .iter()
        .enumerate()
        .map(|(id, a)| (a.pos(), id))
        .collect();
    seen.sort_unstable();
    for w in seen.windows(2) {
        assert_ne!(
            w[0].0, w[1].0,
            "{what}: particles {} and {} share {:?}",
            w[0].1, w[1].1, w[0].0
        );
    }
    for a in sim.active_agents() {
        assert_ne!(a.state, AgentState::Solidified, "{what}");
        assert!(
            !sim.grid.is_wall(a.x, a.y, a.z),
            "{what}: live particle on a wall at {:?}",
            a.pos()
        );
        if a.state == AgentState::Expanding {
            assert!(
                !sim.grid.is_wall(a.target_x, a.target_y, a.target_z),
                "{what}: expanding into a wall at {:?}",
                a.target_pos()
            );
        }
        let occ = sim.grid.occupant(a.x, a.y, a.z);
        assert!(
            occ != NO_AGENT,
            "{what}: the grid lost the particle at {:?}",
            a.pos()
        );
    }
}

/// Review finding 3: in a three-particle vertical chain under the outward
/// order, solidifying a chain member before the wave reaches it (the tail, as
/// force-solidify does bottom-up, or any other member at any time) cancels the
/// rest of the chain: nobody moves into the solidified cell, reservations are
/// released, and nobody is left holding forever.
#[test]
fn solidifying_a_chain_member_cancels_the_chain() {
    let cells = [[5, 1, 5], [5, 2, 5], [5, 3, 5], [5, 4, 5]];
    for member in 0..3 {
        for delay in [0, 1, 3, 6, 10, 20, 40] {
            let what = format!("member {member} after {delay} updates");
            let mut sim = column_sim(&cells, PushOrder::Outward);
            let ids = [
                sim.spawn_agent_at(GridPos::new(5, 4, 5)).unwrap(),
                sim.spawn_agent_at(GridPos::new(5, 3, 5)).unwrap(),
                sim.spawn_agent_at(GridPos::new(5, 2, 5)).unwrap(),
            ];
            assert!(sim.trigger_push(ids[0]));
            for _ in 0..delay {
                sim.update(0.05);
                assert_no_two_particles_share_a_cell(&sim, &what);
            }
            if sim.agents[ids[member] as usize].state != AgentState::Solidified {
                sim.make_solid(ids[member], true);
            }
            assert_no_two_particles_share_a_cell(&sim, &what);
            for _ in 0..400 {
                sim.update(0.05);
                assert_no_two_particles_share_a_cell(&sim, &what);
            }
            // Everything has settled: no live particle is still mid-move or planned.
            for a in sim.active_agents() {
                assert!(a.is_idle(), "{what}: {:?} still {:?}", a.pos(), a.state);
                assert!(a.planned.is_none(), "{what}: plan left at {:?}", a.pos());
            }
            // No cell is reserved by a particle that is not there.
            for y in 1..=4 {
                let occ = sim.grid.occupant(5, y, 5);
                if occ != NO_AGENT {
                    let a = sim.agents[occ as usize];
                    assert!(
                        a.pos() == GridPos::new(5, y, 5) || a.target_pos() == GridPos::new(5, y, 5),
                        "{what}: y = {y} reserved by particle {occ} at {:?}",
                        a.pos()
                    );
                }
            }
        }
    }
}

/// The same through the public path the review used: force-solidify (bottom-up,
/// one particle per interval) while the outward wave is still under way.
#[test]
fn force_solidify_during_an_outward_push_keeps_cells_exclusive() {
    let cells = [[5, 1, 5], [5, 2, 5], [5, 3, 5], [5, 4, 5]];
    for interval in [0.0, 0.01, 0.05, 0.2] {
        let mut sim = Simulator::new(&SimConfig {
            seed: 1,
            cavity_cells: Some(cells.to_vec()),
            push_order: PushOrder::Outward,
            solidify_queue_interval: interval,
            ..SimConfig::default()
        });
        let first = sim.spawn_agent_at(GridPos::new(5, 4, 5)).unwrap();
        sim.spawn_agent_at(GridPos::new(5, 3, 5)).unwrap();
        sim.spawn_agent_at(GridPos::new(5, 2, 5)).unwrap();
        assert!(sim.trigger_push(first));
        let _ = sim.force_solidify_all();
        for _ in 0..200 {
            sim.update(0.05);
            assert_no_two_particles_share_a_cell(&sim, &format!("interval {interval}"));
        }
        assert_eq!(sim.active_agent_count(), 0, "interval {interval}");
    }
}

/// A whole outward fill of the `small_cavity_fill` cavity, force-solidified at
/// many different moments (and with the stranded-particle scan on): cells stay
/// exclusive throughout and the run drains.
#[test]
fn force_solidify_at_any_moment_of_an_outward_fill() {
    let fixture: serde_json::Value =
        serde_json::from_str(include_str!("../../../fixtures/small_cavity_fill.json")).unwrap();
    let config = &fixture["config"];
    let cells: Vec<[i32; 3]> = serde_json::from_value(config["cavity_cells"].clone()).unwrap();
    let funnel: [i32; 3] = serde_json::from_value(config["funnels"][0].clone()).unwrap();
    for (k, at) in [3usize, 7, 12, 20, 33, 50, 80, 130, 210]
        .into_iter()
        .enumerate()
    {
        let mut sim = Simulator::new(&SimConfig {
            seed: 7 + k as u32,
            cavity_cells: Some(cells.clone()),
            push_order: PushOrder::Outward,
            detect_trapped: k % 2 == 1,
            ..SimConfig::default()
        });
        assert!(sim.place_funnel_at_node(GridPos::new(funnel[0], funnel[1], funnel[2])));
        sim.toggle_auto_fill(true);
        let what = format!("force solidify at step {at}");
        for step in 0..at + 400 {
            if step == at {
                let _ = sim.force_solidify_all();
            }
            sim.update(0.1);
            assert_no_two_particles_share_a_cell(&sim, &what);
        }
        assert_eq!(sim.active_agent_count(), 0, "{what}");
    }
}

/// Review (suspected): under `connectivity = connected`, a planned link is
/// checked when the chain is planned but started later. It is revalidated
/// against the configuration at the moment it starts; a refused link breaks
/// the chain like a solidified member. The links of a planned chain are
/// connectivity-safe by construction (the particle behind covers the vacated
/// node), so the test plans a chain and then moves the tail's planned
/// destination away from everyone, which only the start-time check can catch.
#[test]
fn delayed_links_are_revalidated_under_connected_policy() {
    use crate::config::ConnectivityPolicy;
    let cells = [[5, 1, 5], [5, 2, 5], [5, 3, 5], [5, 4, 5], [9, 1, 5]];
    let mut sim = column_sim(&cells, PushOrder::Outward);
    let first = sim.spawn_agent_at(GridPos::new(5, 4, 5)).unwrap();
    let second = sim.spawn_agent_at(GridPos::new(5, 3, 5)).unwrap();
    let third = sim.spawn_agent_at(GridPos::new(5, 2, 5)).unwrap();
    assert!(sim.trigger_push(first));
    // The policy applies from now on; the tail's destination is now isolated.
    sim.connectivity = ConnectivityPolicy::Connected;
    assert_eq!(
        sim.agents[third as usize].planned,
        Some(GridPos::new(5, 1, 5))
    );
    sim.grid.clear_occupant_if(5, 1, 5, third);
    sim.agents[third as usize].planned = Some(GridPos::new(9, 1, 5));
    sim.grid.set_occupant(9, 1, 5, third);

    for _ in 0..400 {
        sim.update(0.05);
        assert_no_two_particles_share_a_cell(&sim, "revalidation");
    }
    let t = sim.telemetry();
    assert_eq!(t.disconnection_events, 0, "the isolated link was started");
    assert!(t.connectivity_rejections > 0);
    assert_eq!(sim.agents[third as usize].pos(), GridPos::new(5, 2, 5));
    assert!(sim.agents[third as usize].planned.is_none());
    assert_eq!(sim.grid.occupant(9, 1, 5), NO_AGENT, "reservation released");
    // The particle behind gave up and is back on its own node, idle.
    assert!(sim.agents[second as usize].is_idle());
    assert_eq!(sim.agents[second as usize].pos(), GridPos::new(5, 3, 5));
}

/// While a particle is being pushed, its node shows the particle expanding into
/// it, so the component count (a search over grid look-ups) could not reach it
/// and reported an outward chain as disconnected; that also made the start-time
/// link check above compare against an inflated count. Components are now
/// counted over the cells particles physically hold (`contact_graph_tests.rs`),
/// so a four-particle outward wave stays one component, while the simultaneous
/// order, which really splits the column, is still reported.
#[test]
fn outward_chain_is_not_reported_as_disconnected() {
    use crate::config::ConnectivityPolicy;
    let cells = [[5, 1, 5], [5, 2, 5], [5, 3, 5], [5, 4, 5], [5, 5, 5]];
    for (order, split) in [(PushOrder::Outward, false), (PushOrder::Simultaneous, true)] {
        let mut sim = Simulator::new(&SimConfig {
            seed: 1,
            cavity_cells: Some(cells.to_vec()),
            push_order: order,
            connectivity: ConnectivityPolicy::MayDisconnect,
            ..SimConfig::default()
        });
        let first = sim.spawn_agent_at(GridPos::new(5, 5, 5)).unwrap();
        for y in [4, 3, 2] {
            sim.spawn_agent_at(GridPos::new(5, y, 5)).unwrap();
        }
        let _ = sim.trigger_push(first);
        for _ in 0..200 {
            sim.update(0.05);
        }
        let t = sim.telemetry();
        assert_eq!(t.disconnection_events > 0, split, "{order:?}: {t:?}");
        assert_eq!(
            t.max_component_count,
            if split { 2 } else { 1 },
            "{order:?}"
        );
    }
}
