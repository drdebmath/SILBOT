//! Comprehensive tests for SILBOT Mobility Matters assumptions and PR #2 mechanics (S#26–S#31).

use silbot_core::lattice::grid_to_world;
use silbot_core::{
    analyze_shape_holes, hcp_neighbors, hcp_opposite_port, hcp_port_between, AgentState,
    AlgorithmMode, BlockConfig, CommunicationModel, ConnectivityPolicy, GridPos, LocalFrame,
    MemoryModel, OrientationModel, PinConfigPolicy, SchedulerMode, ShapePreset, SimConfig,
    Simulator, HCP_NEIGHBOR_COUNT,
};

#[test]
fn hcp_neighbors_unit_distance_and_involution() {
    for z in -2..=3 {
        for y in -2..=3 {
            for x in -2..=3 {
                let a = GridPos::new(x, y, z);
                let wa = grid_to_world(x, y, z);
                let nbrs = hcp_neighbors(a);
                for (p, &b) in nbrs.iter().enumerate() {
                    let wb = grid_to_world(b.x, b.y, b.z);
                    let d = wa.distance_to(wb);
                    assert!(
                        (d - 1.0).abs() < 1e-12,
                        "non-unit HCP distance {d} from {a:?} port {p} to {b:?}"
                    );
                    let opp = hcp_opposite_port(p);
                    let back = hcp_neighbors(b)[opp];
                    assert_eq!(
                        back, a,
                        "involution failed for {a:?} -> port {p} -> {b:?} -> opp {opp} -> {back:?}"
                    );
                    assert_eq!(hcp_port_between(a, b), Some(p));
                }
            }
        }
    }
}

#[test]
fn local_frame_bijection_all_variants() {
    for yaw in 0..6u8 {
        for chirality in [-1i8, 1] {
            for z_sign in [-1i8, 1] {
                let frame = LocalFrame {
                    yaw,
                    chirality,
                    z_sign,
                };
                let mut seen_global = [false; HCP_NEIGHBOR_COUNT];
                for lp in 0..HCP_NEIGHBOR_COUNT {
                    let gp = frame.local_to_global_port(lp);
                    assert!(gp < HCP_NEIGHBOR_COUNT);
                    assert!(!seen_global[gp], "duplicate global port {gp}");
                    seen_global[gp] = true;
                    assert_eq!(frame.global_to_local_port(gp), lp);
                }
            }
        }
    }
}

#[test]
fn s26_check_trapped_and_scan_stranded() {
    // Two-cell horizontal pocket: (5, 4, 5) and (6, 4, 5), plus a third open cell (7, 4, 5).
    let cfg = SimConfig {
        seed: 7,
        cavity_cells: Some(vec![[5, 4, 5], [6, 4, 5]]),
        detect_trapped: true,
        trapped_scan_interval: 0.2,
        ..SimConfig::default()
    };
    let mut sim = Simulator::new(&cfg);
    let a0 = sim.spawn_agent_at(GridPos::new(5, 4, 5)).expect("spawn a0");
    let a1 = sim.spawn_agent_at(GridPos::new(6, 4, 5)).expect("spawn a1");

    // Both idle agents occupy the entire 2-cell cavity -> mutual deadlock -> trapped!
    assert!(sim.check_trapped(a0));
    assert!(sim.check_trapped(a1));

    // scan_for_stranded_agent solidifies at most ONE particle per scan.
    let first = sim.scan_for_stranded_agent();
    assert!(first.is_some());
    assert_eq!(sim.trapped_solidified_count(), 1);
    assert_eq!(sim.active_agent_count(), 1);
    assert_eq!(sim.solidified_count(), 1);

    // Second scan catches the remaining trapped agent.
    let second = sim.scan_for_stranded_agent();
    assert!(second.is_some());
    assert_eq!(sim.trapped_solidified_count(), 2);
    assert_eq!(sim.active_agent_count(), 0);
    assert_eq!(sim.solidified_count(), 2);

    // Separate test: an idle agent with an adjacent open cavity cell is NOT trapped.
    let mut sim2 = Simulator::new(&SimConfig {
        seed: 7,
        cavity_cells: Some(vec![[5, 4, 5], [6, 4, 5]]),
        ..SimConfig::default()
    });
    let free_agent = sim2.spawn_agent_at(GridPos::new(5, 4, 5)).expect("spawn");
    assert!(!sim2.check_trapped(free_agent));
    assert_eq!(sim2.scan_for_stranded_agent(), None);
}

