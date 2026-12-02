//! The SILBOT execution model (paper, Section 2) for the planar algorithms.
//!
//! * A particle is contracted (one node) or expanded (one node + one edge).
//! * An activation is Look (sense the 2-hop view, decide) then Act (perform).
//!   - `Sequential` scheduler: Look and Act are atomic, one particle at a time:
//!     a particle's Act is the event right after its Look, with nothing in
//!     between. Each is still its own event (one `step()`), as in the trace.
//!   - `Async` scheduler: Look and Act are separate events; other particles
//!     may act in between, so a particle can act on a stale view. This is the
//!     paper's non-atomic asynchrony.
//!
//!   Both are fair: every pass activates every particle once, in a seeded
//!   random order.
//! * Expansion is a commitment: it is executed even if the view is stale,
//!   unless the edge is already taken by the neighbour expanding toward us
//!   (then exactly one succeeds — whoever acts first).
//! * An expanded particle contracts into its target only if the target node
//!   is empty at that moment; otherwise it stays expanded.
//!
//! After every state change the simulator checks the invariants that
//! Theorem 5.1 promises; it never uses global state to make decisions.

use std::collections::{BTreeMap, BTreeSet};

use super::json::{esc, hex, hexes};
use super::lattice::{distance, neighbor, neighbors, opposite, Hex, Orient, DIRS};
use super::oracle::{hole_nodes, Walls};
use super::rng::Rng;
use super::rules::{analyse, Algo, Analysis, ContractRule, LocalAction, Rule};
use super::spec;
use super::view::{Cell, View};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sched {
    Async,
    Sequential,
}

