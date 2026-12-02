//! The component count of the connectivity policy against an independent
//! brute-force count. Contact graph (docs/core-schema.md, "Connectivity"): every
//! active particle physically holds its node and, while expanding (or holding fully
//! expanded), the node it expands into; two particles touch when a cell one holds
//! equals or is an HCP neighbour of a cell the other holds. A cell that is only
//! reserved for a planned move (`PushOrder::Outward`) is held by nobody.

use super::Simulator;
use crate::agent::AgentState;
use crate::config::{ConnectivityPolicy, GridPos, PushOrder, SchedulerMode, SimConfig};
use crate::lattice::hcp_neighbors;
use crate::rng::Rng;

/// Cells particle `id` holds, from its fields alone; `moved` = (agent, to) puts that
/// agent on `to` only.
fn held(sim: &Simulator, id: u32, moved: Option<(u32, GridPos)>) -> Vec<GridPos> {
    if let Some((mid, to)) = moved {
        if id == mid {
            return vec![to];
        }
    }
    let a = &sim.agents[id as usize];
    let node = GridPos::new(a.x, a.y, a.z);
    let mut cells = vec![node];
    let target = GridPos::new(a.target_x, a.target_y, a.target_z);
    if a.state == AgentState::Expanding && target != node {
        cells.push(target);
    }
    cells
}

fn touch(a: GridPos, b: GridPos) -> bool {
    a == b || hcp_neighbors(a).contains(&b) || hcp_neighbors(b).contains(&a)
}

/// Components by a plain search over the particles, testing every pair.
fn brute_components(sim: &Simulator, moved: Option<(u32, GridPos)>) -> usize {
    let ids: Vec<u32> = sim
        .active_ids
        .iter()
        .copied()
        .filter(|&id| sim.agents[id as usize].state != AgentState::Solidified)
        .collect();
    let cells: Vec<Vec<GridPos>> = ids.iter().map(|&id| held(sim, id, moved)).collect();
    let mut seen = vec![false; ids.len()];
    let mut components = 0;
    for start in 0..ids.len() {
        if seen[start] {
            continue;
        }
        components += 1;
        seen[start] = true;
        let mut stack = vec![start];
        while let Some(i) = stack.pop() {
            for j in 0..ids.len() {
                if !seen[j]
                    && cells[i]
                        .iter()
                        .any(|&a| cells[j].iter().any(|&b| touch(a, b)))
                {
                    seen[j] = true;
                    stack.push(j);
                }
            }
        }
    }
    components
}

fn counted_after_move(sim: &Simulator, id: u32, to: GridPos) -> usize {
    let from = sim.agents[id as usize].pos();
    sim.count_particle_components_override(Some((id, from, to)))
}

/// Review reproduction: under the outward order the free cell at the end of a
/// planned chain is reserved (the grid names the planned particle) but nobody is on
/// it. A particle placed next to that cell, and next to nothing else, is its own
/// component; the earlier union-find took the reservation for contact and counted 1.
#[test]
fn a_reserved_cell_is_not_contact() {
    let cells = [[5, 1, 5], [5, 2, 5], [5, 3, 5], [5, 4, 5]];
    let mut sim = Simulator::new(&SimConfig {
        seed: 1,
        cavity_cells: Some(cells.to_vec()),
        push_order: PushOrder::Outward,
        connectivity: ConnectivityPolicy::MayDisconnect,
        ..SimConfig::default()
    });
    sim.spawn_agent_at(GridPos::new(5, 4, 5)).unwrap();
    sim.spawn_agent_at(GridPos::new(5, 3, 5)).unwrap();
    let tail = sim.spawn_agent_at(GridPos::new(5, 2, 5)).unwrap();
    sim.inject_particle(GridPos::new(5, 3, 5));
    assert_eq!(
        sim.agents[tail as usize].planned,
        Some(GridPos::new(5, 1, 5))
    );
    assert!(sim.agents[tail as usize].is_idle());
    assert_eq!(sim.grid.occupant(5, 1, 5), tail, "free end reserved");

    let lone = sim.spawn_agent_at(GridPos::new(6, 1, 5)).unwrap();
    assert_eq!(brute_components(&sim, None), 2);
    assert_eq!(sim.count_particle_components(), 2);
    assert_eq!(sim.telemetry().component_count, 2);

    // The move guard uses the same count: moving the lone particle somewhere else
    // that touches nobody does not add a component (it was one already).
    let away = GridPos::new(9, 1, 5);
    assert_eq!(brute_components(&sim, Some((lone, away))), 2);
    assert_eq!(counted_after_move(&sim, lone, away), 2);
    assert!(sim.move_preserves_connectivity(lone, away));
}

/// Corrected case of the move guard (both push orders). Main's count made the
/// particle on the target node of a hypothetical move invisible: every look-up of
/// that node returned the mover, so a contracted particle being pushed, with no
/// other neighbour, counted as a component of its own and the push was refused
/// under `connectivity = connected`. The mover and the pushed particle share the
/// node, so they touch: one component.
#[test]
fn pushing_into_an_occupied_node_keeps_contact() {
    let cells = [[5, 1, 5], [5, 2, 5], [5, 3, 5]];
    for order in [PushOrder::Simultaneous, PushOrder::Outward] {
        let mut sim = Simulator::new(&SimConfig {
            seed: 1,
            cavity_cells: Some(cells.to_vec()),
            push_order: order,
            connectivity: ConnectivityPolicy::Connected,
            ..SimConfig::default()
        });
        sim.spawn_agent_at(GridPos::new(5, 2, 5)).unwrap();
        let above = sim.spawn_agent_at(GridPos::new(5, 3, 5)).unwrap();
        let node = GridPos::new(5, 2, 5);
        assert_eq!(brute_components(&sim, Some((above, node))), 1);
        assert_eq!(counted_after_move(&sim, above, node), 1, "{order:?}");
        assert!(sim.move_preserves_connectivity(above, node), "{order:?}");
    }
}