#[test]
fn s26_remove_funnels_force_solidify_and_completion() {
    let cfg = SimConfig {
        seed: 11,
        cavity_cells: Some(vec![[5, 4, 5], [5, 5, 5], [5, 6, 5], [5, 7, 5]]),
        solidify_queue_interval: 0.1,
        auto_complete: true,
        ..SimConfig::default()
    };
    let mut sim = Simulator::new(&cfg);
    assert!(sim.place_funnel_at_node(GridPos::new(5, 7, 5)));
    assert!(sim.place_funnel_at_node(GridPos::new(6, 7, 5)));
    sim.toggle_auto_fill(true);

    let _ = sim.spawn_agent_at(GridPos::new(5, 4, 5)).expect("a0");
    let _ = sim.spawn_agent_at(GridPos::new(5, 5, 5)).expect("a1");
    let _ = sim.spawn_agent_at(GridPos::new(5, 6, 5)).expect("a2");

    let removed = sim.remove_funnels();
    assert_eq!(removed, 2);
    assert!(sim.funnels().is_empty());
    assert!(!sim.is_auto_filling());

    let queued = sim.force_solidify_all();
    assert_eq!(queued, 3);
    assert_eq!(sim.solidify_queue_len(), 3);

    // Gradual queue processing: 0.1s solidifies 1 particle.
    let s1 = sim.process_solidify_queue(0.1);
    assert_eq!(s1, 1);
    assert_eq!(sim.solidify_queue_len(), 2);
    assert!(!sim.is_complete());

    // Remaining 2 solidify after 0.25s.
    let s2 = sim.process_solidify_queue(0.25);
    assert_eq!(s2, 2);
    assert_eq!(sim.solidify_queue_len(), 0);
    assert_eq!(sim.active_agent_count(), 0);
    assert_eq!(sim.solidified_count(), 3);

    assert!(sim.check_simulation_complete());
    assert!(sim.is_complete());
    assert!(sim.telemetry().simulation_complete);
}

#[test]
fn s26_auto_complete_small_pocket() {
    let mut cells = Vec::new();
    for y in 2..=5 {
        cells.push([7, y, 5]);
    }
    let cfg = SimConfig {
        seed: 42,
        cavity_cells: Some(cells),
        detect_trapped: true,
        trapped_scan_interval: 0.2,
        solidify_queue_interval: 0.05,
        auto_complete: true,
        ..SimConfig::default()
    };
    let mut sim = Simulator::new(&cfg);
    sim.place_funnel_at_node(GridPos::new(7, 5, 5));
    sim.toggle_auto_fill(true);

    for _ in 0..400 {
        sim.update(0.1);
        if sim.is_complete() {
            break;
        }
    }
    assert!(sim.is_complete());
    assert!(sim.funnels().is_empty());
    assert_eq!(sim.active_agent_count(), 0);
    assert!(sim.solidified_count() >= 4);
}

