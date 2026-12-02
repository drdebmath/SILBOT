//! The planar paper model (D'Angelo et al., AAMAS 2020: LESC and CHLE) for `web/planar.html`.
//! Adapted from sohilthakur11/SILBOT-xx (`PlanarEngine` in `rust/crates/silbot-core/src/wasm.rs`,
//! commits dcc1d13 and 113bd3a). All model logic is in `silbot_core::planar`; this is the binding.

use wasm_bindgen::prelude::*;

use silbot_core::planar::json::{esc, hex as jhex};
use silbot_core::planar::lattice::{Hex, DIRS};
use silbot_core::planar::rules::LocalAction;
use silbot_core::planar::sim::{Action, Options as PlanarOptions, PlanarSim, MAX_DELAY};
use silbot_core::planar::view::offsets;
use silbot_core::planar::{spec, Algo, ContractRule, Sched, Walls};

/// Presets as JSON: [{"name":..,"description":..}, ...]
#[wasm_bindgen]
pub fn planar_presets() -> String {
    let items: Vec<String> = spec::PRESETS
        .iter()
        .map(|(n, d)| format!(r#"{{"name":{},"description":{}}}"#, esc(n), esc(d)))
        .collect();
    format!("[{}]", items.join(","))
}

fn flat(v: impl IntoIterator<Item = Hex>) -> Vec<i32> {
    v.into_iter().flat_map(|h| [h.0, h.1]).collect()
}

#[wasm_bindgen]
pub struct PlanarEngine {
    nodes: Vec<Hex>,
    opts: PlanarOptions,
    sim: PlanarSim,
}

#[wasm_bindgen]
impl PlanarEngine {
    /// spec: preset | random:N,H,SEED | ASCII art | "q,r q,r ...".
    /// algo: chle|lesc · sched: async|seq · walls: occupied|contracted ·
    /// contract: any-empty|in-only · delay: async Act deferral, a whole number
    /// 0..=`MAX_DELAY` (0 = none); anything else is an error, never a trap.
    #[wasm_bindgen(constructor)]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn new(
        spec_text: &str,
        algo: &str,
        sched: &str,
        seed: f64,
        walls: &str,
        contract: &str,
        delay: f64,
    ) -> Result<PlanarEngine, JsValue> {
        let err = |m: String| JsValue::from_str(&m);
        let nodes = spec::parse(spec_text).map_err(err)?;
        let mut opts = PlanarOptions::new(
            Algo::parse(algo).ok_or_else(|| err(format!("unknown algorithm {algo}")))?,
        );
        opts.sched =
            Sched::parse(sched).ok_or_else(|| err(format!("unknown scheduler {sched}")))?;
        opts.walls =
            Walls::parse(walls).ok_or_else(|| err(format!("unknown walls option {walls}")))?;
        opts.contract = ContractRule::parse(contract)
            .ok_or_else(|| err(format!("unknown contract option {contract}")))?;
        opts.seed = seed as u64;
        if !(delay.is_finite() && delay >= 0.0 && delay.fract() == 0.0)
            || delay > f64::from(MAX_DELAY)
        {
            return Err(err(format!(
                "delay must be a whole number between 0 and {MAX_DELAY} (got {delay})"
            )));
        }
        opts.delay = delay as u32;
        let sim = PlanarSim::new(nodes.clone(), opts.clone()).map_err(err)?;
        Ok(PlanarEngine { nodes, opts, sim })
    }

    /// Stop limits: `max_rounds` (0 = automatic, 4 n^2 + 100) and `max_steps` (0 = none),
    /// as `--max-rounds` / `--max-steps`. Restarts the run.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn set_limits(&mut self, max_rounds: f64, max_steps: f64) {
        self.opts.max_rounds = max_rounds.max(0.0) as u64;
        self.opts.max_steps = max_steps.max(0.0) as u64;
        self.reset();
    }

    pub fn reset(&mut self) {
        self.sim = PlanarSim::new(self.nodes.clone(), self.opts.clone())
            .expect("validated at construction");
    }

    /// One scheduler event (a Look or an Act). False once finished.
    pub fn step(&mut self) -> bool {
        self.sim.step()
    }

    /// Up to `n` events; returns how many happened.
    pub fn step_many(&mut self, n: u32) -> u32 {
        let mut k = 0;
        while k < n && self.sim.step() {
            k += 1;
        }
        k
    }

    /// Replay: rebuild from the start and advance to event index `target`: after
    /// it, `events() == target` (one `step` is one event in both schedulers).
    /// Runs are deterministic from the seed, so this reproduces the same history.
    pub fn seek(&mut self, target: f64) {
        let target = target.max(0.0) as u64;
        if target < self.sim.events() {
            self.reset();
        }
        while self.sim.events() < target && self.sim.step() {}
    }

    pub fn events(&self) -> f64 {
        self.sim.events() as f64
    }
    pub fn rounds(&self) -> f64 {
        self.sim.rounds() as f64
    }
    pub fn is_finished(&self) -> bool {
        self.sim.is_finished()
    }
    pub fn particle_count(&self) -> usize {
        self.sim.particles().len()
    }

    /// Per particle: [q, r, expDir|-1, pendingKind (0 none, 1 expand, 2 contract), pendingDir|-1].
    pub fn snapshot(&self) -> Vec<i32> {
        self.sim.snapshot()
    }
    pub fn hole_nodes(&mut self) -> Vec<i32> {
        let mut v: Vec<Hex> = self.sim.hole_set().iter().copied().collect();
        v.sort();
        flat(v)
    }
    pub fn semi_nodes(&self) -> Vec<i32> {
        flat(self.sim.semi_occupied())
    }
    pub fn initial_nodes(&self) -> Vec<i32> {
        flat(self.sim.initial().iter().copied())
    }
    pub fn particle_at(&self, q: i32, r: i32) -> i32 {
        self.sim.particle_at((q, r)).map_or(-1, |i| i as i32)
    }
    pub fn status_json(&mut self) -> String {
        self.sim.status().to_json()
    }
    pub fn last_event_json(&self) -> String {
        self.sim.last_event().map_or("null".into(), |e| e.to_json())
    }
    /// The most recently ended round: its moves and the configuration when it
    /// ended ("null" before the first round ends).
    pub fn last_round_json(&self) -> String {
        self.sim.last_round().map_or("null".into(), |r| r.to_json())
    }

    /// Everything particle `i` senses and decides, for the inspector.
    pub fn inspect_json(&mut self, i: usize) -> String {
        if i >= self.sim.particles().len() {
            return "null".into();
        }
        let p = self.sim.particles()[i].clone();
        let view = self.sim.view_of(i);
        let an = self.sim.analyse(i);
        let o = p.orient;
        let cells: Vec<String> = offsets()
            .into_iter()
            .map(|l| {
                let g = o.to_global_offset(l);
                format!(
                    r#"{{"at":{},"local":{},"label":"{}"}}"#,
                    jhex((p.node.0 + g.0, p.node.1 + g.1)),
                    jhex(l),
                    view.get(l).letter()
                )
            })
            .collect();
        let considered: Vec<String> = an
            .considered
            .iter()
            .map(|&l| o.to_global_dir(l).to_string())
            .collect();
        // The same, in the particle's own frame (the inspector draws the view that way).
        let considered_local: Vec<String> = an.considered.iter().map(u8::to_string).collect();
        let decision_local = match an.decision.map(|d| d.action) {
            Some(LocalAction::Expand(l)) => i32::from(l),
            _ => -1,
        };
        let decision = match an.decision {
            None => "null".to_string(),
            Some(d) => match d.action {
                LocalAction::Expand(l) => {
                    format!(
                        r#"{{"kind":"expand","dir":{},"rule":{}}}"#,
                        o.to_global_dir(l),
                        esc(d.rule.label())
                    )
                }
                LocalAction::Contract => {
                    format!(r#"{{"kind":"contract","rule":{}}}"#, esc(d.rule.label()))
                }
            },
        };
        let pending = match p.pending {
            None => "null".to_string(),
            Some(x) => match x.action {
                Action::Expand(d) => format!(
                    r#"{{"kind":"expand","dir":{d},"rule":{}}}"#,
                    esc(x.rule.label())
                ),
                Action::Contract => {
                    format!(r#"{{"kind":"contract","rule":{}}}"#, esc(x.rule.label()))
                }
            },
        };
        format!(
            concat!(
                r#"{{"particle":{},"node":{},"expanded":{},"orient":{{"rot":{},"mirror":{}}},"cells":[{}],"#,
                r#""considered":[{}],"connected":{},"in_pi":{},"decision":{},"reason":{},"pending":{},"dirs":{},"#,
                r#""local":{{"considered":[{}],"expanded":{},"decision":{}}}}}"#
            ),
            i,
            jhex(p.node),
            p.exp.map_or(-1, |d| d as i32),
            o.rot,
            o.mirror,
            cells.join(","),
            considered.join(","),
            an.connected,
            an.in_pi,
            decision,
            esc(&an.reason),
            pending,
            silbot_core::planar::json::hexes(&DIRS),
            considered_local.join(","),
            view.expanded_toward.map_or(-1, i32::from),
            decision_local
        )
    }

    /// Current particle nodes as ASCII art (paste back in as a configuration).
    pub fn initial_art(&self) -> String {
        let set: std::collections::BTreeSet<Hex> = self.nodes.iter().copied().collect();
        spec::render_art(self.nodes.iter().copied(), |h| {
            set.contains(&h).then_some('o')
        })
    }
}
