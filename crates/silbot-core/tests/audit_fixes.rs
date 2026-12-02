//! Regression tests for the independent audit of the 3D simulator (findings 1-10): request
//! bounds, single solidification, connectivity of every occupancy transition, communication
//! bonds, trap detection, HCP frames, HCP-only discrete moves, epochs, memory bounds and
//! pins, and HCP adjacency in the hole analysis.

use silbot_core::comm::partition_bit_for_pin;
use silbot_core::config::{
    validate_request, MAX_BLOCK_DIM, MAX_CAVITY_CELLS, MAX_COORD_ABS, MAX_FUNNELS,
};
use silbot_core::lattice::grid_to_world;
use silbot_core::rng::Rng;
use silbot_core::{
    analyze_shape_holes, hcp_neighbors, AlgorithmMode, BlockConfig, CommunicationModel,
    ConnectivityPolicy, GridPos, LocalFrame, MemoryModel, OrientationModel, PinConfigPolicy,
    SchedulerMode, ShapePreset, SimConfig, Simulator, HCP_NEIGHBOR_COUNT,
};
use std::collections::{BTreeMap, BTreeSet};

// ---------------------------------------------------------------- 1. request bounds

#[test]
fn request_validation_refuses_extreme_geometry_before_allocating() {
    let ok = SimConfig::default();
    assert!(validate_request(&ok, &[GridPos::new(7, 10, 0)], Some(0.1)).is_ok());

    let with_block = |width, height, depth| SimConfig {
        block: BlockConfig {
            width,
            height,
            depth,
        },
        ..SimConfig::default()
    };
    // Negative, zero and huge block sides.
    assert!(validate_request(&with_block(-4, 12, 30), &[], None).is_err());
    assert!(validate_request(&with_block(14, 0, 30), &[], None).is_err());
    assert!(validate_request(&with_block(i32::MAX, 12, 30), &[], None).is_err());
    assert!(validate_request(&with_block(MAX_BLOCK_DIM + 1, 12, 30), &[], None).is_err());
    // Each side allowed, the volume not (the padded grid would hold over MAX_GRID_CELLS).
    assert!(validate_request(
        &with_block(MAX_BLOCK_DIM, MAX_BLOCK_DIM, MAX_BLOCK_DIM),
        &[],
        None
    )
    .is_err());

    // Far cavity cells: no i32 overflow of the padded bounds, no giant box.
    let far = |cells: Vec<[i32; 3]>| SimConfig {
        cavity_cells: Some(cells),
        ..SimConfig::default()
    };
    assert!(validate_request(&far(vec![[i32::MAX, 0, 0]]), &[], None).is_err());
    assert!(validate_request(&far(vec![[i32::MIN, 0, 0]]), &[], None).is_err());
    assert!(validate_request(&far(vec![[MAX_COORD_ABS + 1, 0, 0]]), &[], None).is_err());
    assert!(validate_request(&far(vec![[0, 0, 0], [60_000, 60_000, 60_000]]), &[], None).is_err());
    assert!(validate_request(&far(vec![[5, 4, 5], [5, 5, 5]]), &[], None).is_ok());
    // Too many cavity cells, too many funnels.
    assert!(validate_request(&far(vec![[5, 4, 5]; MAX_CAVITY_CELLS + 1]), &[], None).is_err());
    assert!(validate_request(&ok, &vec![GridPos::new(7, 10, 0); MAX_FUNNELS + 1], None).is_err());
    assert!(validate_request(&ok, &[GridPos::new(i32::MAX, 0, 0)], None).is_err());
    assert!(validate_request(&ok, &[GridPos::new(0, 0, 90_000)], None).is_err());
    // The step length.
    for dt in [f64::NAN, 0.0, -0.1, f64::INFINITY, f64::NEG_INFINITY] {
        assert!(validate_request(&ok, &[], Some(dt)).is_err(), "dt {dt}");
    }
    assert!(validate_request(&ok, &[], Some(0.001)).is_ok());
}

#[test]
fn simulator_refuses_what_validation_refuses_and_never_grows_past_the_limit() {
    let bad = SimConfig {
        cavity_cells: Some(vec![[i32::MAX, i32::MAX, i32::MAX]]),
        ..SimConfig::default()
    };
    assert!(Simulator::try_new(&bad).is_err());
    assert!(Simulator::try_new(&SimConfig::default()).is_ok());

    // Placing a funnel or a particle far outside the grid is refused, not allocated.
    let mut sim = Simulator::new(&SimConfig::default());
    assert!(!sim.place_funnel_at_node(GridPos::new(i32::MAX - 8, 0, 0)));
    assert!(!sim.place_funnel_at_node(GridPos::new(0, 5_000, 5_000)));
    assert!(sim.funnels().is_empty());
    assert!(sim
        .spawn_agent_at(GridPos::new(2_000_000_000, 0, 0))
        .is_none());
    // A funnel a little outside the block still grows the grid.
    assert!(sim.place_funnel_at_node(GridPos::new(20, 14, 33)));
}