#[test]
fn s27_orientation_models_frames_and_sensing() {
    // Check frame invariants for all 4 OrientationModel values across 24 spawned particles.
    for (model, expect_yaw0, expect_chi1, expect_z1) in [
        (OrientationModel::Full, true, true, true),
        (OrientationModel::Direction, true, false, true),
        // Chirality: proper rotations only (chirality * z_sign == +1), so both signs occur.
        (OrientationModel::Chirality, false, false, false),
        (OrientationModel::None, false, false, false),
    ] {
        let mut sim = Simulator::new(&SimConfig {
            seed: 99,
            orientation: model,
            ..SimConfig::default()
        });
        let mut saw_non_identity_yaw = false;
        let mut saw_neg_chi = false;
        let mut saw_neg_z = false;
        for i in 0..24 {
            let id = sim
                .spawn_agent_at(GridPos::new(i % 6, 4 + i / 6, 5))
                .expect("spawn");
            let frame = sim.agent(id).unwrap().frame;
            assert!(frame.yaw < 3, "yaw counts thirds of a turn");
            if matches!(model, OrientationModel::Chirality) {
                assert!(
                    frame.is_proper_rotation(),
                    "Chirality shares a handedness: {frame:?} must be a rotation"
                );
            }
            if expect_yaw0 {
                assert_eq!(frame.yaw, 0, "{model:?} must preserve yaw == 0");
            }
            if expect_chi1 {
                assert_eq!(
                    frame.chirality, 1,
                    "{model:?} must preserve chirality == +1"
                );
            }
            if expect_z1 {
                assert_eq!(frame.z_sign, 1, "{model:?} must preserve z_sign == +1");
            }
            if frame.yaw != 0 {
                saw_non_identity_yaw = true;
            }
            if frame.chirality == -1 {
                saw_neg_chi = true;
            }
            if frame.z_sign == -1 {
                saw_neg_z = true;
            }
        }
        if !expect_yaw0 {
            assert!(saw_non_identity_yaw, "{model:?} should vary yaw");
        }
        if !expect_chi1 {
            assert!(saw_neg_chi, "{model:?} should vary chirality");
        }
        if !expect_z1 {
            assert!(saw_neg_z, "{model:?} should vary z_sign");
        }
    }

    // Verify sense_agent_neighbors maps global neighbor occupancy into the particle's local port.
    let mut sim = Simulator::new(&SimConfig {
        seed: 123,
        orientation: OrientationModel::None,
        ..SimConfig::default()
    });
    let a = sim.spawn_agent_at(GridPos::new(6, 5, 5)).expect("a");
    let nbr_pos = hcp_neighbors(GridPos::new(6, 5, 5))[0]; // global port 0
    let b = sim.spawn_agent_at(nbr_pos).expect("b");
    let frame_a = sim.agent(a).unwrap().frame;
    let expected_local_port = frame_a.global_to_local_port(0);
    let view = sim.sense_agent_neighbors(a).expect("view");
    assert_eq!(view[expected_local_port].occupant, Some(b));
    assert_eq!(view[expected_local_port].global_port, 0);
}

#[test]
fn s27_orientation_produces_distinct_deterministic_runs() {
    let run_with = |orientation: OrientationModel| {
        let cfg = SimConfig {
            seed: 42,
            orientation,
            scheduler: SchedulerMode::Synchronous,
            shape: ShapePreset::SimplyConnectedBox,
            ..SimConfig::default()
        };
        let mut sim = Simulator::new(&cfg);
        let f = sim.default_funnel_pos();
        sim.place_funnel_at_node(f);
        sim.toggle_auto_fill(true);
        for _ in 0..80 {
            sim.update(0.1);
        }
        let positions: Vec<GridPos> = sim.active_agents().map(|a| a.pos()).collect();
        (sim.solidified_count(), positions)
    };

    let full_a = run_with(OrientationModel::Full);
    let full_b = run_with(OrientationModel::Full);
    assert_eq!(full_a, full_b, "determinism check");

    let none_a = run_with(OrientationModel::None);
    let none_b = run_with(OrientationModel::None);
    assert_eq!(none_a, none_b, "OrientationModel::None determinism check");
    assert_ne!(
        full_a, none_a,
        "disoriented frames should diverge from global Full orientation"
    );
}

#[test]
fn s28_sequential_activates_one_particle_per_round() {
    let mut cells = Vec::new();
    for x in 3..=9 {
        for y in 2..=6 {
            cells.push([x, y, 5]);
        }
    }
    let mut sim = Simulator::new(&SimConfig {
        seed: 5,
        cavity_cells: Some(cells),
        scheduler: SchedulerMode::Sequential,
        ..SimConfig::default()
    });
    for x in 4..=7 {
        sim.spawn_agent_at(GridPos::new(x, 6, 5)).expect("spawn");
    }

    for r in 1..=6u64 {
        let activated = sim.step_discrete();
        assert_eq!(activated, 1);
        assert_eq!(sim.scheduler_rounds(), r);
        assert_eq!(sim.scheduler_activations(), r);
    }
}

