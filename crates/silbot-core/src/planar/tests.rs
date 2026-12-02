//! Planar model tests: the hand-worked example, rule/model legality,
//! invariants, LESC/CHLE equivalence, and recorded deviations from Theorem 5.1.

use super::lattice::{dir_between, distance, Hex, DIRS};
use super::rules::Rule;
use super::sim::{Action, EventKind, Finish, Options, PlanarSim, Sched};
use super::spec;
use super::{Algo, ContractRule, Walls};

fn opts(algo: Algo, sched: Sched, seed: u64) -> Options {
    let mut o = Options::new(algo);
    o.sched = sched;
    o.seed = seed;
    o.record = true;
    o
}

fn sim(spec_s: &str, o: Options) -> PlanarSim {
    PlanarSim::new(spec::parse(spec_s).unwrap(), o).unwrap()
}

// ------------------------------------------------------- hand-worked ring6

/// docs/chle.md, section 3: in ring6 every particle sees {cont, in, cont}
/// as a connected arc, is not in Π, and line 10 sends it into the hole.
#[test]
fn ring6_initial_observations_match_hand_trace() {
    let mut s = sim("ring6", opts(Algo::Chle, Sched::Sequential, 1));
    assert_eq!(
        s.hole_set().iter().copied().collect::<Vec<Hex>>(),
        vec![(0, 0)]
    );
    for i in 0..6 {
        let a = s.analyse(i);
        assert_eq!(a.considered.len(), 3, "particle {i}");
        assert!(a.connected && !a.in_pi);
        let d = a.decision.expect("enabled");
        assert_eq!(d.rule, Rule::ChleL10);
        // the chosen edge points at the hole centre
        let p = s.particles()[i].clone();
        if let super::rules::LocalAction::Expand(l) = d.action {
            let g = p.orient.to_global_dir(l);
            assert_eq!(dir_between(p.node, (0, 0)), Some(g));
        } else {
            panic!("expected an expansion");
        }
    }
}

/// One legal step by hand: the first activated particle expands into the
/// hole; the hole node becomes semi-occupied; nothing else changes; the next
/// activation of that particle contracts it into the centre.
#[test]
fn ring6_first_step_is_legal() {
    let mut s = sim("ring6", opts(Algo::Chle, Sched::Sequential, 1));
    s.step(); // Look + Act of the first particle in the fair order
    let log = s.log().to_vec();
    assert!(matches!(
        log[0].kind,
        EventKind::Look {
            decision: Some((Action::Expand(_), Rule::ChleL10))
        }
    ));
    let EventKind::Expand { dir, .. } = log[1].kind else {
        panic!("expected expand, got {:?}", log[1].kind)
    };
    let p = log[1].particle;
    let part = &s.particles()[p];
    assert_eq!(part.exp, Some(dir));
    assert_eq!(part.target(), Some((0, 0)));
    assert_eq!(s.semi_occupied(), vec![(0, 0)]);
    assert_eq!(s.particles().iter().filter(|q| q.exp.is_some()).count(), 1);
    // the hole stays a hole until someone actually contracts into it
    assert!(s.hole_set().contains(&(0, 0)));
    // run until that particle acts again: it must contract into (0,0)
    while !s
        .log()
        .iter()
        .any(|e| e.particle == p && matches!(e.kind, EventKind::Contract { .. }))
    {
        assert!(s.step());
    }
    assert_eq!(s.particles()[p].node, (0, 0));
}

// ------------------------------------------------------- model legality

/// Replays every recorded event and checks it against the movement model.
fn assert_trace_legal(s: &PlanarSim) {
    let mut node: Vec<Hex> = s.initial().to_vec();
    let mut exp: Vec<Option<u8>> = vec![None; node.len()];
    for e in s.log() {
        let p = e.particle;
        match e.kind {
            EventKind::Expand { dir, .. } => {
                assert!(
                    exp[p].is_none(),
                    "event {}: expanded particle expanded again",
                    e.index
                );
                exp[p] = Some(dir);
            }
            EventKind::Contract { from, to } => {
                assert_eq!(node[p], from);
                let d = exp[p].expect("contract while contracted");
                assert_eq!(dir_between(from, to), Some(d), "contracted off its edge");
                assert!(
                    !node.contains(&to),
                    "event {}: contracted into an occupied node",
                    e.index
                );
                node[p] = to;
                exp[p] = None;
            }
            _ => {}
        }
    }
    let mut sorted = node.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(sorted.len(), node.len(), "two particles on one node");
    for (i, p) in s.particles().iter().enumerate() {
        assert_eq!(
            (p.node, p.exp),
            (node[i], exp[i]),
            "replay disagrees with state"
        );
    }
}