// ------------------------------------------------------- 2. one solidification per cell

#[test]
fn a_cell_is_solidified_once_when_a_particle_expands_into_a_solidified_mouth() {
    // A column cavity under a funnel. Two injections in a row: the second pushes the first
    // away from the mouth and expands a new particle into the mouth while the first still
    // holds it. The first is solidified there (forced), then the second must not complete
    // its expansion into the solid cell and be solidified on it a second time.
    let cells: Vec<[i32; 3]> = (0..=9).map(|y| [5, y, 5]).collect();
    let mut sim = Simulator::new(&SimConfig {
        seed: 3,
        cavity_cells: Some(cells),
        solidify_queue_interval: 5.0,
        ..SimConfig::default()
    });
    assert!(sim.place_funnel_at_node(GridPos::new(5, 9, 5)));
    sim.inject_all_funnels();
    sim.inject_all_funnels();
    assert_eq!(sim.active_agent_count(), 2);

    sim.force_solidify_all();
    assert_eq!(sim.process_solidify_queue(5.0), 1);
    for _ in 0..80 {
        sim.update(0.1);
    }
    for _ in 0..80 {
        sim.update(0.1);
    }

    let positions = sim.solidified_world_positions();
    let unique: BTreeSet<[i32; 3]> = positions
        .iter()
        .map(|p| {
            [
                (p[0] * 1000.0) as i32,
                (p[1] * 1000.0) as i32,
                (p[2] * 1000.0) as i32,
            ]
        })
        .collect();
    assert_eq!(
        unique.len(),
        positions.len(),
        "a coordinate was solidified twice: {positions:?}"
    );
    assert_eq!(sim.solidified_count(), positions.len());
    assert_eq!(sim.active_agent_count(), 0);
}

// ----------------------------------------------- 3. connectivity of every transition

fn line_of_three(scheduler: SchedulerMode, connectivity: ConnectivityPolicy) -> (Simulator, u32) {
    let cells = vec![[5, 5, 5], [6, 5, 5], [7, 5, 5]];
    let mut sim = Simulator::new(&SimConfig {
        seed: 9,
        cavity_cells: Some(cells),
        scheduler,
        connectivity,
        detect_trapped: true,
        trapped_scan_interval: 0.2,
        ..SimConfig::default()
    });
    // The middle particle first, so that it has the lowest id and is the scan's first pick.
    let middle = sim.spawn_agent_at(GridPos::new(6, 5, 5)).expect("middle");
    sim.spawn_agent_at(GridPos::new(5, 5, 5)).expect("left");
    sim.spawn_agent_at(GridPos::new(7, 5, 5)).expect("right");
    assert_eq!(sim.count_particle_components(), 1);
    (sim, middle)
}

#[test]
fn connected_policy_never_splits_three_particles_in_a_line_under_any_scheduler() {
    for scheduler in [
        SchedulerMode::Synchronous,
        SchedulerMode::WeakAsync,
        SchedulerMode::StrongAsync,
    ] {
        let (mut sim, _middle) = line_of_three(scheduler, ConnectivityPolicy::Connected);
        for step in 0..60 {
            sim.update(0.1);
            assert!(
                sim.count_particle_components() <= 1,
                "{scheduler:?} step {step}: the configuration split"
            );
        }
        // The trapped scan keeps solidifying, but never the bridge first.
        assert_eq!(sim.solidified_count(), 3, "{scheduler:?}");
        assert_eq!(sim.active_agent_count(), 0, "{scheduler:?}");
        assert_eq!(sim.max_component_count(), 1, "{scheduler:?}");
        assert!(
            sim.connectivity_rejections() >= 1,
            "{scheduler:?}: the bridge's solidification should have been refused"
        );
        assert!(sim.telemetry().endpoint_connected);
    }
}

#[test]
fn may_disconnect_records_whether_the_endpoint_is_connected() {
    for scheduler in [
        SchedulerMode::Synchronous,
        SchedulerMode::WeakAsync,
        SchedulerMode::StrongAsync,
    ] {
        let (mut sim, _middle) = line_of_three(scheduler, ConnectivityPolicy::MayDisconnect);
        assert!(sim.telemetry().endpoint_connected, "{scheduler:?}: start");
        let mut saw_split = false;
        for _ in 0..60 {
            sim.update(0.1);
            let t = sim.telemetry();
            assert_eq!(t.endpoint_connected, t.component_count <= 1);
            if t.component_count > 1 {
                saw_split = true;
                assert!(!t.endpoint_connected);
            }
        }
        // Solidifying the bridge first splits the two ends: allowed, and recorded.
        assert!(saw_split, "{scheduler:?}: the bridge solidifies first here");
        assert!(sim.max_component_count() >= 2);
        assert!(sim.disconnection_events() >= 1);
        assert!(
            sim.telemetry().endpoint_connected,
            "all solidified: nothing left"
        );
    }
}