#[test]
fn s28_synchronous_resolves_target_conflicts_deterministically() {
    // Two particles at (5, 4, 5) and (7, 4, 5) both only able to move into (6, 4, 5).
    let cfg = SimConfig {
        seed: 10,
        cavity_cells: Some(vec![[5, 4, 5], [6, 4, 5], [7, 4, 5]]),
        scheduler: SchedulerMode::Synchronous,
        ..SimConfig::default()
    };
    let mut sim = Simulator::new(&cfg);
    let a0 = sim.spawn_agent_at(GridPos::new(5, 4, 5)).expect("a0");
    let a1 = sim.spawn_agent_at(GridPos::new(7, 4, 5)).expect("a1");

    let activated = sim.step_discrete();
    assert_eq!(activated, 2);
    assert_eq!(sim.conflict_aborts(), 1);
    // Lowest ID (a0) wins (6, 4, 5); a1 stays at (7, 4, 5).
    assert_eq!(sim.agent(a0).unwrap().pos(), GridPos::new(6, 4, 5));
    assert_eq!(sim.agent(a1).unwrap().pos(), GridPos::new(7, 4, 5));
}

#[test]
fn s28_weak_async_conflicts_vs_strong_async_atomic() {
    let cells = vec![[5, 4, 5], [6, 4, 5], [7, 4, 5]];

    let mut weak = Simulator::new(&SimConfig {
        seed: 10,
        cavity_cells: Some(cells.clone()),
        scheduler: SchedulerMode::WeakAsync,
        ..SimConfig::default()
    });
    weak.spawn_agent_at(GridPos::new(5, 4, 5)).expect("w0");
    weak.spawn_agent_at(GridPos::new(7, 4, 5)).expect("w1");
    // Tick 1: both particles look (a peer joins a lone pick) at the same configuration.
    let w_act = weak.step_discrete();
    assert_eq!(w_act, 2);
    assert_eq!(weak.conflict_aborts(), 0, "a Look alone moves nothing");
    // Tick 2: the pending moves are carried out; the second finds the target taken.
    weak.step_discrete();
    assert_eq!(
        weak.conflict_aborts(),
        1,
        "WeakAsync stale snapshot should trigger a target conflict abort"
    );

    let mut strong = Simulator::new(&SimConfig {
        seed: 10,
        cavity_cells: Some(cells),
        scheduler: SchedulerMode::StrongAsync,
        ..SimConfig::default()
    });
    strong.spawn_agent_at(GridPos::new(5, 4, 5)).expect("s0");
    strong.spawn_agent_at(GridPos::new(7, 4, 5)).expect("s1");
    strong.step_discrete();
    strong.step_discrete();
    assert_eq!(
        strong.conflict_aborts(),
        0,
        "StrongAsync atomic activations never suffer stale-snapshot conflict aborts"
    );
    assert!(strong.scheduler_activations() >= 2);
}

#[test]
fn s28_all_schedulers_deterministic() {
    for mode in [
        SchedulerMode::Sequential,
        SchedulerMode::Synchronous,
        SchedulerMode::WeakAsync,
        SchedulerMode::StrongAsync,
    ] {
        let run = || {
            let mut sim = Simulator::new(&SimConfig {
                seed: 37,
                scheduler: mode,
                shape: ShapePreset::SimplyConnectedBox,
                ..SimConfig::default()
            });
            let f = sim.default_funnel_pos();
            sim.place_funnel_at_node(f);
            sim.toggle_auto_fill(true);
            for _ in 0..60 {
                sim.update(0.1);
            }
            (
                sim.solidified_count(),
                sim.active_agent_count(),
                sim.telemetry(),
                sim.active_agents().map(|a| a.pos()).collect::<Vec<_>>(),
            )
        };
        let a = run();
        let b = run();
        assert_eq!(a, b, "scheduler {mode:?} must be deterministic");
        assert!(a.2.scheduler_rounds >= 60);
        assert!(a.2.scheduler_activations > 0);
    }
}