#[test]
fn every_move_is_legal_on_all_presets() {
    for (name, _) in spec::PRESETS {
        for sched in [Sched::Async, Sched::Sequential] {
            for seed in 1..=10 {
                let mut o = opts(Algo::Chle, sched, seed);
                o.delay = if sched == Sched::Async { 3 } else { 0 };
                let mut s = sim(name, o);
                s.run(None);
                assert_trace_legal(&s);
            }
        }
    }
}

#[test]
fn connectivity_never_breaks_in_any_tested_run() {
    for spec_s in [
        "ring6",
        "hex3-hole7",
        "annulus",
        "two-holes",
        "random:60,6,1",
        "random:100,10,2",
    ] {
        for sched in [Sched::Async, Sched::Sequential] {
            for contract in [ContractRule::AnyEmpty, ContractRule::InOnly] {
                for seed in 1..=15 {
                    let mut o = opts(Algo::Chle, sched, seed);
                    o.contract = contract;
                    o.record = false;
                    o.max_rounds = 300;
                    let st = sim(spec_s, o).run(None);
                    assert_eq!(
                        st.violations, 0,
                        "{spec_s} {sched:?} {contract:?} seed {seed}: {:?}",
                        st.first_violation
                    );
                }
            }
        }
    }
}

/// The checker itself must catch a disconnecting move.
#[test]
fn invariant_checker_catches_a_disconnecting_move() {
    let mut s = sim("0,0 1,0 2,0", opts(Algo::Chle, Sched::Sequential, 1));
    let b = s.particle_at((1, 0)).unwrap();
    s.force(b, Action::Expand(1)); // toward (2,-1)... edge to an exterior node
    assert_eq!(
        s.status().violations,
        0,
        "expanding alone keeps the semi-occupied node attached"
    );
    s.force(b, Action::Contract); // B leaves (1,0): A and C are no longer linked
    let st = s.status();
    assert_eq!(st.violations, 1);
    assert!(st.first_violation.is_some());
}

/// Model, Section 2: if two particles expand on the same edge, one succeeds.
#[test]
fn same_edge_expansion_conflict() {
    let mut s = sim("0,0 1,0", opts(Algo::Chle, Sched::Sequential, 1));
    let (a, b) = (
        s.particle_at((0, 0)).unwrap(),
        s.particle_at((1, 0)).unwrap(),
    );
    s.force(a, Action::Expand(0));
    s.force(b, Action::Expand(3));
    assert_eq!(s.particles()[a].exp, Some(0));
    assert_eq!(
        s.particles()[b].exp,
        None,
        "second expansion on the same edge must fail"
    );
    assert_eq!(s.status().blocked_expansions, 1);
}

/// Two expanded particles may point at the same empty node; only one gets it.
#[test]
fn contraction_conflict_on_shared_target() {
    let mut s = sim("0,0 0,1 1,1 2,0", opts(Algo::Chle, Sched::Sequential, 1));
    let (a, c) = (
        s.particle_at((0, 0)).unwrap(),
        s.particle_at((2, 0)).unwrap(),
    );
    s.force(a, Action::Expand(0)); // toward (1,0)
    s.force(c, Action::Expand(3)); // toward (1,0)
    s.force(a, Action::Contract);
    s.force(c, Action::Contract);
    assert_eq!(s.particles()[a].node, (1, 0));
    assert_eq!(s.particles()[c].node, (2, 0));
    assert_eq!(s.particles()[c].exp, Some(3), "loser stays expanded");
}

// ------------------------------------------------------- algorithm level

/// Theorem 3.1: LESC elects 1–3 adjacent leaders from simply connected starts.
#[test]
fn lesc_succeeds_on_simply_connected_presets() {
    for name in ["line5", "hex2", "triangle4", "0,0"] {
        for sched in [Sched::Async, Sched::Sequential] {
            for seed in 1..=30 {
                let st = sim(name, opts(Algo::Lesc, sched, seed)).run(None);
                assert!(
                    st.success(),
                    "{name} {sched:?} seed {seed}: {}",
                    st.verdict()
                );
                // LESC never contracts: expanded particles stay expanded
                assert_eq!(st.contractions, 0);
            }
        }
    }
}

