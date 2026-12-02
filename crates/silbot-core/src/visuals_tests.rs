//! The read-only summaries behind the matter-axis pictures (visual plan S8).
use super::Simulator;
use crate::config::{
    CommunicationModel, GridPos, PinConfigPolicy, SchedulerMode, ShapePreset, SimConfig,
};

#[test]
fn a_synchronous_round_records_who_contended_for_a_cell() {
    let mut sim = Simulator::new(&SimConfig {
        seed: 5,
        scheduler: SchedulerMode::Synchronous,
        ..SimConfig::default()
    });
    assert!(sim.place_funnel_at_node(sim.default_funnel_pos()));
    sim.toggle_auto_fill(true);
    let mut seen = 0;
    for _ in 0..3000 {
        sim.update(0.1);
        for c in sim.last_conflicts() {
            assert!(c.contenders.len() >= 2, "a conflict has contenders");
            assert!(c.winner.is_some_and(|w| c.contenders.contains(&w)));
            seen += 1;
        }
    }
    assert!(seen > 0, "no conflict in 3000 ticks");
}

#[test]
fn a_continuous_run_has_no_conflict_records() {
    let mut sim = Simulator::new(&SimConfig::default());
    sim.place_funnel_at_node(sim.default_funnel_pos());
    sim.toggle_auto_fill(true);
    for _ in 0..200 {
        sim.update(0.1);
    }
    assert!(sim.last_conflicts().is_empty());
}

#[test]
fn each_hole_is_its_own_group_with_its_own_rim() {
    for (shape, holes) in [
        (ShapePreset::HollowRing, 1),
        (ShapePreset::MultiChamberHoles, 2),
        (ShapePreset::SimplyConnectedBox, 0),
    ] {
        let sim = Simulator::new(&SimConfig {
            shape,
            ..SimConfig::default()
        });
        assert_eq!(sim.hole_groups().len(), holes, "{shape:?}");
        assert_eq!(sim.hole_groups().len(), sim.hole_count());
        for g in sim.hole_groups() {
            assert!(!g.cells.is_empty() && !g.rim.is_empty());
            assert!(g.rim.iter().all(|&r| sim.is_hole_boundary(r)));
        }
    }
}

#[test]
fn a_move_loses_the_contacts_that_the_new_cell_is_not_next_to() {
    let mut sim = Simulator::new(&SimConfig::default());
    let a = sim.spawn_agent_at(GridPos::new(5, 5, 5)).unwrap();
    let b = sim.spawn_agent_at(GridPos::new(6, 5, 5)).unwrap();
    let c = sim.spawn_agent_at(GridPos::new(5, 5, 6)).unwrap();
    // b and c are both neighbours of a's cell.
    let broken = sim.bonds_broken_by_move(a, GridPos::new(5, 4, 5));
    assert!(!broken.contains(&a));
    // Moving onto b's cell loses nothing that b is not: b itself is the target.
    assert!(!sim
        .bonds_broken_by_move(a, GridPos::new(6, 5, 5))
        .contains(&b));
    // Moving far away loses every contact.
    let away = sim.bonds_broken_by_move(a, GridPos::new(9, 9, 9));
    assert!(away.contains(&b) && away.contains(&c));
    assert_eq!(
        sim.bonds_broken_by_move(99, GridPos::new(1, 1, 1)),
        Vec::<u32>::new()
    );
}

#[test]
fn an_expanded_particle_reports_its_pending_move() {
    let mut sim = Simulator::new(&SimConfig::default());
    sim.place_funnel_at_node(sim.default_funnel_pos());
    sim.toggle_auto_fill(true);
    let mut found = false;
    for _ in 0..400 {
        sim.update(0.1);
        for (id, a) in sim.active_agent_entries() {
            if a.state == crate::agent::AgentState::Expanding {
                assert_eq!(sim.pending_move(id), Some(a.target_pos()));
                found = true;
            }
        }
    }
    assert!(found);
}

#[test]
fn pin_dots_mark_the_bonded_pins_of_each_face() {
    let mut sim = Simulator::new(&SimConfig {
        seed: 12,
        communication: CommunicationModel::Circuits,
        circuit_pins_per_edge: 2,
        pin_policy: PinConfigPolicy::AllConnected,
        ..SimConfig::default()
    });
    let ids: Vec<u32> = (5..8)
        .map(|x| sim.spawn_agent_at(GridPos::new(x, 5, 5)).unwrap())
        .collect();
    sim.step_communication();
    assert_eq!(sim.pins_per_edge(), 2);
    let middle = sim.pin_dots(ids[1]);
    assert_eq!(middle.len(), 12 * 2, "12 faces, two pins each");
    // The middle particle has two bonds (two pins each): four bonded dots, on two faces.
    assert_eq!(middle.iter().filter(|d| d.bonded).count(), 4);
    let end = sim.pin_dots(ids[0]);
    assert_eq!(end.iter().filter(|d| d.bonded).count(), 2);
    assert!(end.iter().filter(|d| d.bonded).all(|d| d.circuit.is_some()));
    assert!(sim.pin_dots(999).is_empty());
}