#[test]
fn s29_local_message_passing_respects_local_frames() {
    let mut sim = Simulator::new(&SimConfig {
        seed: 77,
        orientation: OrientationModel::None,
        communication: CommunicationModel::Local,
        ..SimConfig::default()
    });
    let p_a = GridPos::new(6, 5, 5);
    let p_b = hcp_neighbors(p_a)[0]; // global port 0 from A -> B, opposite port 3 from B -> A
    let a = sim.spawn_agent_at(p_a).expect("a");
    let b = sim.spawn_agent_at(p_b).expect("b");

    let a_local_to_b = sim.agent(a).unwrap().frame.global_to_local_port(0);
    let b_local_to_a = sim
        .agent(b)
        .unwrap()
        .frame
        .global_to_local_port(hcp_opposite_port(0));

    assert!(sim.set_agent_outbox(a, a_local_to_b, 0xA7));
    sim.step_communication();

    assert_eq!(sim.local_messages_delivered(), 1);
    assert_eq!(sim.agent(b).unwrap().inbox[b_local_to_a], 0xA7);
    let view_b = sim.sense_agent_neighbors(b).unwrap();
    assert_eq!(view_b[b_local_to_a].received_msg, 0xA7);
}

#[test]
fn s29_reconfigurable_circuits_global_planar_and_isolated() {
    // Chain A(5,5,5) - B(6,5,5) - C(7,5,5) in XY plane, plus Z-neighbor Z1 = hcp_neighbors(B)[6],
    // plus disconnected D(12,5,5).
    let p_a = GridPos::new(5, 5, 5);
    let p_b = GridPos::new(6, 5, 5);
    let p_c = GridPos::new(7, 5, 5);
    let p_z = hcp_neighbors(p_b)[6]; // +Z neighbor of B
    let p_d = GridPos::new(12, 5, 5);

    // 1. GlobalAndPlanar: partition 0 spans entire connected component {A, B, C, Z1}, excludes D.
    let mut sim = Simulator::new(&SimConfig {
        seed: 12,
        communication: CommunicationModel::Circuits,
        circuit_pins_per_edge: 2,
        pin_policy: PinConfigPolicy::GlobalAndPlanar,
        ..SimConfig::default()
    });
    let a = sim.spawn_agent_at(p_a).unwrap();
    let b = sim.spawn_agent_at(p_b).unwrap();
    let c = sim.spawn_agent_at(p_c).unwrap();
    let z1 = sim.spawn_agent_at(p_z).unwrap();
    let d = sim.spawn_agent_at(p_d).unwrap();

    sim.set_agent_pending_beeps(a, 1 << 0); // global circuit beep
    sim.step_communication();
    assert!((sim.agent(a).unwrap().received_beeps & 1) != 0);
    assert!((sim.agent(b).unwrap().received_beeps & 1) != 0);
    assert!((sim.agent(c).unwrap().received_beeps & 1) != 0);
    assert!((sim.agent(z1).unwrap().received_beeps & 1) != 0);
    assert_eq!(sim.agent(d).unwrap().received_beeps, 0);
    assert!(sim.circuit_beeps_sent() >= 1);
    assert!(sim.circuit_beeps_received() >= 4);
    assert!(!sim.last_circuits().is_empty());

    // Planar XY beep on partition 1 reaches A, B, C (XY plane), NOT Z1 (bonded along +Z)!
    sim.set_agent_pending_beeps(a, 1 << 1);
    sim.step_communication();
    assert!((sim.agent(a).unwrap().received_beeps & (1 << 1)) != 0);
    assert!((sim.agent(b).unwrap().received_beeps & (1 << 1)) != 0);
    assert!((sim.agent(c).unwrap().received_beeps & (1 << 1)) != 0);
    assert_eq!(sim.agent(z1).unwrap().received_beeps & (1 << 1), 0);

    // 2. Isolated policy: pin connections do not bridge across different ports of B, so
    //    a beep from A on A->B's edge reaches B but NOT C!
    let mut sim_iso = Simulator::new(&SimConfig {
        seed: 12,
        communication: CommunicationModel::Circuits,
        circuit_pins_per_edge: 1,
        pin_policy: PinConfigPolicy::Isolated,
        ..SimConfig::default()
    });
    let ia = sim_iso.spawn_agent_at(p_a).unwrap();
    let ib = sim_iso.spawn_agent_at(p_b).unwrap();
    let ic = sim_iso.spawn_agent_at(p_c).unwrap();
    // Global port 0 (A -> B) under Full identity frame has partition_bit = (0 * 2 + 0) = 0.
    sim_iso.set_agent_pending_beeps(ia, 1 << 0);
    sim_iso.step_communication();
    assert_ne!(sim_iso.agent(ib).unwrap().received_beeps, 0);
    assert_eq!(sim_iso.agent(ic).unwrap().received_beeps, 0);
}