/// The default tunnel filled under `connectivity = connected` and the default
/// (simultaneous) order, as in the review's differential runs (500 steps, dt 0.017,
/// seed 1, agent speed 1). Main refused pushes at the funnel mouth through the
/// invisible-particle error above and ended with 6 active particles and 9 refusals;
/// with the held-cell count it ends with 5 and 7.
#[test]
fn connected_tunnel_fill_under_the_default_order() {
    let mut sim = Simulator::new(&SimConfig {
        seed: 1,
        agent_speed: 1.0,
        connectivity: ConnectivityPolicy::Connected,
        ..SimConfig::default()
    });
    let funnel = sim.default_funnel_pos();
    sim.place_funnel_at_node(funnel);
    sim.toggle_auto_fill(true);
    for _ in 0..500 {
        sim.update(0.017);
        assert_eq!(
            sim.count_particle_components(),
            brute_components(&sim, None)
        );
    }
    let t = sim.telemetry();
    assert_eq!(
        (sim.active_agent_count(), t.connectivity_rejections),
        (5, 7)
    );
    assert_eq!(t.disconnection_events, 0);
}

/// A held cell the grid does not show (its occupant entry cleared by hand) is
/// still found by its neighbours.
#[test]
fn a_held_cell_the_grid_does_not_show_still_counts() {
    let cells = [[5, 1, 5], [5, 2, 5], [5, 3, 5], [6, 1, 5]];
    let mut sim = Simulator::new(&SimConfig {
        seed: 1,
        cavity_cells: Some(cells.to_vec()),
        connectivity: ConnectivityPolicy::MayDisconnect,
        ..SimConfig::default()
    });
    let low = sim.spawn_agent_at(GridPos::new(5, 1, 5)).unwrap();
    sim.spawn_agent_at(GridPos::new(5, 2, 5)).unwrap();
    sim.grid.clear_occupant_if(5, 1, 5, low);
    assert_eq!(brute_components(&sim, None), 1);
    assert_eq!(sim.count_particle_components(), 1);
}

fn box_cavity() -> Vec<[i32; 3]> {
    let mut cells = Vec::new();
    for x in 3..=7 {
        for y in 1..=7 {
            for z in 3..=7 {
                cells.push([x, y, z]);
            }
        }
    }
    cells
}

/// Differential test: across fills in both push orders, both checked policies,
/// two cavities, manual injections, forced solidification and a discrete
/// scheduler, the component count and the count after hypothetical moves (each
/// sampled particle to each neighbouring node, free or occupied) equal the
/// brute-force count.
#[test]
fn component_count_matches_brute_force_across_runs() {
    let mut rng = Rng::new(7);
    let mut checked_states = 0usize;
    let mut checked_moves = 0usize;
    let mut multi_component_states = 0usize;
    for order in [PushOrder::Simultaneous, PushOrder::Outward] {
        for policy in [
            ConnectivityPolicy::MayDisconnect,
            ConnectivityPolicy::Connected,
        ] {
            for (cavity, scheduler, seed) in [
                (None, SchedulerMode::Continuous, 3),
                (Some(box_cavity()), SchedulerMode::Continuous, 5),
                (Some(box_cavity()), SchedulerMode::Synchronous, 9),
            ] {
                let boxed = cavity.is_some();
                let mut sim = Simulator::new(&SimConfig {
                    seed,
                    cavity_cells: cavity,
                    push_order: order,
                    connectivity: policy,
                    scheduler,
                    ..SimConfig::default()
                });
                let funnel = if boxed {
                    GridPos::new(5, 7, 5)
                } else {
                    sim.default_funnel_pos()
                };
                sim.place_funnel_at_node(funnel);
                sim.toggle_auto_fill(rng.next_index(2) == 0);
                let force_at = 150 + rng.next_index(150);
                for step in 0..400 {
                    if rng.next_index(4) == 0 {
                        sim.inject_all_funnels();
                    }
                    if step == force_at {
                        let _ = sim.force_solidify_all();
                    }
                    sim.update([0.017, 0.05, 0.1][rng.next_index(3)]);

                    let n = brute_components(&sim, None);
                    assert_eq!(
                        sim.count_particle_components(),
                        n,
                        "{order:?} {policy:?} {scheduler:?} step {step}"
                    );
                    checked_states += 1;
                    if n > 1 {
                        multi_component_states += 1;
                    }
                    if step % 5 != 0 || sim.active_ids.len() < 2 {
                        continue;
                    }
                    let ids = sim.active_ids.clone();
                    for _ in 0..3 {
                        let id = ids[rng.next_index(ids.len())];
                        let node = sim.agents[id as usize].pos();
                        for to in hcp_neighbors(node) {
                            assert_eq!(
                                counted_after_move(&sim, id, to),
                                brute_components(&sim, Some((id, to))),
                                "{order:?} {policy:?} {scheduler:?} step {step}: {id} -> {to:?}"
                            );
                            checked_moves += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(checked_states >= 4000 && checked_moves >= 5000);
    assert!(
        multi_component_states > 0,
        "no disconnected state was checked"
    );
}
