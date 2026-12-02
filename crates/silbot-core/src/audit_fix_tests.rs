//! Audit regressions that need the simulator's private state: a planned reservation next to a
//! particle, and a batch of simultaneous moves judged as a whole.

use super::{MoveTarget, Simulator};
use crate::agent::AgentState;
use crate::config::{CommunicationModel, ConnectivityPolicy, GridPos, PinConfigPolicy, SimConfig};
use crate::lattice::hcp_neighbors;

/// `E` at (6,5,5) has planned a move into the free cell F = (7,5,5): the grid shows `E` as the
/// occupant of F (`PushOrder::Outward` reserves the free end of a chain). `C` at (8,5,5) touches
/// F but not `E`: nothing physical is there to bond with.
fn reservation_next_to_a_particle(communication: CommunicationModel) -> (Simulator, u32, u32) {
    let mut sim = Simulator::new(&SimConfig {
        seed: 12,
        communication,
        pin_policy: PinConfigPolicy::GlobalAndPlanar,
        ..SimConfig::default()
    });
    let e = sim.spawn_agent_at(GridPos::new(6, 5, 5)).unwrap();
    let c = sim.spawn_agent_at(GridPos::new(8, 5, 5)).unwrap();
    let free = GridPos::new(7, 5, 5);
    assert!(hcp_neighbors(GridPos::new(6, 5, 5)).contains(&free));
    assert!(hcp_neighbors(GridPos::new(8, 5, 5)).contains(&free));
    sim.agents[e as usize].planned = Some(free);
    sim.grid.set_occupant(free.x, free.y, free.z, e);
    // The connectivity view agrees: E and C are two components, the reservation joins nothing.
    assert_eq!(sim.count_particle_components(), 2);
    (sim, e, c)
}

#[test]
fn a_reservation_carries_no_local_message() {
    let (mut sim, e, c) = reservation_next_to_a_particle(CommunicationModel::Local);
    for port in 0..12 {
        assert!(sim.set_agent_outbox(e, port, 0xCD));
        assert!(sim.set_agent_outbox(c, port, 0xAB));
    }
    sim.step_communication();
    assert_eq!(sim.local_messages_delivered(), 0);
    assert!(sim.agent(c).unwrap().inbox.iter().all(|&m| m == 0));
    assert!(sim.agent(e).unwrap().inbox.iter().all(|&m| m == 0));
    // Nobody senses a particle on the reserved cell either.
    let view = sim.sense_agent_neighbors(c).unwrap();
    assert!(view.iter().all(|n| n.occupant.is_none()));
}

#[test]
fn a_reservation_next_to_an_isolated_particle_transmits_no_beep() {
    let (mut sim, e, c) = reservation_next_to_a_particle(CommunicationModel::Circuits);
    assert!(sim.set_agent_pending_beeps(c, 1 << 0));
    sim.step_communication();
    assert_eq!(
        sim.agent(c).unwrap().received_beeps & 1,
        1,
        "its own circuit hears it"
    );
    assert_eq!(
        sim.agent(e).unwrap().received_beeps,
        0,
        "the particle that only planned the neighbouring cell must not hear the beep"
    );
    assert!(sim
        .last_circuits()
        .iter()
        .all(|circuit| circuit.member_agents.len() == 1));

    // Positive control: once E has really moved onto F it touches C and hears it.
    let free = GridPos::new(7, 5, 5);
    sim.grid.clear_occupant_if(6, 5, 5, e);
    sim.agents[e as usize].planned = None;
    sim.agents[e as usize].x = free.x;
    sim.agents[e as usize].target_x = free.x;
    sim.grid.set_occupant(free.x, free.y, free.z, e);
    assert!(sim.set_agent_pending_beeps(c, 1 << 0));
    sim.step_communication();
    assert_eq!(sim.agent(e).unwrap().received_beeps & 1, 1);
}