#[test]
fn s30_memory_oblivious_and_constant_bits() {
    // 1. Oblivious: mem_state strictly 0, last_pos always None.
    let mut sim_obl = Simulator::new(&SimConfig {
        seed: 21,
        cavity_cells: Some(vec![[5, 4, 5], [6, 4, 5], [7, 4, 5]]),
        memory: MemoryModel::Oblivious,
        scheduler: SchedulerMode::Sequential,
        ..SimConfig::default()
    });
    let a = sim_obl.spawn_agent_at(GridPos::new(5, 4, 5)).unwrap();
    assert_eq!(sim_obl.set_agent_mem_state(a, 0xFFFF), Some(0));
    assert_eq!(sim_obl.agent(a).unwrap().pref_dir_x, 1);
    assert_eq!(sim_obl.agent(a).unwrap().pref_dir_z, 1);
    sim_obl.step_discrete();
    assert_eq!(sim_obl.agent(a).unwrap().last_pos, None);
    assert_eq!(sim_obl.agent(a).unwrap().mem_state, 0);

    // 2. ConstantBits(3): strictly masked to 3 bits (0..=7).
    let mut sim_c3 = Simulator::new(&SimConfig {
        seed: 21,
        cavity_cells: Some(vec![[5, 4, 5], [6, 4, 5], [7, 4, 5]]),
        memory: MemoryModel::ConstantBits(3),
        scheduler: SchedulerMode::Sequential,
        ..SimConfig::default()
    });
    let b = sim_c3.spawn_agent_at(GridPos::new(5, 4, 5)).unwrap();
    assert_eq!(sim_c3.set_agent_mem_state(b, 0xFFFF), Some(0b111));
    sim_c3.step_discrete();
    assert_eq!(sim_c3.agent(b).unwrap().last_pos, None);
    assert!(sim_c3.agent(b).unwrap().mem_state <= 0b111);

    // 3. ConstantBits(6): encodes back-port in low 4 bits, masked to 6 bits (<= 0x3F), no last_pos.
    let mut sim_c6 = Simulator::new(&SimConfig {
        seed: 21,
        cavity_cells: Some(vec![[5, 4, 5], [6, 4, 5], [7, 4, 5]]),
        memory: MemoryModel::ConstantBits(6),
        scheduler: SchedulerMode::Sequential,
        ..SimConfig::default()
    });
    let c = sim_c6.spawn_agent_at(GridPos::new(5, 4, 5)).unwrap();
    assert_eq!(sim_c6.set_agent_mem_state(c, 0xFFFF), Some(0x3F));
    sim_c6.step_discrete();
    let ag = sim_c6.agent(c).unwrap();
    assert_eq!(ag.last_pos, None);
    assert!(ag.mem_state <= 0x3F);
    assert_ne!(
        ag.mem_state & 0x0F,
        0,
        "should record back-port in low 4 bits"
    );
}

