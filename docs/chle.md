# CHLE in the paper's planar model

**Credit.** This model, its tests, the command-line tool, the planar page and this write-up were
written by **sohilthakur11** in the fork [sohilthakur11/SILBOT-xx](https://github.com/sohilthakur11/SILBOT-xx)
(commits `dcc1d13` and `113bd3a`, on top of `11e5c06`), and adapted into this repository's layout and
conventions. The rules, the scheduler and the results are theirs and are unchanged; section 7 lists what
the adaptation changed.

**Assignment** (PRIUS task list, O3): implement CHLE, Algorithm 2 of
G. D'Angelo, M. D'Emidio, S. Das, A. Navarra, G. Prencipe,
*Leader Election and Compaction for Asynchronous Silent Programmable Matter*,
AAMAS 2020, pp. 276–284
([PDF](https://www.ifaamas.org/Proceedings/aamas2020/pdfs/p276.pdf)),
in the paper's planar model, as Rust/Wasm, then CLI, then web.

**Version used:** the AAMAS 2020 proceedings paper. The IEEE Access extended
version (doi:10.1109/ACCESS.2020.3038174) has **not** been checked yet; it
may contain a full proof of Theorem 5.1 and corrected rules (see section 6).

**Model boundary.** This is a separate mode: `silbot_core::planar`
(`crates/silbot-core/src/planar/`), the `silbot` CLI commands
`presets | show | run SPEC | sweep`, and the page `web/planar.html`.
The 3D gravity-driven cavity demo (`index.html`) does **not** implement
CHLE and does not claim to; its toolbar link to the planar page says so.

**Status against the task list**

| Task list item | Where |
|---|---|
| ☑ First exercise: small configuration with one hole, each particle's observation and eligible move, a legal step by hand | Section 3 (`ring6`); `silbot show ring6`; tests `ring6_initial_observations_match_hand_trace`, `ring6_first_step_is_legal` |
| ☑ Stage 1, Rust/Wasm: lattice/occupancy primitives, CHLE's local rules, asynchronous event schedule | `planar/lattice.rs`, `view.rs`, `oracle.rs`, `rules.rs`, `sim.rs`, `rng.rs`; `PlanarEngine` in `crates/silbot-wasm/src/planar.rs` |
| ☑ Stage 1 tests: legal moves, collisions, connectivity, hole elimination | `every_move_is_legal_on_all_presets`, `same_edge_expansion_conflict`, `contraction_conflict_on_shared_target`, `connectivity_never_breaks_in_any_tested_run`, `invariant_checker_catches_a_disconnecting_move`, `small_hole_presets_always_succeed` (all in `planar/tests.rs`) |
| ☑ Stage 2, CLI: initial configuration, mode, schedule seed, step limit; export particle events and compaction status | `silbot run SPEC --algo --sched --seed --delay --max-steps --max-rounds`; `--trace` (events + per-round status + final status), `--rounds` (CSV), `--progress`, `--json`, `--final` |
| ☑ Stage 3, web: planar paper-model view, local-neighbourhood inspection, replay, assumptions labelled separately from the 3D mode | `web/planar.html` (inspector with the 19-node view in the particle's own frame, replay slider, last-event and per-round status in words, the paper's assumptions in their own panel); `index.html` links to it and says it does not run CHLE |

---

## 1. Model assumptions and how they are implemented

| Paper (Section 2 / Def. 4.2) | Implementation |
|---|---|
| Infinite triangular lattice, 6 neighbours per node | Axial coordinates `(q, r)`, `planar/lattice.rs`. Directions `d0..d5` = `(1,0) (1,-1) (0,-1) (-1,0) (-1,1) (0,1)`. |
| Particle is contracted (one node) or expanded (one node + one adjacent edge); no other memory | `Particle { node, exp: Option<dir> }`. No other state is used by the rules. |
| 2-hop vision; a node is seen as empty, contracted or expanded | `View`: the 19 nodes within distance 2, labelled `Cont / Exp / In / Out`. Rules receive only this. |
| Exterior awareness: an empty node is `in` (hole) or `out` (exterior) | Global flood fill from outside the bounding box (`oracle.rs`), standing in for the paper's local sensing. Particles only read labels inside their own view. |
| No chirality, no common orientation | Each particle gets a seeded random rotation (0–300°) and reflection. Decisions are computed in the local frame and mapped back. Where the pseudocode leaves a choice open ("expand along (p,q)" with two candidates), the particle takes the first candidate in its own frame, so the choice is arbitrary but deterministic. |
| Fully asynchronous, non-atomic Look / Compute / Move | `--sched async`: Look (sense + decide) and Act are separate scheduler events; others may move in between, so Acts can use stale views. `--delay K` defers each Act with probability K/(K+1) for longer staleness. `--sched seq` makes Look+Act atomic: a particle's Act is the event right after its Look, with nothing in between. In both schedulers a Look and an Act are each one scheduler event (one `step`), as the event counts and traces have always counted them; a deferred Act is not an event (the scheduler moves on to the next particle within the same `step`). |
| Expansion is a commitment; next activation contracts into the target if it is empty | Committed actions are executed as decided. An expanded particle contracts only if its target node is empty when it acts; otherwise it stays expanded. |
| Two particles expanding on the same edge: exactly one succeeds | The second expansion on an edge already taken by the opposite particle is rejected (`expand-blocked` event). |
| Two expanded particles, one free target node: exactly one contracts | Whoever acts first contracts; the other stays expanded (`contract-blocked`). |
| Round: every particle activated and finished at least once | Counted exactly that way. Scheduling is fair: each pass activates every particle once, in a seeded random order (SplitMix64, `planar/rng.rs`). |
| Leader: contracted, at most two other contracted adjacent particles also adjacent to it (Π) | Final check: 1–3 contracted particles, mutually adjacent, no hole nodes. |

Moves (events) and rounds are reported separately from wall-clock time.
The flowchart page (`web/docs.html`, chart 8 "The planar model") draws one
scheduler event with the source of every function it names.

## 2. Rule-to-code checklist

All rules are in `crates/silbot-core/src/planar/rules.rs` and are pure
functions of the 2-hop view.

| Pseudocode | Code |
|---|---|
| Alg. 1 line 1: contracted, G(N1(p)) connected, G(N1 ∪ N2 ∪ {p}) ∉ Π | `lesc()`, `ring_connected()`, `visible_team_in_pi()` |
| Alg. 1 lines 2–3: N1(p) = {q} or {q,r} → expand toward q | `Rule::LescL3` |
| Alg. 1 lines 4–7: three neighbours, q central; \|N1(r)\|>2, \|N1(q)\|>3, \|N1(s)\|>2 | `Rule::LescL7`, `View::cont_degree()` |
| Alg. 2 line 1: contracted, G(N1(p,ic)) connected, G(N1(p,c) ∪ N2(p) ∪ {p}) ∉ Π | `chle()` |
| Alg. 2 lines 2–3: N1(p,ic) = {q} | `Rule::ChleL3` |
| Alg. 2 line 5: two neighbours, one is `in` → toward it | `Rule::ChleL5` |
| Alg. 2 line 6: two contracted neighbours → toward either | `Rule::ChleL6` |
| Alg. 2 lines 8–10: three neighbours including an `in` node → toward it | `Rule::ChleL10` (flags the case "more than one `in`", which line 9 assumes impossible) |
| Alg. 2 line 11: three contracted neighbours + degree test → toward central q | `Rule::ChleL11` |
| Section 2 movement: expanded particle contracts into an empty target | `Rule::Contract` (`analyse_expanded()`) |

"G(N1) connected" uses the fact that a node's six neighbours form a cycle:
a subset induces a connected subgraph exactly when it is one contiguous arc.

## 3. Hand-worked example (first exercise): `ring6`

Six particles around one empty node. Reproduce with `silbot show ring6`.

```
 . o o .          o contracted, * hole node (in), . exterior (out)
. o * o .
 . o o .
```

The hole is `(0,0)`. Every particle has exactly the same kind of view
(neighbours listed in global direction order d0..d5):

| p | node | d0 d1 d2 d3 d4 d5 | N1(p,ic) | connected | in Π | eligible move |
|---|---|---|---|---|---|---|
| 0 | (-1,0) | I C O O O C | 3 | yes | no | expand d0 → (0,0), line 10 |
| 1 | (-1,1) | C I C O O O | 3 | yes | no | expand d1 → (0,0), line 10 |
| 2 | (0,-1) | C O O O C I | 3 | yes | no | expand d5 → (0,0), line 10 |
| 3 | (0,1) | O C I C O O | 3 | yes | no | expand d2 → (0,0), line 10 |
| 4 | (1,-1) | O O O C I C | 3 | yes | no | expand d4 → (0,0), line 10 |
| 5 | (1,0) | O O C I C O | 3 | yes | no | expand d3 → (0,0), line 10 |

Why line 10: N1(p,ic) is {ring neighbour, hole, ring neighbour}, a contiguous
arc of three with the hole in the middle; line 1 passes because p sees all
six ring particles within two hops (so the visible contracted set is not in
Π); lines 8–10 send p toward the `in` node. No particle is expanded, so no
contraction is eligible.

**A legal step** (`silbot run ring6 --sched seq --seed 1 --trace t.json`):

1. Event 0–1: particle 2 at (0,-1) looks, takes line 10 and expands along d5.
   It still occupies (0,-1); node (0,0) is now *semi-occupied* (empty, with an
   expanded particle's edge in it). (0,0) is still a hole node, the set of
   occupied + semi-occupied nodes is still connected, nothing else moved.
2. Event 2–3: particle 3 at (0,1) now sees particle 2 as `E`, but its own arc
   {(1,0) C, (0,0) I, (-1,1) C} is unchanged → line 10 again.
3. Event 4–5: particle 1 at (-1,1): its neighbour (0,1) is now expanded, so
   N1(p,ic) = {(0,0) I, (-1,0) C} → line 5, toward the hole.
4. The next activation of an expanded particle whose target is still empty
   contracts it into (0,0); the others pointing at (0,0) stay expanded
   (target occupied). The run ends with 2 adjacent leaders and no hole
   (18 events, 2 rounds).

The same run on the page: `web/planar.html?shape=ring6&sched=seq`, then step
with → and click a particle to see its 19-node view and the rule that fires.

Tests: `ring6_initial_observations_match_hand_trace`, `ring6_first_step_is_legal`.

## 4. Interpretation choices (open points to agree with the professor)

1. **What bounds a hole** (`--walls`, the page's "What bounds a hole"). Default
   `occupied`: any particle's node. With `contracted`, a hole "leaks" through
   expanded particles' nodes and is relabelled `out` after the first expansion,
   so CHLE stops filling it (`walls_contracted_relabels_holes`; annulus: 0/100
   successes).
2. **When an expanded particle may contract** (`--contract`, "Contract into").
   Default `any-empty`, the literal Section 2 wording. `in-only` lets it
   contract only into a hole node. `in-only` succeeds more often on larger
   holes (table below), but it is not what the paper says.
3. **The Π test in line 1** is applied to the visible set
   N1(p,c) ∪ N2(p) ∪ {p} only, as printed: `in` nodes are not part of it.
   Outcome A of section 6 depends on this.
4. **Tie-breaking** where the pseudocode says "expand toward q" with several
   candidates: first candidate in the particle's own (random) frame.

## 5. Results

Success = run settles (no enabled particle, nothing pending), no hole nodes,
1–3 mutually adjacent contracted particles, and the occupied + semi-occupied
set stayed connected after every move. Seeds 1..100 (random shapes 1..30),
default `--walls occupied`.

| Start shape | async, any-empty | async, in-only | seq, any-empty | seq, in-only |
|---|---|---|---|---|
| ring6 (6 particles) | 100/100 | 100/100 | 100/100 | 100/100 |
| hex2-hole1 (18) | 100/100 | 100/100 | 100/100 | 100/100 |
| two-holes (33) | 100/100 | 100/100 | 96/100 | 100/100 |
| hex3-hole7 (30) | 98/100 | 100/100 | 86/100 | 97/100 |
| annulus (42) | 18/100 | 71/100 | 49/100 | 58/100 |
| random:60,6,1 | 8/30 | 15/30 | 26/30 | 30/30 |
| random:150,15,2 | 0/30 | 0/30 | 6/30 | 10/30 |
| random:300,30,3 | 0/30 | 0/30 | 0/30 | 4/30 |

Each cell is one `silbot sweep`, for example
`silbot sweep annulus --seeds 1..100 --sched async --contract in-only`.

Simply connected shapes (line5, hex2, triangle4) succeed in every run with
both LESC and CHLE, and CHLE produces the same event sequence as LESC on
them, as Section 5 states. Adversarial delay changes little (annulus,
async any-empty: 18, 20, 21 successes for delay 0, 3, 10), so the failures
are not a timing artefact.

**Connectivity.** No run broke the occupied + semi-occupied connectivity
invariant: about 1,400 runs across presets, random shapes, both schedulers,
both contract rules and delays up to 10. The checker is itself tested on a
deliberately disconnecting move.

## 6. Runs that end outside Theorem 5.1's conclusion (outcomes of this implementation)

These three runs are reproducible outcomes of this implementation and of its
interpretation choices (section 4). They are **not** counterexamples to
Theorem 5.1: each of them passes through the **line-9 fallback**, a state the
paper's argument excludes. Line 9 of Algorithm 2 assumes that a particle whose
N1(p,ic) is a connected arc of three nodes has at most one `in` node among
them; in these runs some particle has two or more (several interior
neighbours). The pseudocode says nothing for that case, so this implementation
falls back to the first `in` node in the particle's own frame and counts the
case (`line9_anomalies` in the status, "line 9 saw >1 hole node" on screen).
From the first fallback on, the run is outside what the theorem speaks about.
What the runs do show is where the conference version's rules, read with our
choices, lead once such a state is reached; whether the paper's model can
reach it at all is open (see the end of this section). Each run is a fixture
in `planar/tests.rs` (`deviation_*`), so any change to the rules or the model
shows up, and the line-9 counts below are checked against the runs
(`section6_names_the_line9_fallback_of_each_run`).

**A. A hole left next to the leaders** — `silbot run hex3-hole7 --sched seq --seed 42 --final`.
Line-9 fallback: 4 times. The run settles (no particle is enabled) with three
mutually adjacent contracted particles beside the last hole node. Each of them
sees exactly those three contracted particles within two hops, so line 1's Π
test, applied to the visible contracted set only (choice 3), says "done", and
every other neighbour of the hole is already expanded toward an occupied node.
The final configuration still has a hole, a state that property P1 ("every
vertex not in Π has an outgoing expansion edge") rules out for the executions
the theorem covers.

**B. Isolated leaders** — `silbot run annulus --seed 4 --final` (async).
Line-9 fallback: 19 times. Compaction succeeds (no hole node is left), but
three contracted particles remain far apart. A particle that contracts into a
hole node is often surrounded only by expanded particles, so it sees no other
contracted particle within two hops and, by the same visible-set Π test
(choice 3), considers itself a complete leader team; this happens in several
places in one run.

**C. Livelock** — `silbot run random:150,15,2 --sched seq --seed 8 --max-rounds 60`.
Line-9 fallback: 1 time. One particle shuttles between two nodes of a pocket
until the round limit: contracting into the `in` node encloses the node it
just left, which the exterior oracle then labels `in` (walls = occupied,
choice 1), and line 5 sends it back. The theorem's termination argument
(property P3, the configuration graph H is acyclic) relies on each
contraction removing an `in` node; in this run each contraction also creates
one.

**The line-9 fallback in general.** Reachable configurations with two or more
`in` nodes among a three-node arc were observed in many runs, not only these
three; the code always takes the first one and counts the case. Questions to
settle against the IEEE Access version: whether such states are reachable in
the paper's model at all (or only with our exterior oracle and hole
boundary), what line 9 should do in them, whether the Π test of line 1
includes `in` nodes, and whether rules were left out of the conference
version.

All three open on the page with the same settings, for instance
`web/planar.html?shape=hex3-hole7&sched=seq&seed=42`, then "To the end"; the
verdict at the end says how many times the line-9 fallback was used.

## 7. What the adaptation changed

The fork kept its own copy of the 3D engine (a Rust port with its own tests)
next to the planar model. This repository already has a 3D core that matches
the original JavaScript bit for bit (`fixtures/`, `scripts/check-wasm-parity.mjs`),
so only the planar model was taken as it is; the fork's 3D changes were
re-implemented on our engine as options.

**Planar model, unchanged in behaviour.** Every file of `planar/` is the
fork's, with three mechanical changes: the generator moved into its own module
(`planar/rng.rs`, the same SplitMix64); `HashMap`/`HashSet` became
`BTreeMap`/`BTreeSet`, and the exterior flood fill a dense grid (same results,
no hash-order dependence); and two clippy fixes (`matches!`, a doc comment).
All 31 of the fork's planar tests are here and pass. On 25 commands of
sections 3, 5, 6 and 8 (presets, shows, runs with `--final`, `--json`,
`--trace`, `--rounds`, `--max-steps`, `--max-rounds`, and three sweeps) our
CLI's output is byte-identical to the fork's; the table of section 5 was
re-run in full on this port and matches every cell.

**Fixes after review (which change no documented output).**
*One step is one event.* The fork's sequential scheduler ran a particle's
Look and Act in one `step`, so `--max-steps N` could stop one event late
(`run annulus --sched seq --max-steps 501` gave 502 events) and the page's
replay `seek(k)` could land on event k + 1. Here each `step` is one event in
both schedulers; in `seq` the Act still follows its Look at once. Event
indices, counts and traces of complete runs are unchanged, and `--max-steps N`
now stops after exactly N events in both (in `seq` possibly between a Look
and its Act). Re-checked on 2 Dec 2026 against the fork's CLI: 22 commands
(sections 3, 5, 6 and 8, traces and CSVs included) are byte-identical except
that `seq` run with a step limit, which now stops at 501.
*Inputs are checked.* Node coordinates must satisfy |q|, |r| ≤ 2^20 and the
bounding box at most 2^22 nodes (far-apart nodes used to wrap into
neighbours); `--delay` is 0..=1000 at every entry point (CLI, JSON request,
Wasm), and its draw is computed in 64 bits (it wrapped on wasm32 at
4294967295 and trapped). A JSON request takes inline specs only (below).
*A deferred Act is not a step* (second review). With `--sched async --delay K`
a deferral used to end a `step` with no event, so the page's `step_many(1)`
could report a step while the event count stayed put (ring6, seed 1, delay
20: the seventh step). Now the scheduler moves on to the next particle within
the same `step` until an event happens (bounded by `MAX_DEFERRALS_PER_EVENT`,
10^6, which is never reached in practice: an Act is then executed), so every
step is exactly one event. The draws and events are the same as before, only
grouped differently. Re-checked against the fork's CLI: 61 commands (sections
3, 6 and 8, the whole section 5 table, the delay sweeps of section 5, and full
runs with `--delay` 3 to 1000 with traces and CSVs) are byte-identical, and
so are 9 delayed runs with `--max-steps` 7, 50 and 500 (the step limit
already counted events).

**CLI.** `silbot presets | show | run SPEC | sweep` as in the fork, plus
`silbot planar …` as an explicit prefix. `silbot run` with no argument or with
the path of a JSON file is still the 3D runner (the hub sends it a JSON
request on stdin), and a request `{"planar": {"spec": "ring6", "sched": "seq",
"seed": 1}}` on stdin runs the planar model and answers
`{"model": "planar", "spec": …, "status": {…}}` (add `"rounds": true` for the
per-round rows). A JSON request takes inline specs only (a preset,
`random:N,H,SEED`, `q,r` pairs or ASCII art): `file:PATH` is refused there, so
a request cannot read local files, and spec errors give a position, not the text. The fork's `cavity3d` command is not here: the 3D runner is
`silbot run [config.json]`.

**Web.** `web/planar.html` is rebuilt on our visual kit (`web/kit/`): the
settings panel is the kit's schema, grouped by the assumption axes with the
fixed ones shown as fixed rows; the inspector draws the 19-node view in the
particle's own frame; every colour is a design token; the page has links,
shortcuts and themes like the 3D page. `PlanarEngine` is in
`crates/silbot-wasm/src/planar.rs`, built into the same `web/pkg` as the 3D
core.

**3D push chains (fork commit `113bd3a`).** In the fork the whole push chain
started in the same frame, so particles in the middle expanded with nothing
expanded toward them; the fork changed this to an outward wave. Here this is
the setting `push_order` (`"simultaneous"`, the default and the recorded
behaviour, or `"outward"`; the page's Movement group, the CLI's JSON request,
`docs/core-schema.md`). With `outward`, the chain is planned first, only the
pushed particle expands, each next particle expands once the particle behind
it is fully expanded toward its node, and contractions run back from the free
end. The 3D HUD also reports rounds (one action per particle per round) and
how many particles expanded and contracted in each. Tests in
`crates/silbot-core/src/push_wave_tests.rs`:
`expansion_wave_starts_at_the_pushed_particle`,
`no_particle_expands_without_being_pointed` (a whole fill),
`round_status_counts_expansions_and_contractions` and the others there
(a solidified chain member cancels its chain; rounds never stall a run).
Differences from the fork's 3D engine: a particle follows the one move its
rule chooses (the fork searches the candidates with backtracking), under the
connected policy each planned link is checked again when it starts (against
a component count over the cells particles physically hold, which also
corrects the count on `main`: `docs/core-schema.md`, "Connectivity"), a
solidified chain member cancels the rest of its chain, a frame is not split into
sub-steps (that would change the recorded runs), and the whole-fill test uses
the cavity of `fixtures/small_cavity_fill.json`, because the default tunnel
does not complete in either order on this engine.

## 8. Reproducing

```sh
cargo test --workspace                      # 84 tests: 36 planar, 15 push order, chains and rounds, 5 contact graph, 3 CLI, the rest 3D
cargo build --release -p silbot-cli         # builds target/release/silbot
./target/release/silbot presets
./target/release/silbot show ring6          # every particle's view and eligible move
./target/release/silbot run ring6 --sched seq --seed 1 --progress --final
./target/release/silbot run annulus --seed 4 --final --trace annulus4.json --rounds annulus4.csv
./target/release/silbot run annulus --max-steps 500    # step limit
./target/release/silbot sweep hex3-hole7 --seeds 1..100 --sched seq
echo '{"planar": {"spec": "ring6", "sched": "seq", "seed": 1}}' | ./target/release/silbot run
./scripts/build-wasm.sh                     # web/pkg (Wasm)
node scripts/check-wasm-parity.mjs          # native vs Wasm: 6 3D fixtures, 42/42 planar runs, entry-point checks
node scripts/serve.mjs                      # open http://localhost:8000/web/planar.html
```

Trace format (`--trace`): options (including `max_rounds` and `max_steps`),
direction table, initial nodes, each particle's frame, then one JSON object
per event (`look` with the decision and rule, `expand`, `expand-blocked`,
`contract`, `contract-blocked`) with event index and round, then one
compaction-status object per round (`rounds`), and the final status.

Per-round compaction status (`rounds` in the trace, `--rounds FILE` as CSV,
`--progress` on screen): round number, whether it completed, events so far,
expansions / contractions / blocked expansions / blocked contractions during
the round, and the contracted particles, expanded particles and hole nodes
when it ended. A run stopped by `--max-steps` or `--max-rounds` ends with a
row marked incomplete, so the rows always add up to the run's totals
(test `round_log_adds_up_to_the_run_totals`). The final status also counts
blocked contractions. The step limit stops after exactly N scheduler events
(`step_limit_stops_after_exactly_n_events`); verdict `step-limit`.

**Checked (2 Dec 2026, this repository).** `cargo test --workspace`: 64/64
pass (77/77 after the review fixes of section 7, 84/84 after the second review, whose re-check against the
fork's CLI is described there). The section 5 table reproduces in every cell (about two CPU-minutes for
the whole table), the section 6 runs give the same output as the fork's CLI,
and the rules were not changed. `scripts/check-wasm-parity.mjs` gives 42/42
identical final statuses between the CLI and the Wasm engine. In headless
Edge, `scripts/ui-check.mjs` loads `web/planar.html`, steps by event and by
round, opens a particle's 19-node view, rewinds with the replay slider, runs
to the verdict and checks the console stays clean; `scripts/responsive-check.mjs`
checks its layout from phone to desktop.

## 9. Limitations

* Exterior awareness is a global oracle, not a model of local sensing.
* The asynchronous scheduler is a seeded fair random adversary, not an
  exhaustive search over schedules; a passing sweep is evidence, not proof.
* Leader correctness is judged on the final configuration only.
* The IEEE Access extended version has not been compared.