impl Sched {
    pub fn parse(s: &str) -> Option<Sched> {
        match s.to_ascii_lowercase().as_str() {
            "async" => Some(Sched::Async),
            "seq" | "sequential" => Some(Sched::Sequential),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Sched::Async => "async",
            Sched::Sequential => "sequential",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Options {
    pub algo: Algo,
    pub sched: Sched,
    pub seed: u64,
    pub walls: Walls,
    pub contract: ContractRule,
    /// Stop (incomplete) after this many paper rounds.
    pub max_rounds: u64,
    /// Stop (incomplete) after this many scheduler events (Looks and Acts).
    /// 0 = no step limit.
    pub max_steps: u64,
    /// Keep every event in memory (needed for trace export).
    pub record: bool,
    /// Keep one [`RoundStat`] per round in memory (needed for the per-round
    /// compaction export). The last round is always available.
    pub record_rounds: bool,
    /// Async only: when a particle with a committed action is scheduled, it
    /// defers the Act with probability delay/(delay+1). Larger values make
    /// views staler (the paper allows arbitrary finite delays).
    pub delay: u32,
}

impl Options {
    pub fn new(algo: Algo) -> Options {
        Options {
            algo,
            sched: Sched::Async,
            seed: 1,
            walls: Walls::Occupied,
            contract: ContractRule::AnyEmpty,
            max_rounds: 0, // 0 = automatic: 4 n^2 + 100 (Theorem 5.1 gives O(n^2))
            max_steps: 0,
            record: false,
            record_rounds: false,
            delay: 0,
        }
    }
}

/// Largest `--delay`: an Act is deferred K times on average, so a run takes
/// about K times as many events; beyond this a run is effectively endless.
pub const MAX_DELAY: u32 = 1000;

/// Bound on the deferred Acts one `step` skips before an event. Each deferral
/// happens with probability at most 1000/1001, so reaching the bound has
/// probability below e^-999 and never happens in practice; if it did, the Act is
/// executed (the adversary must be fair) instead of looping on.
pub const MAX_DEFERRALS_PER_EVENT: u64 = 1_000_000;

/// A committed but not yet executed action (async scheduler; in the sequential
/// scheduler only between a Look and the Act that follows it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Expand(u8),
    Contract,
}

#[derive(Clone, Copy, Debug)]
pub struct Pending {
    pub action: Action,
    pub rule: Rule,
}

#[derive(Clone, Debug)]
pub struct Particle {
    pub node: Hex,
    /// Global direction of the edge this particle is expanded along.
    pub exp: Option<u8>,
    pub orient: Orient,
    pub pending: Option<Pending>,
}

impl Particle {
    pub fn target(&self) -> Option<Hex> {
        self.exp.map(|d| neighbor(self.node, d))
    }
}

#[derive(Clone, Debug)]
pub enum EventKind {
    /// Look: the decision taken (None = stay idle).
    Look {
        decision: Option<(Action, Rule)>,
    },
    Expand {
        dir: u8,
        rule: Rule,
    },
    /// The neighbour had already expanded along the same edge toward us.
    ExpandBlocked {
        dir: u8,
    },
    Contract {
        from: Hex,
        to: Hex,
    },
    /// Target was occupied when the particle acted.
    ContractBlocked {
        to: Hex,
    },
}

#[derive(Clone, Debug)]
pub struct Event {
    pub index: u64,
    pub round: u64,
    pub particle: usize,
    pub kind: EventKind,
}

impl Event {
    pub fn to_json(&self) -> String {
        let body = match &self.kind {
            EventKind::Look { decision: None } => r#""kind":"look","decision":null"#.to_string(),
            EventKind::Look {
                decision: Some((a, r)),
            } => format!(
                r#""kind":"look","decision":{},"rule":{}"#,
                match a {
                    Action::Expand(d) => format!(r#"{{"expand":{d}}}"#),
                    Action::Contract => r#""contract""#.to_string(),
                },
                esc(r.label())
            ),
            EventKind::Expand { dir, rule } => format!(
                r#""kind":"expand","dir":{dir},"rule":{}"#,
                esc(rule.label())
            ),
            EventKind::ExpandBlocked { dir } => format!(r#""kind":"expand-blocked","dir":{dir}"#),
            EventKind::Contract { from, to } => format!(
                r#""kind":"contract","from":{},"to":{}"#,
                hex(*from),
                hex(*to)
            ),
            EventKind::ContractBlocked { to } => {
                format!(r#""kind":"contract-blocked","to":{}"#, hex(*to))
            }
        };
        format!(
            r#"{{"i":{},"round":{},"p":{},{}}}"#,
            self.index, self.round, self.particle, body
        )
    }
}

#[derive(Clone, Debug)]
pub struct Violation {
    pub event: u64,
    pub what: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finish {
    Running,
    /// No particle is enabled and nothing is pending.
    Quiescent,
    /// Round limit reached.
    Limit,
    /// Step (event) limit reached.
    StepLimit,
}

impl Finish {
    pub fn name(self) -> &'static str {
        match self {
            Finish::Running => "running",
            Finish::Quiescent => "quiescent",
            Finish::Limit => "limit",
            Finish::StepLimit => "step-limit",
        }
    }
}

/// Compaction progress over one round: what moved during it and the
/// configuration when it ended.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RoundStat {
    /// 1-based round number.
    pub round: u64,
    /// False only for the final, interrupted round of a finished run.
    pub complete: bool,
    /// Number of events so far when the round ended.
    pub events: u64,
    /// Moves that happened during the round.
    pub expansions: u64,
    pub contractions: u64,
    pub blocked_expansions: u64,
    pub blocked_contractions: u64,
    /// Configuration when the round ended.
    pub contracted: usize,
    pub expanded: usize,
    pub in_nodes: usize,
}

impl RoundStat {
    pub const CSV_HEADER: &'static str =
        "round,complete,events,expansions,contractions,blocked_expansions,blocked_contractions,contracted,expanded,in_nodes";

    pub fn to_csv(&self) -> String {
        format!(
            "{},{},{},{},{},{},{},{},{},{}",
            self.round,
            self.complete,
            self.events,
            self.expansions,
            self.contractions,
            self.blocked_expansions,
            self.blocked_contractions,
            self.contracted,
            self.expanded,
            self.in_nodes
        )
    }

    pub fn to_json(&self) -> String {
        format!(
            concat!(
                r#"{{"round":{},"complete":{},"events":{},"expansions":{},"contractions":{},"#,
                r#""blocked_expansions":{},"blocked_contractions":{},"contracted":{},"expanded":{},"in_nodes":{}}}"#
            ),
            self.round,
            self.complete,
            self.events,
            self.expansions,
            self.contractions,
            self.blocked_expansions,
            self.blocked_contractions,
            self.contracted,
            self.expanded,
            self.in_nodes
        )
    }
}

/// Outcome of a run, checked against Theorem 5.1.
#[derive(Clone, Debug)]
pub struct Status {
    pub finish: Finish,
    pub events: u64,
    pub rounds: u64,
    pub particles: usize,
    pub contracted: Vec<Hex>,
    pub expanded: usize,
    pub in_nodes: usize,
    /// Contracted particles form a team in Π (1–3, mutually adjacent).
    pub leaders_in_pi: bool,
    pub compacted: bool,
    pub violations: usize,
    pub first_violation: Option<Violation>,
    pub expansions: u64,
    pub contractions: u64,
    pub blocked_expansions: u64,
    pub blocked_contractions: u64,
    pub line9_anomalies: u64,
}

impl Status {
    pub fn success(&self) -> bool {
        self.finish == Finish::Quiescent
            && self.leaders_in_pi
            && self.compacted
            && self.violations == 0
    }

    /// Short label of what went wrong (or "ok").
    pub fn verdict(&self) -> String {
        if self.success() {
            return "ok".into();
        }
        let mut v = Vec::new();
        if self.finish == Finish::Limit {
            v.push("round-limit".to_string());
        }
        if self.finish == Finish::StepLimit {
            v.push("step-limit".to_string());
        }
        if self.violations > 0 {
            v.push("connectivity-violated".into());
        }
        if !self.compacted {
            v.push(format!("{}-hole-nodes-left", self.in_nodes));
        }
        if !self.leaders_in_pi {
            v.push(if self.contracted.len() > 3 {
                format!("{}-contracted-not-in-pi", self.contracted.len())
            } else if self.contracted.is_empty() {
                "no-contracted-particle".into()
            } else {
                "leaders-not-adjacent".into()
            });
        }
        v.join(",")
    }

    pub fn to_json(&self) -> String {
        let fv = match &self.first_violation {
            None => "null".to_string(),
            Some(v) => format!(r#"{{"event":{},"what":{}}}"#, v.event, esc(&v.what)),
        };
        format!(
            concat!(
                r#"{{"success":{},"verdict":{},"finish":{},"events":{},"rounds":{},"particles":{},"#,
                r#""leaders":{},"expanded":{},"in_nodes":{},"leaders_in_pi":{},"compacted":{},"#,
                r#""connectivity_violations":{},"first_violation":{},"expansions":{},"contractions":{},"#,
                r#""blocked_expansions":{},"blocked_contractions":{},"line9_anomalies":{}}}"#
            ),
            self.success(),
            esc(&self.verdict()),
            esc(self.finish.name()),
            self.events,
            self.rounds,
            self.particles,
            hexes(&self.contracted),
            self.expanded,
            self.in_nodes,
            self.leaders_in_pi,
            self.compacted,
            self.violations,
            fv,
            self.expansions,
            self.contractions,
            self.blocked_expansions,
            self.blocked_contractions,
            self.line9_anomalies
        )
    }
}

pub struct PlanarSim {
    pub opts: Options,
    initial: Vec<Hex>,
    particles: Vec<Particle>,
    occ: BTreeMap<Hex, usize>,
    rng: Rng,
    holes: BTreeSet<Hex>,
    holes_dirty: bool,

    order: Vec<usize>,
    order_pos: usize,
    /// Sequential scheduler: the particle whose Act is the next event.
    seq_act: Option<usize>,
    /// Which particles have completed an activation in the current round.
    done_this_round: Vec<bool>,
    done_count: usize,

    events: u64,
    rounds: u64,
    finish: Finish,
    log: Vec<Event>,
    last_event: Option<Event>,
    violations: usize,
    first_violation: Option<Violation>,
    expansions: u64,
    contractions: u64,
    blocked_expansions: u64,
    blocked_contractions: u64,
    line9_anomalies: u64,

    /// Moves in the round that is in progress.
    round_moves: RoundStat,
    last_round: Option<RoundStat>,
    round_log: Vec<RoundStat>,
}

impl PlanarSim {
    pub fn new(nodes: Vec<Hex>, mut opts: Options) -> Result<PlanarSim, String> {
        spec::validate(&nodes)?;
        if opts.delay > MAX_DELAY {
            return Err(format!(
                "delay must be between 0 and {MAX_DELAY} (got {})",
                opts.delay
            ));
        }
        let n = nodes.len() as u64;
        if opts.max_rounds == 0 {
            opts.max_rounds = 4 * n * n + 100;
        }
        let mut rng = Rng::new(opts.seed);
        let particles: Vec<Particle> = nodes
            .iter()
            .map(|&node| Particle {
                node,
                exp: None,
                orient: Orient {
                    rot: rng.below(6) as u8,
                    mirror: rng.below(2) == 1,
                },
                pending: None,
            })
            .collect();
        let occ = nodes.iter().enumerate().map(|(i, &h)| (h, i)).collect();
        let mut sim = PlanarSim {
            opts,
            initial: nodes.clone(),
            done_this_round: vec![false; nodes.len()],
            particles,
            occ,
            rng,
            holes: BTreeSet::new(),
            holes_dirty: true,
            order: Vec::new(),
            order_pos: 0,
            seq_act: None,
            done_count: 0,
            events: 0,
            rounds: 0,
            finish: Finish::Running,
            log: Vec::new(),
            last_event: None,
            violations: 0,
            first_violation: None,
            expansions: 0,
            contractions: 0,
            blocked_expansions: 0,
            blocked_contractions: 0,
            line9_anomalies: 0,
            round_moves: RoundStat::default(),
            last_round: None,
            round_log: Vec::new(),
        };
        sim.refresh_holes();
        Ok(sim)
    }

    // ------------------------------------------------------------ queries

    pub fn initial(&self) -> &[Hex] {
        &self.initial
    }
    pub fn particles(&self) -> &[Particle] {
        &self.particles
    }
    pub fn events(&self) -> u64 {
        self.events
    }
    pub fn rounds(&self) -> u64 {
        self.rounds
    }
    pub fn finish(&self) -> Finish {
        self.finish
    }
    pub fn is_finished(&self) -> bool {
        self.finish != Finish::Running
    }
    pub fn log(&self) -> &[Event] {
        &self.log
    }
    pub fn last_event(&self) -> Option<&Event> {
        self.last_event.as_ref()
    }
    /// The most recently ended round (None before the first one ends).
    pub fn last_round(&self) -> Option<RoundStat> {
        self.last_round
    }
    /// One entry per round (needs `opts.record_rounds`).
    pub fn round_log(&self) -> &[RoundStat] {
        &self.round_log
    }
    pub fn particle_at(&self, h: Hex) -> Option<usize> {
        self.occ.get(&h).copied()
    }

    pub fn hole_set(&mut self) -> &BTreeSet<Hex> {
        self.refresh_holes();
        &self.holes
    }

    /// Empty nodes that an expanded particle's edge enters.
    pub fn semi_occupied(&self) -> Vec<Hex> {
        let mut v: Vec<Hex> = self
            .particles
            .iter()
            .filter_map(|p| p.target())
            .filter(|t| !self.occ.contains_key(t))
            .collect();
        v.sort();
        v.dedup();
        v
    }

    fn refresh_holes(&mut self) {
        if !self.holes_dirty {
            return;
        }
        let walls = self.opts.walls;
        let occ = &self.occ;
        let parts = &self.particles;
        self.holes = hole_nodes(
            occ.keys().copied(),
            |h| match occ.get(&h) {
                None => false,
                Some(&i) => walls == Walls::Occupied || parts[i].exp.is_none(),
            },
            |h| !occ.contains_key(&h),
        );
        self.holes_dirty = false;
    }

    fn sense(&self, h: Hex) -> Cell {
        match self.occ.get(&h) {
            Some(&i) if self.particles[i].exp.is_some() => Cell::Exp,
            Some(_) => Cell::Cont,
            None if self.holes.contains(&h) => Cell::In,
            None => Cell::Out,
        }
    }

    /// The particle's 2-hop view, in its own frame.
    pub fn view_of(&mut self, i: usize) -> View {
        self.refresh_holes();
        let p = &self.particles[i];
        let (node, o) = (p.node, p.orient);
        let exp_local = p.exp.map(|g| o.to_local_dir(g));
        View::build(exp_local, |l| {
            let g = o.to_global_offset(l);
            self.sense((node.0 + g.0, node.1 + g.1))
        })
    }

    /// Evaluate the algorithm for particle `i` on the current configuration.
    pub fn analyse(&mut self, i: usize) -> Analysis {
        let v = self.view_of(i);
        analyse(&v, self.opts.algo, self.opts.contract)
    }

    fn decide(&mut self, i: usize) -> Option<Pending> {
        let a = self.analyse(i);
        if a.line9_assumption_broken {
            self.line9_anomalies += 1;
        }
        let o = self.particles[i].orient;
        a.decision.map(|d| Pending {
            action: match d.action {
                LocalAction::Expand(l) => Action::Expand(o.to_global_dir(l)),
                LocalAction::Contract => Action::Contract,
            },
            rule: d.rule,
        })
    }

    // ------------------------------------------------------------ stepping

    fn push(&mut self, particle: usize, kind: EventKind) {
        let e = Event {
            index: self.events,
            round: self.rounds,
            particle,
            kind,
        };
        self.events += 1;
        if self.opts.record {
            self.log.push(e.clone());
        }
        self.last_event = Some(e);
    }

    /// Execute a committed action against the CURRENT configuration.
    fn act(&mut self, i: usize, pending: Pending) {
        match pending.action {
            Action::Expand(dir) => {
                let target = neighbor(self.particles[i].node, dir);
                // Same edge already taken by the neighbour expanding toward us?
                let taken = self
                    .occ
                    .get(&target)
                    .is_some_and(|&j| self.particles[j].exp == Some(opposite(dir)));
                if taken || self.particles[i].exp.is_some() {
                    self.blocked_expansions += 1;
                    self.round_moves.blocked_expansions += 1;
                    self.push(i, EventKind::ExpandBlocked { dir });
                } else {
                    self.particles[i].exp = Some(dir);
                    self.expansions += 1;
                    self.round_moves.expansions += 1;
                    self.holes_dirty = true; // matters for walls = contracted
                    self.push(
                        i,
                        EventKind::Expand {
                            dir,
                            rule: pending.rule,
                        },
                    );
                    self.check_invariants();
                }
            }
            Action::Contract => {
                let p = &self.particles[i];
                let (from, to) = (p.node, p.target().expect("contract while contracted"));
                if self.occ.contains_key(&to) {
                    self.blocked_contractions += 1;
                    self.round_moves.blocked_contractions += 1;
                    self.push(i, EventKind::ContractBlocked { to });
                } else {
                    self.occ.remove(&from);
                    self.occ.insert(to, i);
                    let p = &mut self.particles[i];
                    p.node = to;
                    p.exp = None;
                    self.contractions += 1;
                    self.round_moves.contractions += 1;
                    self.holes_dirty = true;
                    self.push(i, EventKind::Contract { from, to });
                    self.check_invariants();
                }
            }
        }
    }

    fn mark_done(&mut self, i: usize) {
        if !self.done_this_round[i] {
            self.done_this_round[i] = true;
            self.done_count += 1;
            if self.done_count == self.particles.len() {
                self.rounds += 1;
                self.done_this_round.iter_mut().for_each(|d| *d = false);
                self.done_count = 0;
                self.close_round(true);
            }
        }
    }

    /// Record the round that just ended (or, with `complete == false`, the
    /// interrupted round of a run that has finished).
    fn close_round(&mut self, complete: bool) {
        self.refresh_holes();
        let expanded = self.particles.iter().filter(|p| p.exp.is_some()).count();
        let stat = RoundStat {
            round: if complete {
                self.rounds
            } else {
                self.rounds + 1
            },
            complete,
            events: self.events,
            contracted: self.particles.len() - expanded,
            expanded,
            in_nodes: self.holes.len(),
            ..self.round_moves
        };
        self.round_moves = RoundStat::default();
        self.last_round = Some(stat);
        if self.opts.record_rounds {
            self.round_log.push(stat);
        }
    }

    /// Stop the run. A round cut short by the stop is recorded as incomplete,
    /// so the per-round moves always add up to the run's totals.
    fn finish_with(&mut self, why: Finish) {
        self.finish = why;
        if self.events > self.last_round.map_or(0, |r| r.events) {
            self.close_round(false);
        }
    }

    /// Nothing pending and no particle would act on a fresh look.
    pub fn is_quiescent(&mut self) -> bool {
        if self.particles.iter().any(|p| p.pending.is_some()) {
            return false;
        }
        (0..self.particles.len()).all(|i| self.analyse(i).decision.is_none())
    }

    /// One scheduler event. Returns false once the run has finished.
    pub fn step(&mut self) -> bool {
        if self.is_finished() {
            return false;
        }
        if let Some(i) = self.seq_act {
            // Sequential scheduler: the Act that belongs to the previous Look.
            if self.opts.max_steps > 0 && self.events >= self.opts.max_steps {
                self.finish_with(Finish::StepLimit);
                return false;
            }
            self.seq_act = None;
            if let Some(p) = self.particles[i].pending.take() {
                self.act(i, p);
            }
            self.mark_done(i);
            return true;
        }
        // A deferred Act is not an event: the scheduler moves on to the next
        // particle within this call, so every call that returns true has logged
        // exactly one event. The sequence of draws and events is the same as when
        // each deferral was a call of its own (the fork), so complete runs are
        // unchanged.
        let mut deferrals = 0u64;
        loop {
            if self.order_pos >= self.order.len() {
                // End of a pass: termination checks, then a fresh fair order.
                if !self.order.is_empty() && self.is_quiescent() {
                    self.finish_with(Finish::Quiescent);
                    return false;
                }
                if self.rounds >= self.opts.max_rounds {
                    self.finish_with(Finish::Limit);
                    return false;
                }
                self.order = (0..self.particles.len()).collect();
                self.rng.shuffle(&mut self.order);
                self.order_pos = 0;
            }
            if self.opts.max_steps > 0 && self.events >= self.opts.max_steps {
                self.finish_with(Finish::StepLimit);
                return false;
            }
            let i = self.order[self.order_pos];
            self.order_pos += 1;

            match self.opts.sched {
                Sched::Sequential => {
                    let d = self.decide(i);
                    self.push(
                        i,
                        EventKind::Look {
                            decision: d.map(|p| (p.action, p.rule)),
                        },
                    );
                    match d {
                        // The Act is the next event (see `seq_act`).
                        Some(p) => {
                            self.particles[i].pending = Some(p);
                            self.seq_act = Some(i);
                        }
                        None => self.mark_done(i),
                    }
                }
                Sched::Async => match self.particles[i].pending.take() {
                    None => {
                        let d = self.decide(i);
                        self.push(
                            i,
                            EventKind::Look {
                                decision: d.map(|p| (p.action, p.rule)),
                            },
                        );
                        match d {
                            Some(p) => self.particles[i].pending = Some(p),
                            None => self.mark_done(i),
                        }
                    }
                    Some(p) => {
                        // In u64: `k + 1` must not wrap on 32-bit targets (wasm32).
                        let k = u64::from(self.opts.delay);
                        if k > 0
                            && deferrals < MAX_DEFERRALS_PER_EVENT
                            && self.rng.below_u64(k + 1) != 0
                        {
                            // The adversary delays this Act: no event, next particle.
                            self.particles[i].pending = Some(p);
                            deferrals += 1;
                            continue;
                        }
                        self.act(i, p);
                        self.mark_done(i);
                    }
                },
            }
            return true;
        }
    }

    /// Run to the end (or until `max_events` more events), return the status.
    pub fn run(&mut self, max_events: Option<u64>) -> Status {
        let mut k = 0u64;
        while self.step() {
            k += 1;
            if max_events.is_some_and(|m| k >= m) {
                break;
            }
        }
        self.status()
    }

    /// Test hook: execute an action for particle `i` right now, bypassing the
    /// algorithm (used to prove the invariant checker catches bad moves).
    #[cfg(test)]
    pub(crate) fn force(&mut self, i: usize, action: Action) {
        self.act(
            i,
            Pending {
                action,
                rule: Rule::Contract,
            },
        );
    }

    // ------------------------------------------------------------ checks

    /// Theorem 5.1: occupied ∪ semi-occupied nodes stay connected.
    fn check_invariants(&mut self) {
        let mut nodes: BTreeSet<Hex> = self.occ.keys().copied().collect();
        nodes.extend(self.semi_occupied());
        let start = *nodes.iter().next().expect("non-empty");
        let mut seen = BTreeSet::from([start]);
        let mut stack = vec![start];
        while let Some(h) = stack.pop() {
            for n in neighbors(h) {
                if nodes.contains(&n) && seen.insert(n) {
                    stack.push(n);
                }
            }
        }
        if seen.len() != nodes.len() {
            self.violations += 1;
            if self.first_violation.is_none() {
                self.first_violation = Some(Violation {
                    event: self.events - 1,
                    what: format!(
                        "occupied+semi-occupied nodes split: {} of {} reachable",
                        seen.len(),
                        nodes.len()
                    ),
                });
            }
        }
        debug_assert_eq!(
            self.occ.len(),
            self.particles.len(),
            "two particles on one node"
        );
    }

    pub fn status(&mut self) -> Status {
        self.refresh_holes();
        let mut contracted: Vec<Hex> = self
            .particles
            .iter()
            .filter(|p| p.exp.is_none())
            .map(|p| p.node)
            .collect();
        contracted.sort();
        let clique = (1..=3).contains(&contracted.len())
            && contracted
                .iter()
                .enumerate()
                .all(|(i, a)| contracted[i + 1..].iter().all(|b| distance(*a, *b) == 1));
        Status {
            finish: self.finish,
            events: self.events,
            rounds: self.rounds,
            particles: self.particles.len(),
            expanded: self.particles.len() - contracted.len(),
            in_nodes: self.holes.len(),
            compacted: self.holes.is_empty(),
            leaders_in_pi: clique,
            contracted,
            violations: self.violations,
            first_violation: self.first_violation.clone(),
            expansions: self.expansions,
            contractions: self.contractions,
            blocked_expansions: self.blocked_expansions,
            blocked_contractions: self.blocked_contractions,
            line9_anomalies: self.line9_anomalies,
        }
    }

    /// Particle state for drawing: per particle [q, r, expDir|-1, pendingKind, pendingDir|-1]
    /// where pendingKind is 0 none, 1 expand, 2 contract.
    pub fn snapshot(&self) -> Vec<i32> {
        let mut v = Vec::with_capacity(self.particles.len() * 5);
        for p in &self.particles {
            v.push(p.node.0);
            v.push(p.node.1);
            v.push(p.exp.map_or(-1, |d| d as i32));
            match p.pending.map(|x| x.action) {
                None => v.extend([0, -1]),
                Some(Action::Expand(d)) => v.extend([1, d as i32]),
                Some(Action::Contract) => v.extend([2, -1]),
            }
        }
        v
    }

    /// Full trace as JSON: options, initial configuration, every event (needs
    /// `opts.record`), per-round compaction status (needs `opts.record_rounds`)
    /// and the final status.
    pub fn trace_json(&mut self, spec_label: &str) -> String {
        let st = self.status().to_json();
        let o = &self.opts;
        let events: Vec<String> = self.log.iter().map(Event::to_json).collect();
        let rounds: Vec<String> = self.round_log.iter().map(RoundStat::to_json).collect();
        let orients: Vec<String> = self
            .particles
            .iter()
            .map(|p| format!("[{},{}]", p.orient.rot, p.orient.mirror))
            .collect();
        format!(
            concat!(
                "{{\"model\":\"SILBOT planar (D'Angelo et al., AAMAS 2020)\",\"spec\":{},",
                "\"options\":{{\"algo\":{},\"sched\":{},\"seed\":{},\"walls\":{},\"contract\":{},\"max_rounds\":{},\"max_steps\":{},\"delay\":{}}},",
                "\"dirs\":{},\"initial\":{},\"orientations\":[{}],\"events\":[\n{}\n],\"rounds\":[\n{}\n],\"status\":{}}}\n"
            ),
            esc(spec_label),
            esc(o.algo.name()),
            esc(o.sched.name()),
            o.seed,
            esc(o.walls.name()),
            esc(o.contract.name()),
            o.max_rounds,
            o.max_steps,
            o.delay,
            hexes(&DIRS),
            hexes(&self.initial),
            orients.join(","),
            events.join(",\n"),
            rounds.join(",\n"),
            st
        )
    }
}