#[test]
fn connected_policy_refuses_a_spawn_that_touches_nothing() {
    let mut sim = Simulator::new(&SimConfig {
        seed: 2,
        connectivity: ConnectivityPolicy::Connected,
        ..SimConfig::default()
    });
    assert!(sim.spawn_agent_at(GridPos::new(6, 5, 5)).is_some());
    assert!(sim.spawn_agent_at(GridPos::new(7, 5, 5)).is_some());
    assert!(
        sim.spawn_agent_at(GridPos::new(11, 5, 5)).is_none(),
        "a particle that touches no other would be a second component"
    );
    assert_eq!(sim.count_particle_components(), 1);
    assert_eq!(sim.connectivity_rejections(), 1);
}

// ------------------------------------------------------------- 5. trap detection

#[test]
fn a_top_layer_particle_with_only_a_side_cell_free_is_trapped_and_gets_solidified() {
    // (7, 10, 29): the trench column on the top layer, and the block ends at z = 29, so the
    // movement rule has no exit; the free cavity cell (6, 10, 29) beside it is not one.
    let cfg = SimConfig {
        seed: 5,
        cavity_cells: Some(vec![[7, 10, 29], [6, 10, 29]]),
        detect_trapped: true,
        trapped_scan_interval: 0.2,
        ..SimConfig::default()
    };
    let mut sim = Simulator::new(&cfg);
    let id = sim.spawn_agent_at(GridPos::new(7, 10, 29)).expect("spawn");
    assert!(sim.check_trapped(id));
    for _ in 0..10 {
        sim.update(0.1);
    }
    assert_eq!(sim.solidified_count(), 1);
    assert_eq!(sim.active_agent_count(), 0);

    // One cell short of the trench column the same particle does have an exit: the trench step.
    let mut moving = Simulator::new(&cfg);
    let id = moving
        .spawn_agent_at(GridPos::new(6, 10, 29))
        .expect("spawn");
    assert!(!moving.check_trapped(id));
}

// --------------------------------------------------------------- 6. HCP frames

fn all_frames() -> Vec<LocalFrame> {
    let mut frames = Vec::new();
    for yaw in 0..3u8 {
        for chirality in [1i8, -1] {
            for z_sign in [1i8, -1] {
                frames.push(LocalFrame {
                    yaw,
                    chirality,
                    z_sign,
                });
            }
        }
    }
    frames
}

/// `adj[a][b]`: the neighbours of site `pos` in ports `a` and `b` are themselves neighbours.
fn port_adjacency(pos: GridPos) -> [[bool; HCP_NEIGHBOR_COUNT]; HCP_NEIGHBOR_COUNT] {
    let n = hcp_neighbors(pos);
    let mut adj = [[false; HCP_NEIGHBOR_COUNT]; HCP_NEIGHBOR_COUNT];
    for a in 0..HCP_NEIGHBOR_COUNT {
        let around_a = hcp_neighbors(n[a]);
        for b in 0..HCP_NEIGHBOR_COUNT {
            adj[a][b] = a != b && around_a.contains(&n[b]);
        }
    }
    adj
}

fn permutation(frame: LocalFrame) -> [usize; HCP_NEIGHBOR_COUNT] {
    std::array::from_fn(|p| frame.local_to_global_port(p))
}

fn preserves_adjacency(
    perm: &[usize; HCP_NEIGHBOR_COUNT],
    adj: &[[bool; HCP_NEIGHBOR_COUNT]; HCP_NEIGHBOR_COUNT],
) -> bool {
    (0..HCP_NEIGHBOR_COUNT)
        .all(|a| (0..HCP_NEIGHBOR_COUNT).all(|b| adj[a][b] == adj[perm[a]][perm[b]]))
}

/// Sites of the four parity classes (y odd/even, z odd/even), away from the origin.
fn sites() -> Vec<GridPos> {
    let mut v = Vec::new();
    for y in [4, 5] {
        for z in [4, 5] {
            v.push(GridPos::new(6, y, z));
        }
    }
    v
}