#[test]
fn an_expanding_particle_bonds_through_the_node_it_expands_into() {
    // The cell an expanding particle is moving into is held: its target bonds, a reservation does not.
    let mut sim = Simulator::new(&SimConfig {
        seed: 12,
        communication: CommunicationModel::Local,
        ..SimConfig::default()
    });
    let e = sim.spawn_agent_at(GridPos::new(6, 5, 5)).unwrap();
    let c = sim.spawn_agent_at(GridPos::new(9, 5, 5)).unwrap();
    // E expands toward (7, 5, 5); (8, 5, 5) is not held and C is not adjacent to it yet.
    sim.agents[e as usize].state = AgentState::Expanding;
    sim.agents[e as usize].target_x = 7;
    sim.grid.set_occupant(7, 5, 5, e);
    assert_eq!(sim.count_particle_components(), 2);
    for port in 0..12 {
        sim.set_agent_outbox(e, port, 0x11);
    }
    sim.step_communication();
    assert_eq!(sim.local_messages_delivered(), 0);
    // Now it expands to (8, 5, 5): its head touches C.
    sim.agents[e as usize].target_x = 8;
    sim.grid.clear_occupant_if(7, 5, 5, e);
    sim.grid.set_occupant(8, 5, 5, e);
    assert_eq!(sim.count_particle_components(), 1);
    sim.step_communication();
    assert!(sim.local_messages_delivered() >= 1);
    assert!(sim.agent(c).unwrap().inbox.contains(&0x11));
}

#[test]
fn a_batch_of_moves_is_judged_together_not_one_by_one() {
    // Four particles: P0 (5,5,5) - P1 (6,5,5) - P2 (6,4,5) - P3 (7,4,5).
    let mut sim = Simulator::new(&SimConfig {
        seed: 1,
        connectivity: ConnectivityPolicy::Connected,
        ..SimConfig::default()
    });
    let ids: Vec<u32> = [(5, 5, 5), (6, 5, 5), (6, 4, 5), (7, 4, 5)]
        .into_iter()
        .map(|(x, y, z)| sim.spawn_agent_at(GridPos::new(x, y, z)).unwrap())
        .collect();
    assert_eq!(sim.count_particle_components(), 1);

    // P0 -> (6, 6, 5) and P1 -> (7, 5, 5): each keeps the configuration connected alone...
    let (m0, m1) = (GridPos::new(6, 6, 5), GridPos::new(7, 5, 5));
    assert!(sim.move_preserves_connectivity(ids[0], m0));
    assert!(sim.move_preserves_connectivity(ids[1], m1));
    // ...but made together they leave P0 on its own.
    assert!(!sim.moves_preserve_connectivity(&[(ids[0], m0), (ids[1], m1)]));

    let target = |p: GridPos| MoveTarget {
        x: p.x,
        y: p.y,
        z: p.z,
        is_falling: false,
    };
    let before = sim.connectivity_rejections();
    let kept = sim.validated_batch(vec![(ids[0], target(m0)), (ids[1], target(m1))]);
    assert_eq!(kept.len(), 1, "the second move is dropped, the first kept");
    assert_eq!(kept[0].0, ids[0]);
    assert_eq!(sim.connectivity_rejections(), before + 1);
    let kept_moves: Vec<(u32, GridPos)> = kept.iter().map(|&(id, t)| (id, t.pos())).collect();
    assert!(sim.moves_preserve_connectivity(&kept_moves));

    // A batch that is connected as a whole is kept whole, even when one of its moves alone is not:
    // B (6,5,5) and C (7,5,5) both step down together (see the s31 test of the guard).
    let mut line = Simulator::new(&SimConfig {
        seed: 1,
        connectivity: ConnectivityPolicy::Connected,
        ..SimConfig::default()
    });
    let a = line.spawn_agent_at(GridPos::new(5, 5, 5)).unwrap();
    let b = line.spawn_agent_at(GridPos::new(6, 5, 5)).unwrap();
    let c = line.spawn_agent_at(GridPos::new(7, 5, 5)).unwrap();
    let (b_to, c_to) = (GridPos::new(6, 4, 5), GridPos::new(7, 4, 5));
    assert!(
        !line.move_preserves_connectivity(b, b_to),
        "B alone strands C"
    );
    assert!(line.moves_preserve_connectivity(&[(b, b_to), (c, c_to)]));
    let kept = line.validated_batch(vec![(b, target(b_to)), (c, target(c_to))]);
    assert_eq!(kept.len(), 2);
    assert_eq!(line.connectivity_rejections(), 0);
    let _ = a;
}