/// Section 5: "in simply connected configurations Algorithm chle is
/// equivalent to Algorithm lesc". Same seed => identical event sequence.
#[test]
fn chle_equals_lesc_without_holes() {
    for name in ["line5", "hex2", "triangle4"] {
        for sched in [Sched::Async, Sched::Sequential] {
            for seed in 1..=10 {
                let mut a = sim(name, opts(Algo::Lesc, sched, seed));
                let mut b = sim(name, opts(Algo::Chle, sched, seed));
                a.run(None);
                b.run(None);
                let ja: Vec<String> = a.log().iter().map(|e| e.to_json()).collect();
                let jb: Vec<String> = b.log().iter().map(|e| e.to_json()).collect();
                let strip = |v: Vec<String>| -> Vec<String> {
                    v.into_iter()
                        .map(|s| {
                            s.replace("LESC line 3", "L")
                                .replace("CHLE line 3", "L")
                                .replace("CHLE line 6", "L")
                                .replace("LESC line 7", "L11")
                                .replace("CHLE line 11", "L11")
                        })
                        .collect()
                };
                assert_eq!(strip(ja), strip(jb), "{name} {sched:?} seed {seed}");
            }
        }
    }
}

#[test]
fn small_hole_presets_always_succeed() {
    for name in ["ring6", "hex2-hole1"] {
        for sched in [Sched::Async, Sched::Sequential] {
            for contract in [ContractRule::AnyEmpty, ContractRule::InOnly] {
                for seed in 1..=50 {
                    let mut o = opts(Algo::Chle, sched, seed);
                    o.contract = contract;
                    let st = sim(name, o).run(None);
                    assert!(
                        st.success(),
                        "{name} {sched:?} {contract:?} seed {seed}: {}",
                        st.verdict()
                    );
                }
            }
        }
    }
}

#[test]
fn runs_are_reproducible_from_the_seed() {
    let a = sim("annulus", opts(Algo::Chle, Sched::Async, 9))
        .run(None)
        .to_json();
    let b = sim("annulus", opts(Algo::Chle, Sched::Async, 9))
        .run(None)
        .to_json();
    assert_eq!(a, b);
}

// ------------------------------------------------------- known deviations
// These runs end in a state that Theorem 5.1 says cannot happen. They are
// kept as fixtures so a future change to the rules or the model shows up
// here. See docs/chle.md, section 6.

/// Deviation A: a hole node is left next to the leader team. Line 1's Π test
/// only looks at contracted particles, so the leaders stop; every other
/// neighbour of the hole is already expanded elsewhere.
#[test]
fn deviation_hole_left_next_to_leaders() {
    let mut o = opts(Algo::Chle, Sched::Sequential, 42);
    o.record = false;
    let mut s = sim("hex3-hole7", o);
    let st = s.run(None);
    assert_eq!(st.finish, Finish::Quiescent);
    assert!(st.leaders_in_pi);
    assert_eq!(st.in_nodes, 1);
    let hole = *s.hole_set().iter().next().unwrap();
    assert!(
        st.contracted.iter().any(|&l| distance(l, hole) == 1),
        "the hole touches a leader"
    );
    for &l in &st.contracted {
        let i = s.particle_at(l).unwrap();
        assert!(s.analyse(i).in_pi, "each leader believes it is done");
    }
}

/// Deviation B: compaction succeeds but several isolated contracted
/// particles remain; each sees no other contracted particle within 2 hops
/// and so considers itself a complete leader team.
#[test]
fn deviation_isolated_leaders() {
    let mut o = opts(Algo::Chle, Sched::Async, 4);
    o.record = false;
    let st = sim("annulus", o).run(None);
    assert_eq!(st.finish, Finish::Quiescent);
    assert!(st.compacted);
    assert!(!st.leaders_in_pi);
    assert!(st.contracted.len() >= 2);
    assert!(st
        .contracted
        .iter()
        .all(|a| st.contracted.iter().all(|b| a == b || distance(*a, *b) > 2)));
}

/// Deviation C: a livelock. One particle shuttles between two nodes of a
/// pocket forever: moving into the `in` node encloses the node it left,
/// which becomes `in`, so line 5 sends it back. Contradicts P3 (H acyclic).
#[test]
fn deviation_livelock_two_node_pocket() {
    let mut o = opts(Algo::Chle, Sched::Sequential, 8);
    o.max_rounds = 60;
    let mut s = sim("random:150,15,2", o);
    let st = s.run(None);
    assert_eq!(st.finish, Finish::Limit);
    let late: Vec<(usize, Hex, Hex)> = s
        .log()
        .iter()
        .filter(|e| e.round >= 40)
        .filter_map(|e| match e.kind {
            EventKind::Contract { from, to } => Some((e.particle, from, to)),
            _ => None,
        })
        .collect();
    assert!(late.len() >= 4);
    let p = late[0].0;
    assert!(late.iter().all(|m| m.0 == p), "a single particle is moving");
    let (x, y) = (late[0].1, late[0].2);
    assert!(
        late.iter()
            .all(|m| (m.1, m.2) == (x, y) || (m.1, m.2) == (y, x)),
        "between two nodes"
    );
}