#[test]
fn s30_randomized_algorithm_seeded_determinism_and_divergence() {
    let run = |seed: u32, algorithm: AlgorithmMode| {
        let mut cells = Vec::new();
        for x in 3..=9 {
            for z in 3..=9 {
                cells.push([x, 4, z]);
            }
        }
        let mut sim = Simulator::new(&SimConfig {
            seed,
            cavity_cells: Some(cells),
            algorithm,
            memory: MemoryModel::Oblivious,
            scheduler: SchedulerMode::Sequential,
            ..SimConfig::default()
        });
        let a = sim.spawn_agent_at(GridPos::new(6, 4, 6)).unwrap();
        let mut path = Vec::new();
        for _ in 0..30 {
            sim.step_discrete();
            path.push(sim.agent(a).unwrap().pos());
        }
        (path, sim.random_decisions())
    };

    let (det_path, det_rand) = run(101, AlgorithmMode::Deterministic);
    assert_eq!(det_rand, 0);

    let (r1_path, r1_rand) = run(101, AlgorithmMode::Randomized);
    let (r1_repeat, r1_rand_repeat) = run(101, AlgorithmMode::Randomized);
    assert_eq!(r1_path, r1_repeat, "same seed must replay identically");
    assert_eq!(r1_rand, r1_rand_repeat);
    assert!(r1_rand > 0);

    let (r2_path, _) = run(999, AlgorithmMode::Randomized);
    assert_ne!(r1_path, r2_path, "different seeds should diverge");
    assert_ne!(
        det_path, r1_path,
        "randomized should diverge from deterministic"
    );
}

#[test]
fn s31_shape_presets_and_3d_void_hole_detection() {
    let sim_default = Simulator::new(&SimConfig {
        shape: ShapePreset::DefaultTunnel,
        ..SimConfig::default()
    });
    assert_eq!(sim_default.hole_count(), 0);
    assert!(sim_default.shape_analysis().is_simply_connected);

    let sim_box = Simulator::new(&SimConfig {
        shape: ShapePreset::SimplyConnectedBox,
        ..SimConfig::default()
    });
    assert_eq!(sim_box.hole_count(), 0);
    assert!(sim_box.shape_analysis().is_simply_connected);
    assert!(sim_box.initial_cavity_cells() > 0);

    let sim_ring = Simulator::new(&SimConfig {
        shape: ShapePreset::HollowRing,
        ..SimConfig::default()
    });
    assert_eq!(sim_ring.hole_count(), 1);
    assert!(!sim_ring.shape_analysis().is_simply_connected);
    assert!(!sim_ring.shape_analysis().hole_cells.is_empty());
    assert!(!sim_ring.hole_boundary_cells().is_empty());
    for &bp in sim_ring.hole_boundary_cells() {
        assert!(sim_ring.is_hole_boundary(bp));
    }

    let sim_multi = Simulator::new(&SimConfig {
        shape: ShapePreset::MultiChamberHoles,
        ..SimConfig::default()
    });
    assert_eq!(sim_multi.hole_count(), 2);
    assert!(!sim_multi.shape_analysis().is_simply_connected);

    // Custom sealed 3D bubble: 5x5x5 cavity shell with hollow 3x3x3 interior solid core.
    let mut shell = Vec::new();
    for z in 1..=5 {
        for y in 1..=5 {
            for x in 1..=5 {
                let on_face = x == 1 || x == 5 || y == 1 || y == 5 || z == 1 || z == 5;
                if on_face {
                    shell.push(GridPos::new(x, y, z));
                }
            }
        }
    }
    let analysis = analyze_shape_holes(&shell);
    assert_eq!(analysis.hole_count, 1);
    assert_eq!(analysis.hole_cells.len(), 27);
    assert!(!analysis.is_simply_connected);
}