fn det3(m: [[f64; 3]; 3]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

/// The determinant of the linear map that sends the direction of port `p` to the direction of
/// port `perm[p]` at `site`, and the largest error with which one map does that for all 12.
fn geometric_determinant(site: GridPos, perm: &[usize; HCP_NEIGHBOR_COUNT]) -> (f64, f64) {
    let w0 = grid_to_world(site.x, site.y, site.z);
    let dir: Vec<[f64; 3]> = hcp_neighbors(site)
        .iter()
        .map(|p| {
            let w = grid_to_world(p.x, p.y, p.z);
            [w.x - w0.x, w.y - w0.y, w.z - w0.z]
        })
        .collect();
    let cols = |ports: [usize; 3]| -> [[f64; 3]; 3] {
        let mut m = [[0.0; 3]; 3];
        for (c, &p) in ports.iter().enumerate() {
            for r in 0..3 {
                m[r][c] = dir[p][r];
            }
        }
        m
    };
    let basis = [0usize, 1, 6];
    let v = cols(basis);
    let w = cols([perm[0], perm[1], perm[6]]);
    let dv = det3(v);
    // M = W V^-1, by Cramer's rule column by column.
    let mut inv_v = [[0.0; 3]; 3];
    for (r, row) in inv_v.iter_mut().enumerate() {
        for (c, cell) in row.iter_mut().enumerate() {
            let (r1, r2) = ((c + 1) % 3, (c + 2) % 3);
            let (c1, c2) = ((r + 1) % 3, (r + 2) % 3);
            *cell = (v[r1][c1] * v[r2][c2] - v[r1][c2] * v[r2][c1]) / dv;
        }
    }
    let mut m = [[0.0; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            for k in 0..3 {
                m[r][c] += w[r][k] * inv_v[k][c];
            }
        }
    }
    let mut err: f64 = 0.0;
    for (p, d) in dir.iter().enumerate() {
        for r in 0..3 {
            let img: f64 = (0..3).map(|k| m[r][k] * d[k]).sum();
            err = err.max((img - dir[perm[p]][r]).abs());
        }
    }
    (det3(m), err)
}

#[test]
fn every_local_frame_is_a_lattice_symmetry_on_both_layer_parities() {
    for frame in all_frames() {
        let perm = permutation(frame);
        let mut seen = [false; HCP_NEIGHBOR_COUNT];
        for &g in &perm {
            assert!(!seen[g], "{frame:?} is not a permutation");
            seen[g] = true;
        }
        for site in sites() {
            assert!(
                preserves_adjacency(&perm, &port_adjacency(site)),
                "{frame:?} breaks the neighbour adjacencies at {site:?}"
            );
            // It is also one rigid motion of the whole neighbourhood, of determinant
            // chirality * z_sign.
            let (det, err) = geometric_determinant(site, &perm);
            assert!(err < 1e-9, "{frame:?} at {site:?}: not linear (err {err})");
            let want = f64::from(frame.chirality) * f64::from(frame.z_sign);
            assert!(
                (det - want).abs() < 1e-9,
                "{frame:?} at {site:?}: det {det}"
            );
            assert_eq!(frame.is_proper_rotation(), want > 0.0);
        }
    }
}

/// Every permutation of the 12 ports that preserves all neighbour adjacencies at an even-layer
/// site and at an odd-layer site.
fn enumerate_symmetries() -> BTreeSet<[usize; HCP_NEIGHBOR_COUNT]> {
    let adj_even = port_adjacency(GridPos::new(6, 4, 4));
    let adj_odd = port_adjacency(GridPos::new(6, 4, 5));
    let mut found = BTreeSet::new();
    let mut perm = [usize::MAX; HCP_NEIGHBOR_COUNT];
    let mut used = [false; HCP_NEIGHBOR_COUNT];
    fn dfs(
        i: usize,
        perm: &mut [usize; HCP_NEIGHBOR_COUNT],
        used: &mut [bool; HCP_NEIGHBOR_COUNT],
        adjs: [&[[bool; HCP_NEIGHBOR_COUNT]; HCP_NEIGHBOR_COUNT]; 2],
        out: &mut BTreeSet<[usize; HCP_NEIGHBOR_COUNT]>,
    ) {
        if i == HCP_NEIGHBOR_COUNT {
            out.insert(*perm);
            return;
        }
        for c in 0..HCP_NEIGHBOR_COUNT {
            if used[c] {
                continue;
            }
            if adjs
                .iter()
                .all(|adj| (0..i).all(|j| adj[i][j] == adj[c][perm[j]]))
            {
                perm[i] = c;
                used[c] = true;
                dfs(i + 1, perm, used, adjs, out);
                used[c] = false;
            }
        }
    }
    dfs(0, &mut perm, &mut used, [&adj_even, &adj_odd], &mut found);
    found
}

#[test]
fn the_local_frames_are_exactly_the_hcp_neighbourhood_symmetries() {
    let all = enumerate_symmetries();
    assert_eq!(all.len(), 12, "the HCP site group has order 12 (D3h)");
    let frames: BTreeSet<[usize; HCP_NEIGHBOR_COUNT]> =
        all_frames().into_iter().map(permutation).collect();
    assert_eq!(
        frames, all,
        "frames and enumerated symmetries must coincide"
    );
    // The old 60-degree "yaw" is not a symmetry: yaw counts thirds of a turn now.
    for frame in all_frames() {
        let aliased = LocalFrame {
            yaw: frame.yaw + 3,
            ..frame
        };
        assert_eq!(permutation(aliased), permutation(frame));
    }
}

#[test]
fn every_sampled_frame_preserves_adjacencies_and_chirality_keeps_handedness() {
    let mut rng = Rng::new(2024);
    let mut distinct: BTreeMap<String, BTreeSet<[usize; HCP_NEIGHBOR_COUNT]>> = BTreeMap::new();
    for model in [
        OrientationModel::Full,
        OrientationModel::Direction,
        OrientationModel::Chirality,
        OrientationModel::None,
    ] {
        for _ in 0..400 {
            let frame = LocalFrame::sample(model, &mut rng);
            let perm = permutation(frame);
            for site in sites() {
                assert!(
                    preserves_adjacency(&perm, &port_adjacency(site)),
                    "{model:?}: {frame:?} breaks adjacencies at {site:?}"
                );
                let (det, _) = geometric_determinant(site, &perm);
                match model {
                    OrientationModel::Chirality => {
                        assert!(
                            det > 0.0,
                            "{model:?}: {frame:?} is a reflection (det {det})"
                        );
                    }
                    OrientationModel::Direction => {
                        assert_eq!((frame.yaw, frame.z_sign), (0, 1), "the axis is shared");
                    }
                    OrientationModel::Full => assert_eq!(frame, LocalFrame::identity()),
                    OrientationModel::None => {}
                }
            }
            distinct
                .entry(format!("{model:?}"))
                .or_default()
                .insert(perm);
        }
    }
    assert_eq!(distinct["Full"].len(), 1);
    assert_eq!(
        distinct["Direction"].len(),
        2,
        "identity and the vertical mirror"
    );
    assert_eq!(
        distinct["Chirality"].len(),
        6,
        "the 6 proper rotations of D3h"
    );
    assert_eq!(distinct["None"].len(), 12, "all 12 symmetries");
}

// ------------------------------------- 7. discrete moves stay on the 12 HCP neighbours

#[test]
fn discrete_modes_never_leave_the_12_hcp_neighbours() {
    // (5, 4, 5) and (5, 3, 6) are not neighbours: a y-1, z+1 step from an odd-z site is not
    // a lattice step. The legacy continuous demo takes it; the discrete modes must not.
    let from = GridPos::new(5, 4, 5);
    let to = GridPos::new(5, 3, 6);
    assert!(!hcp_neighbors(from).contains(&to));

    for scheduler in [
        SchedulerMode::Sequential,
        SchedulerMode::Synchronous,
        SchedulerMode::WeakAsync,
        SchedulerMode::StrongAsync,
    ] {
        let mut sim = Simulator::new(&SimConfig {
            seed: 4,
            cavity_cells: Some(vec![[5, 4, 5], [5, 3, 6]]),
            scheduler,
            ..SimConfig::default()
        });
        let id = sim.spawn_agent_at(from).expect("spawn");
        for _ in 0..30 {
            sim.update(0.1);
            if let Some(a) = sim.agent(id) {
                assert_ne!(a.pos(), to, "{scheduler:?} jumped to a non-neighbour");
            }
        }
    }

    // Legacy continuous mode is untouched: the same cavity is walked through the diagonal fall.
    let mut sim = Simulator::new(&SimConfig {
        seed: 4,
        cavity_cells: Some(vec![[5, 4, 5], [5, 3, 6]]),
        ..SimConfig::default()
    });
    let id = sim.spawn_agent_at(from).expect("spawn");
    // A funnel whose mouth is `from`: injecting pushes the particle along its legacy route.
    assert!(sim.place_funnel_at_node(GridPos::new(5, 3, 5)));
    sim.inject_all_funnels();
    let mut reached = false;
    for _ in 0..40 {
        sim.update(0.1);
        reached |= sim.agent(id).is_some_and(|a| a.pos() == to);
    }
    assert!(
        reached,
        "the continuous demo keeps its Cartesian diagonal fall"
    );
}

#[test]
fn every_discrete_step_of_a_full_run_is_a_hcp_neighbour_step() {
    for scheduler in [
        SchedulerMode::Sequential,
        SchedulerMode::Synchronous,
        SchedulerMode::WeakAsync,
        SchedulerMode::StrongAsync,
    ] {
        for orientation in [OrientationModel::Full, OrientationModel::None] {
            let mut sim = Simulator::new(&SimConfig {
                seed: 17,
                scheduler,
                orientation,
                shape: ShapePreset::SimplyConnectedBox,
                ..SimConfig::default()
            });
            let f = sim.default_funnel_pos();
            sim.place_funnel_at_node(f);
            sim.toggle_auto_fill(true);
            let mut last: BTreeMap<u32, GridPos> = BTreeMap::new();
            for _ in 0..150 {
                sim.update(0.1);
                for (id, a) in sim.active_agent_entries() {
                    let now = a.pos();
                    if let Some(&before) = last.get(&id) {
                        assert!(
                            before == now || hcp_neighbors(before).contains(&now),
                            "{scheduler:?}/{orientation:?}: #{id} {before:?} -> {now:?}"
                        );
                    }
                    last.insert(id, now);
                }
            }
            assert!(!last.is_empty());
        }
    }
}

// ------------------------------------------------------------- 8. epochs vs ticks

fn pocket(scheduler: SchedulerMode) -> Simulator {
    let mut cells = Vec::new();
    for x in 3..=9 {
        for z in 3..=5 {
            cells.push([x, 4, z]);
        }
    }
    let mut sim = Simulator::new(&SimConfig {
        seed: 6,
        cavity_cells: Some(cells),
        scheduler,
        ..SimConfig::default()
    });
    for x in [4, 6, 8] {
        sim.spawn_agent_at(GridPos::new(x, 4, 4)).expect("spawn");
    }
    sim
}

#[test]
fn epochs_are_full_coverage_not_ticks() {
    // Synchronous: every round activates everyone, so every round is one epoch.
    let mut sync = pocket(SchedulerMode::Synchronous);
    for _ in 0..10 {
        sync.step_discrete();
    }
    let t = sync.telemetry();
    assert_eq!((t.scheduler_rounds, t.scheduler_epochs), (10, 10));

    // Sequential: one particle a tick, so an epoch is a whole cycle of the 3.
    let mut seq = pocket(SchedulerMode::Sequential);
    for _ in 0..12 {
        seq.step_discrete();
    }
    let t = seq.telemetry();
    assert_eq!(t.scheduler_rounds, 12);
    assert_eq!(t.scheduler_epochs, 4);

    // Asynchronous: a tick activates a subset, so ticks outnumber epochs, and an epoch needs
    // everyone, so there is at least one in a few ticks.
    for scheduler in [SchedulerMode::StrongAsync, SchedulerMode::WeakAsync] {
        let mut sim = pocket(scheduler);
        for _ in 0..40 {
            sim.step_discrete();
        }
        let t = sim.telemetry();
        assert_eq!(t.scheduler_rounds, 40);
        assert!(t.scheduler_epochs >= 1, "{scheduler:?}: {t:?}");
        assert!(
            t.scheduler_epochs < t.scheduler_rounds,
            "{scheduler:?}: epochs must not be counted as ticks"
        );
        assert!(t.scheduler_activations >= t.scheduler_epochs * 3);
    }
}

#[test]
fn weak_async_look_and_act_overlap_across_ticks_and_strong_async_is_atomic() {
    let cells = vec![[5, 4, 5], [6, 4, 5], [7, 4, 5]];
    let setup = |scheduler| {
        let mut sim = Simulator::new(&SimConfig {
            seed: 10,
            cavity_cells: Some(cells.clone()),
            scheduler,
            ..SimConfig::default()
        });
        let a = sim.spawn_agent_at(GridPos::new(5, 4, 5)).unwrap();
        let b = sim.spawn_agent_at(GridPos::new(7, 4, 5)).unwrap();
        (sim, a, b)
    };

    let (mut weak, a, b) = setup(SchedulerMode::WeakAsync);
    weak.step_discrete();
    // A Look alone moves no one: the Act of both is pending.
    assert_eq!(weak.agent(a).unwrap().pos(), GridPos::new(5, 4, 5));
    assert_eq!(weak.agent(b).unwrap().pos(), GridPos::new(7, 4, 5));
    weak.step_discrete();
    // Both wanted (6, 4, 5): one got it, the other's move had gone stale.
    let moved = [a, b]
        .into_iter()
        .filter(|&id| weak.agent(id).unwrap().pos() == GridPos::new(6, 4, 5))
        .count();
    assert_eq!(moved, 1);
    assert_eq!(weak.conflict_aborts(), 1);

    let (mut strong, _, _) = setup(SchedulerMode::StrongAsync);
    for _ in 0..4 {
        strong.step_discrete();
    }
    assert_eq!(strong.conflict_aborts(), 0);
}

// ---------------------------------------------------- 9. memory bounds and pin indexing

#[test]
fn bounded_memory_models_keep_no_staged_message_between_rounds() {
    for (memory, keeps) in [
        (MemoryModel::Standard, true),
        (MemoryModel::Oblivious, false),
        (MemoryModel::ConstantBits(3), false),
        (MemoryModel::ConstantBits(16), false),
    ] {
        let mut sim = Simulator::new(&SimConfig {
            seed: 12,
            communication: CommunicationModel::Local,
            memory,
            ..SimConfig::default()
        });
        let a = sim.spawn_agent_at(GridPos::new(6, 5, 5)).unwrap();
        let b = sim.spawn_agent_at(GridPos::new(7, 5, 5)).unwrap();
        for lp in 0..HCP_NEIGHBOR_COUNT {
            assert!(sim.set_agent_outbox(a, lp, 0x5A));
        }
        assert!(sim.set_agent_pending_beeps(a, 0b101));
        sim.step_communication();
        // The message was carried that round...
        assert_eq!(sim.local_messages_delivered(), 1, "{memory:?}");
        assert!(sim.agent(b).unwrap().inbox.contains(&0x5A));
        // ...and kept only by a model that has the memory for it.
        let left = sim.agent(a).unwrap();
        assert_eq!(left.outbox.contains(&0x5A), keeps, "{memory:?}: outbox");
        assert_eq!(left.pending_beeps != 0, keeps, "{memory:?}: pending beeps");
        // A second round delivers again only when it was kept.
        let before = sim.local_messages_delivered();
        sim.step_communication();
        assert_eq!(sim.local_messages_delivered() > before, keeps, "{memory:?}");
        if let Some(bits) = memory.bit_limit() {
            let state = sim.agent(a).unwrap().mem_state;
            assert_eq!(state & !memory.state_mask(), 0, "{memory:?} bits {bits}");
        }
    }
}

#[test]
fn isolated_pins_index_every_port_and_pin_up_to_48_pins() {
    for k in 1..=4u8 {
        let mut seen = BTreeSet::new();
        for local_port in 0..HCP_NEIGHBOR_COUNT {
            for pin in 0..usize::from(k) {
                let bit = partition_bit_for_pin(PinConfigPolicy::Isolated, local_port, pin, k);
                assert_eq!(usize::from(bit), local_port * usize::from(k) + pin);
                assert!(bit < 48);
                assert!(seen.insert(bit), "k={k}: partition {bit} is shared");
            }
        }
        assert_eq!(seen.len(), HCP_NEIGHBOR_COUNT * usize::from(k));
    }
    // With the old `* 2`, (port 0, pin 3) and (port 1, pin 1) were both partition 3.
    assert_ne!(
        partition_bit_for_pin(PinConfigPolicy::Isolated, 0, 3, 4),
        partition_bit_for_pin(PinConfigPolicy::Isolated, 1, 1, 4)
    );
}

#[test]
fn isolated_circuits_at_four_pins_per_edge_beep_only_the_pin_that_fired() {
    let (p_a, p_b, p_c) = (
        GridPos::new(5, 5, 5),
        GridPos::new(6, 5, 5),
        GridPos::new(7, 5, 5),
    );
    let mut sim = Simulator::new(&SimConfig {
        seed: 12,
        communication: CommunicationModel::Circuits,
        circuit_pins_per_edge: 4,
        pin_policy: PinConfigPolicy::Isolated,
        ..SimConfig::default()
    });
    let a = sim.spawn_agent_at(p_a).unwrap();
    let b = sim.spawn_agent_at(p_b).unwrap();
    let c = sim.spawn_agent_at(p_c).unwrap();
    // Pin 3 of A's port towards B (global port 0, local port 0 under the identity frame).
    let fire = partition_bit_for_pin(PinConfigPolicy::Isolated, 0, 3, 4);
    assert_eq!(fire, 3);
    sim.set_agent_pending_beeps(a, 1u64 << fire);
    sim.step_communication();
    // It reaches A and B on that pin only (B's port 3 towards A, pin 3 = partition 15), not C.
    assert_eq!(sim.agent(a).unwrap().received_beeps, 1u64 << 3);
    assert_eq!(sim.agent(b).unwrap().received_beeps, 1u64 << 15);
    assert_eq!(sim.agent(c).unwrap().received_beeps, 0);
}

#[test]
fn circuit_snapshot_lists_the_real_bonded_pin_edges_not_shared_membership() {
    let (p_a, p_b, p_c) = (
        GridPos::new(5, 5, 5),
        GridPos::new(6, 5, 5),
        GridPos::new(7, 5, 5),
    );
    let mut sim = Simulator::new(&SimConfig {
        seed: 12,
        communication: CommunicationModel::Circuits,
        circuit_pins_per_edge: 2,
        pin_policy: PinConfigPolicy::AllConnected,
        ..SimConfig::default()
    });
    let a = sim.spawn_agent_at(p_a).unwrap();
    let b = sim.spawn_agent_at(p_b).unwrap();
    let c = sim.spawn_agent_at(p_c).unwrap();
    sim.step_communication();
    let circuits = sim.last_circuits();
    // Pin i of every port is one circuit through the whole line: A and C share it, but they
    // are not adjacent, so no bond joins them.
    let shared: Vec<_> = circuits
        .iter()
        .filter(|c2| c2.member_agents.contains(&a) && c2.member_agents.contains(&c))
        .collect();
    assert_eq!(shared.len(), 2, "one circuit per pin index spans the line");
    let mut pairs = BTreeSet::new();
    for circuit in circuits {
        for bond in &circuit.bonds {
            assert!(bond.from < bond.to);
            pairs.insert((bond.from, bond.to));
            // the bond leaves `from` by a port that points at `to`
            let from_pos = sim.agent(bond.from).unwrap().pos();
            let to_pos = sim.agent(bond.to).unwrap().pos();
            assert_eq!(
                hcp_neighbors(from_pos)[usize::from(bond.global_port)],
                to_pos
            );
        }
    }
    assert_eq!(
        pairs,
        BTreeSet::from([(a, b), (b, c)]),
        "A and C are not bonded"
    );
    let total: usize = circuits.iter().map(|c2| c2.bonds.len()).sum();
    assert_eq!(total, 4, "two bonds times two pins");
}

// ------------------------------------------------------------ 10. HCP hole analysis

fn cube(n: i32) -> Vec<GridPos> {
    let mut v = Vec::new();
    for z in 0..n {
        for y in 0..n {
            for x in 0..n {
                v.push(GridPos::new(x, y, z));
            }
        }
    }
    v
}

#[test]
fn hcp_adjacent_cells_are_one_cavity_component() {
    // (-1, 1, 0) is the NW neighbour of (0, 0, 0)... one HCP step, but not a Cartesian one.
    let a = GridPos::new(0, 0, 0);
    let b = hcp_neighbors(a)[2];
    assert_eq!(b, GridPos::new(-1, 1, 0));
    let one = analyze_shape_holes(&[a, b]);
    assert_eq!(one.cavity_components, 1);
    assert!(one.is_simply_connected);
    // The same two cells without the HCP link are two components.
    let apart = analyze_shape_holes(&[a, GridPos::new(3, 0, 0)]);
    assert_eq!(apart.cavity_components, 2);
}

#[test]
fn a_blind_top_open_well_in_a_3x3x3_block_is_not_a_hole() {
    // A 3x3x3 block of cavity with the central column carved out at y = 1 and y = 2: open at
    // the top, closed at the bottom by the floor cell (1, 0, 1).
    let well: Vec<GridPos> = cube(3)
        .into_iter()
        .filter(|c| !(c.x == 1 && c.z == 1 && c.y >= 1))
        .collect();
    let a = analyze_shape_holes(&well);
    assert_eq!(
        a.hole_count, 0,
        "a blind well is neither a sealed void nor a hole"
    );
    assert!(a.hole_cells.is_empty());
    assert!(a.hole_boundary_cells.is_empty());
    assert_eq!(a.cavity_components, 1);
    assert!(a.is_simply_connected);

    // Take the floor away too: a tunnel through the block is a (through) hole.
    let tunnel: Vec<GridPos> = cube(3)
        .into_iter()
        .filter(|c| !(c.x == 1 && c.z == 1))
        .collect();
    let t = analyze_shape_holes(&tunnel);
    assert_eq!(t.hole_count, 1);
    assert_eq!(t.hole_cells.len(), 3);
    assert!(!t.is_simply_connected);
    assert!(!t.hole_boundary_cells.is_empty());

    // Close the top as well: a sealed void.
    let sealed: Vec<GridPos> = cube(3)
        .into_iter()
        .filter(|c| !(c.x == 1 && c.z == 1 && c.y == 1))
        .collect();
    let s = analyze_shape_holes(&sealed);
    assert_eq!(s.hole_count, 1);
    assert_eq!(s.hole_cells, vec![GridPos::new(1, 1, 1)]);
}

#[test]
fn analysis_of_a_spread_out_shape_does_not_allocate_its_bounding_box() {
    let a = analyze_shape_holes(&[
        GridPos::new(0, 0, 0),
        GridPos::new(100_000, 100_000, 100_000),
    ]);
    assert_eq!(a.cavity_cell_count, 2);
    assert_eq!(a.cavity_components, 2);
    assert_eq!(a.hole_count, 0);
}

#[test]
fn constant_bits_and_oblivious_runs_stay_deterministic_after_the_audit_fixes() {
    for memory in [MemoryModel::Oblivious, MemoryModel::ConstantBits(5)] {
        for scheduler in [SchedulerMode::Sequential, SchedulerMode::StrongAsync] {
            let run = || {
                let mut sim = Simulator::new(&SimConfig {
                    seed: 8,
                    scheduler,
                    memory,
                    communication: CommunicationModel::Circuits,
                    algorithm: AlgorithmMode::Randomized,
                    shape: ShapePreset::SimplyConnectedBox,
                    ..SimConfig::default()
                });
                let f = sim.default_funnel_pos();
                sim.place_funnel_at_node(f);
                sim.toggle_auto_fill(true);
                for _ in 0..80 {
                    sim.update(0.1);
                }
                (
                    sim.telemetry(),
                    sim.active_agents().map(|a| a.pos()).collect::<Vec<_>>(),
                )
            };
            assert_eq!(run(), run(), "{memory:?} {scheduler:?}");
        }
    }
}