/// With contracted-only walls, an expanded particle's node no longer bounds
/// a hole, so `in` nodes are relabelled `out`. Recorded for the comparison
/// in docs/chle.md.
#[test]
fn walls_contracted_relabels_holes() {
    let mut o = opts(Algo::Chle, Sched::Sequential, 1);
    o.walls = Walls::Contracted;
    let mut s = sim("ring6", o);
    assert_eq!(
        s.hole_set().len(),
        1,
        "all contracted at the start: the hole is still a hole"
    );
    s.step();
    assert!(
        s.hole_set().is_empty(),
        "after one expansion the hole leaks through the expanded node"
    );
}

// ------------------------------------------------------- step limit, per-round status

/// CLI `--max-steps N`: the run stops after exactly N scheduler events.
#[test]
fn step_limit_stops_after_exactly_n_events() {
    for sched in [Sched::Async, Sched::Sequential] {
        let mut o = opts(Algo::Chle, sched, 3);
        o.max_steps = 25;
        let mut s = sim("annulus", o);
        let st = s.run(None);
        assert_eq!(st.finish, Finish::StepLimit, "{sched:?}");
        assert_eq!(st.events, 25);
        assert!(st.verdict().contains("step-limit"));
        assert!(!s.step(), "a stopped run stays stopped");
        assert_eq!(s.events(), 25);
    }
}

/// The per-round export adds up: summing the moves of every round gives
/// the run's totals, rounds are numbered 1, 2, 3, ..., only the last one may
/// be cut short, and the last row matches the final status.
#[test]
fn round_log_adds_up_to_the_run_totals() {
    for spec_s in ["ring6", "hex3-hole7", "annulus", "hex2"] {
        for sched in [Sched::Async, Sched::Sequential] {
            for (seed, max_steps) in [(1, 0), (2, 0), (5, 40)] {
                let mut o = opts(Algo::Chle, sched, seed);
                o.record = false;
                o.record_rounds = true;
                o.max_steps = max_steps;
                let mut s = sim(spec_s, o);
                let st = s.run(None);
                let log = s.round_log();
                let what = format!("{spec_s} {sched:?} seed {seed} max_steps {max_steps}");
                assert!(!log.is_empty(), "{what}");
                assert_eq!(
                    log.iter().map(|r| r.expansions).sum::<u64>(),
                    st.expansions,
                    "{what}"
                );
                assert_eq!(
                    log.iter().map(|r| r.contractions).sum::<u64>(),
                    st.contractions,
                    "{what}"
                );
                assert_eq!(
                    log.iter().map(|r| r.blocked_expansions).sum::<u64>(),
                    st.blocked_expansions,
                    "{what}"
                );
                assert_eq!(
                    log.iter().map(|r| r.blocked_contractions).sum::<u64>(),
                    st.blocked_contractions,
                    "{what}"
                );
                for (k, r) in log.iter().enumerate() {
                    assert_eq!(r.round, k as u64 + 1, "{what}");
                    assert!(
                        r.complete || k + 1 == log.len(),
                        "{what}: only the last round may be cut short"
                    );
                    assert_eq!(r.contracted + r.expanded, st.particles, "{what}");
                }
                assert_eq!(
                    log.iter().filter(|r| r.complete).count() as u64,
                    st.rounds,
                    "{what}"
                );
                let last = log.last().unwrap();
                assert_eq!(Some(*last), s.last_round(), "{what}");
                assert_eq!(last.events, st.events, "{what}");
                assert_eq!(last.in_nodes, st.in_nodes, "{what}");
                assert_eq!(last.contracted, st.contracted.len(), "{what}");
                if st.success() {
                    assert_eq!(last.in_nodes, 0, "{what}");
                }
            }
        }
    }
}

/// Recording rounds must not change the run itself.
#[test]
fn recording_rounds_does_not_change_the_run() {
    let mut a = opts(Algo::Chle, Sched::Async, 11);
    a.record = false;
    let mut b = a.clone();
    b.record_rounds = true;
    assert_eq!(
        sim("annulus", a).run(None).to_json(),
        sim("annulus", b).run(None).to_json()
    );
}

#[test]
fn line_and_dirs_sanity() {
    assert_eq!(DIRS.len(), 6);
}