#[test]
fn s31_connectivity_connected_guard_vs_may_disconnect() {
    // 3-particle horizontal bridge A(5, 5, 5) - B(6, 5, 5) - C(7, 5, 5).
    // Cell (6, 4, 5) is below B; let's verify (6, 4, 5) is NOT adjacent to A or C or check:
    // At y=5 (odd), (5,5,5) has y-1 neighbors (5,4,5) and (6,4,5), while (7,5,5) has (7,4,5) and (8,4,5).
    // Wait: (6, 4, 5) is adjacent to A(5,5,5) but NOT to C(7,5,5)!
    // So moving B from (6,5,5) to (6,4,5) splits {A, B, C} into {A, B} and {C} (2 components)!
    let cells = vec![[5, 5, 5], [6, 5, 5], [7, 5, 5], [6, 4, 5]];

    // 1. Connected policy: must REJECT B moving to (6, 4, 5) so components stay 1.
    let mut sim_conn = Simulator::new(&SimConfig {
        seed: 3,
        block: BlockConfig::default(),
        cavity_cells: Some(cells.clone()),
        scheduler: SchedulerMode::Synchronous,
        connectivity: ConnectivityPolicy::Connected,
        ..SimConfig::default()
    });
    let _a = sim_conn.spawn_agent_at(GridPos::new(5, 5, 5)).unwrap();
    let b = sim_conn.spawn_agent_at(GridPos::new(6, 5, 5)).unwrap();
    let _c = sim_conn.spawn_agent_at(GridPos::new(7, 5, 5)).unwrap();
    assert_eq!(sim_conn.count_particle_components(), 1);
    assert!(!sim_conn.move_preserves_connectivity(b, GridPos::new(6, 4, 5)));

    sim_conn.update(0.1);
    assert_eq!(
        sim_conn.count_particle_components(),
        1,
        "Connected policy must never split a connected component"
    );
    assert_eq!(sim_conn.agent(b).unwrap().pos(), GridPos::new(6, 5, 5));
    assert!(sim_conn.connectivity_rejections() > 0);
    assert_eq!(sim_conn.disconnection_events(), 0);

    // 2. MayDisconnect policy: ALLOWS B to fall to (6, 4, 5) and tracks component count = 2.
    let cells_keep_active = vec![[5, 5, 5], [6, 5, 5], [7, 5, 5], [6, 4, 5], [6, 3, 5]];
    let mut sim_may = Simulator::new(&SimConfig {
        seed: 3,
        block: BlockConfig::default(),
        cavity_cells: Some(cells_keep_active),
        scheduler: SchedulerMode::Synchronous,
        connectivity: ConnectivityPolicy::MayDisconnect,
        ..SimConfig::default()
    });
    // Spawn B first (id = 0) so B wins the synchronous contention for (6, 4, 5).
    let bm = sim_may.spawn_agent_at(GridPos::new(6, 5, 5)).unwrap();
    let _ = sim_may.spawn_agent_at(GridPos::new(5, 5, 5)).unwrap();
    let _ = sim_may.spawn_agent_at(GridPos::new(7, 5, 5)).unwrap();
    assert_eq!(sim_may.count_particle_components(), 1);
    sim_may.update(0.1);
    assert_eq!(sim_may.agent(bm).unwrap().state, AgentState::Contracted);
    assert_eq!(sim_may.agent(bm).unwrap().pos(), GridPos::new(6, 4, 5));
    assert_eq!(sim_may.count_particle_components(), 2);
    assert_eq!(sim_may.max_component_count(), 2);
    assert!(sim_may.disconnection_events() >= 1);
}

#[test]
fn serde_defaults_preserve_parity_flag() {
    let default_cfg: SimConfig = serde_json::from_str("{}").expect("default json");
    assert!(default_cfg.uses_default_assumptions());

    let custom_cfg: SimConfig = serde_json::from_str(
        r#"{
            "detect_trapped": true,
            "auto_complete": true,
            "orientation": "chirality",
            "scheduler": "weak",
            "communication": "circuits",
            "pin_policy": "all_connected",
            "memory": {"constant_bits": 5},
            "algorithm": "randomized",
            "shape": "hollow_ring",
            "connectivity": "may-disconnect"
        }"#,
    )
    .expect("custom json");
    assert!(!custom_cfg.uses_default_assumptions());
    assert!(custom_cfg.detect_trapped);
    assert!(custom_cfg.auto_complete);
    assert_eq!(custom_cfg.orientation, OrientationModel::Chirality);
    assert_eq!(custom_cfg.scheduler, SchedulerMode::WeakAsync);
    assert_eq!(custom_cfg.communication, CommunicationModel::Circuits);
    assert_eq!(custom_cfg.pin_policy, PinConfigPolicy::AllConnected);
    assert_eq!(custom_cfg.memory, MemoryModel::ConstantBits(5));
    assert_eq!(custom_cfg.algorithm, AlgorithmMode::Randomized);
    assert_eq!(custom_cfg.shape, ShapePreset::HollowRing);
    assert_eq!(custom_cfg.connectivity, ConnectivityPolicy::MayDisconnect);
}
