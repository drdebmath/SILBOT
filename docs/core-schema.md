# SILBOT Core Schema

Contract of `crates/silbot-core`. Both `silbot-cli` and `silbot-wasm` depend on these invariants.

## 1. Lattice Geometry & 12-Neighbour HCP Adjacency (`lattice.rs`)

Integer grid coordinates `(x, y, z)` map to Hexagonal Close-Packed (HCP) world coordinates:

- `DX = 1.0`
- `DY = sqrt(3) / 2`
- `DZ = sqrt(6) / 3`
- If `y % 2 != 0`: `worldX += 0.5`
- If `z % 2 != 0`: `worldX += 0.5`, `worldY += 1 / (2 * sqrt(3))`

Default block dimensions: `width = 14`, `height = 12`, `depth = 30`.

Each lattice node has 12 unit-distance HCP neighbours (`hcp_neighbors(pos)`, `HCP_NEIGHBOR_COUNT = 12`):
- Ports `0..6`: 6 in-plane XY hexagonal neighbours in CCW order starting from `+X`.
- Ports `6..9`: 3 out-of-plane `+Z` neighbours.
- Ports `9..12`: 3 out-of-plane `-Z` neighbours.
- `hcp_opposite_port(p)` is an exact involution: `hcp_neighbors(hcp_neighbors(a)[p])[hcp_opposite_port(p)] == a`.

## 2. Undulating Cavity, Target Shapes & Hole Analysis (`lattice.rs`, `structure.rs`)

### Default Tunnel (`shape = "default_tunnel"`)

At each depth slice `z`:

- `centerX = width / 2 + sin(z * 0.25) * 1.5`
- `centerY = height / 2 + cos(z * 0.2) * 1.0`
- `radius = 2.2 + sin(z * 0.4) * 0.6`

A cell `(x, y, z)` is cavity iff `x > 1`, `x < width - 2`, `y > 1`, and either `hypot(x - centerX, y - centerY) < radius` (interior tunnel) or `y > centerY && |x - centerX| < radius + 0.5 && y < height` (top shaft). All transcendentals use `libm` so native and `wasm32-unknown-unknown` agree bit-for-bit.

Solid nodes exclude cavity cells and top-shaft cells (`y > centerY && |x - centerX| < radius + 0.5`) and receive role colors in priority order:
1. `structure` (`#e2e8f0`)
2. `wall` (`#94a3b8`) if any 3x3x3 neighbor is cavity
3. `top` (`#b4a4c4`) if `y >= height - 2` (clickable for funnel placement)
4. `cutEdge` (`#8a7a9e`) if `y > centerY && |x - centerX| in [radius + 0.5, radius + 1.5]`

### Shape Presets & Hole Analysis (S#31)

When `cavity_cells` is omitted, `shape` selects the cavity generator (`build_shape_cavity`):
- `"default_tunnel"` (alias `"default"`, default): original undulating tunnel (0 holes).
- `"simply_connected_box"` (alias `"simply_connected"`): compact 3D rectangular chamber (0 holes).
- `"hollow_ring"` (aliases `"ring"`, `"torus"`): 3D hollow ring cavity surrounding 1 central solid pillar (1 hole).
- `"multi_chamber_holes"` (alias `"holes"`): 3D chamber cavity enclosing 2 separated solid pillars (2 holes).

`analyze_shape_holes(&cavity_cells)` computes a deterministic `ShapeAnalysis` (both 3D sealed voids and through-pillar holes):
- `cavity_cell_count`, `cavity_components`, `hole_count`, `hole_cells`, `hole_boundary_cells`, `is_simply_connected`.
- Hole-boundary cavity cells are flagged in `CellGrid` (`is_hole_boundary(pos)`).

## 3. Randomness (`rng.rs`)

Deterministic Mulberry32 PRNG (`seed == 0` normalizes to `1`). Creating an agent draws 3 base values in fixed order:
1. Channel color index (`0..5`)
2. `prefDirZ` (`+1` if `> 0.5` else `-1`)
3. `prefDirX` (`+1` if `> 0.5` else `-1`)

Under default assumptions (`OrientationModel::Full`, `AlgorithmMode::Deterministic`, `SchedulerMode::Continuous`), no additional RNG values are drawn, preserving 100% bit-for-bit parity with the recorded JS fixtures.

## 4. Agent State Machine, Push Chain & PR #2 Mechanics (`agent.rs`, `sim.rs`)

### Default Continuous Mode (`scheduler = "continuous"`)
- States: `CONTRACTED` -> `EXPANDING` -> `CONTRACTING` -> `CONTRACTED`, or `SOLIDIFIED`.
- Phase advance: `progress += (dt * 1.2) * speed_multiplier` (`5.0` while falling, `1.2` otherwise).
- At `EXPANDING` completion (`progress >= 1.0`), occupancy hands off from `(x, y, z)` to `(target_x, target_y, target_z)`.
- Auto-fill injects a particle at every funnel whenever `spawn_timer >= spawn_interval` (default `0.3`), resetting `spawn_timer = 0.0`.
- Move target priority: straight down `(0, -1, 0)` -> diagonal falls `[(0,-1,1), (0,-1,-1), (1,-1,0), (-1,-1,0)]` -> top-layer trench guiding (`y >= height - 2`) -> horizontal cavity moves `[(0,0,prefZ), (0,0,-prefZ), (prefX,0,0), (-prefX,0,0)]` excluding `last_pos`.
- An idle agent with `!can_move_further` solidifies: removes itself from cavity, marks the cell as wall, clears occupancy, increments `solidified_count`, and logs a milestone every 10 solidifications.

### Push order and rounds (opt-in; adapted from sohilthakur11/SILBOT-xx `113bd3a`)
- `push_order = "simultaneous"` (default): the JS behaviour above. The push recurses along the chain and every particle with a free target starts at once, so a particle in the middle of a chain can expand with nothing expanded toward it, and the upper part of the chain waits for the next injection.
- `push_order = "outward"`: `trigger_push` first plans the chain along each particle's chosen move (`plan_push_chain`, no move starts; a dead-end particle that cannot move further solidifies, as before) and reserves the free cell at its end. Only the pushed particle expands; every other particle on the chain keeps its move in `Agent::planned` and starts expanding once the particle behind it is fully expanded toward its node (`start_pointed_expansions`). An `Expanding` particle whose target node is still held by the particle it pushes holds at `progress == 1.0` (`Agent::waits_for`, `advance_phase_held`), so contractions run back from the free end and no two particles ever stand on one node. The injected particle also holds until the pushed one has left the mouth. When a chain member solidifies (forced, stranded or otherwise) it leaves the chain (`break_chain`): planned particles ahead of it drop their plans and the reserved free cell is released, and every particle behind it that was expanding into its node is retracted to its own node (`release_followers`, `retract_expansion`), so nobody ever moves into a solidified cell; an `Expanding` particle whose target has become a wall is retracted before any hand-off. Continuous mode only. Under `connectivity = "connected"` every planned link is checked when the chain is planned and again when it starts, against the configuration of that moment; a link refused at its start breaks the chain as a solidified member does (counted in `connectivity_rejections`).
- Rounds (reporting only, both orders): in continuous mode a round lasts `round_duration() = 1 / (agent_speed * min(fall_multiplier, move_multiplier))`, the slowest single action, so every particle can finish one action within it. Rounds are counted while particles are active and either auto-fill is on or a particle is moving. `RoundStats` holds the particles that started an expansion and that finished contracting in the round, and the expanded / contracted particles when it ended; `state_counts()` gives contracted, expanding, holding, contracting, solidified. A frame longer than a round closes every round it covers, counted in O(1) per frame (`advance_round_clock`), so any `agent_speed` is safe; a non-finite or non-positive round length (for example `agent_speed` 0, negative or so large that the length rounds to 0) closes no round. A particle still advances at most one phase per `update` (frames are not split, to keep the recorded runs). Rounds never change the run.

### Connectivity (`connectivity`, S#31)
- **Contact graph.** Its vertices are the active (not solidified) particles. A particle *physically holds* its node and, while `EXPANDING` (also while holding fully expanded), the node it expands into; a `CONTRACTING` particle holds only its new node. A cell that is only reserved for a planned move (`push_order = "outward"`: the free cell at the end of a chain names the planned particle in the grid) is held by nobody. Two particles touch when a cell one holds is the same as, or an HCP neighbour of, a cell the other holds; a pusher expanding into the node of the particle it pushes therefore touches it.
- `component_count` and `max_component_count` count the components of this graph (`count_particle_components`). The grid's occupant of a cell is not always a holder (a reserved cell, or under `outward` the node of a pushed particle, which shows the pusher), so the count checks every look-up against the cells the occupant holds and finds held cells the grid does not show separately. `contact_graph_tests.rs` compares it with a brute-force count over held cells in thousands of states (both push orders, both checked policies, injections, forced solidification, a discrete scheduler).
- **Move guard** (`connectivity = "connected"`, `move_preserves_connectivity`): a move is allowed when the count after it is not larger than now. After the move the particle holds only its target and everyone else stays as now, so moving into the node of a particle being pushed keeps contact with it.
- **Change from `main` (2 Dec 2026).** `main` counted components with a search over grid look-ups. In the after-move count every look-up of the target node returned the mover, so a contracted particle on that node (the one being pushed) was invisible and, with no other neighbour, counted as a component of its own: pushes at the funnel mouth were refused that keep the particles connected. The connected policy therefore refuses fewer moves than on `main` under both push orders (48 default-tunnel runs, seeds 1..8, `dt` 0.017/0.05/0.1, speed 1/2, 500 steps: 15,912 refusals on `main` with the simultaneous order; now 3,216 with `simultaneous` and 4,768 with `outward`; no disconnection in any of them; counts confirmed by an independent review), and its runs differ from `main`'s. The count was only ever too high, never too low, in those runs. `unchecked` (the default) never uses the count for a decision, and the 6 parity fixtures are unchanged.

### PR #2 Mechanics (S#26, opt-in)
- `check_trapped(agent_id)`: BFS push-closure deadlock check returning `true` iff an idle particle cannot reach any empty candidate cell or actively moving particle.
- `scan_for_stranded_agent()`: scans active particles for trapped idle agents and solidifies at most one per `trapped_scan_interval` (deepest cavity particle first). Enabled by `detect_trapped = true`.
- `remove_funnels()`: removes all placed funnels, halts auto-fill, and returns the count removed.
- `force_solidify_all()` & `process_solidify_queue(dt)`: queues all remaining active agents bottom-up and solidifies them sequentially at `solidify_queue_interval` (default `0.08s`).
- `check_simulation_complete()`: detects cavity exhaustion or all-funnels-blocked + all-active-trapped states, triggers `remove_funnels()` and `force_solidify_all()`, and marks `simulation_complete = true` once drained. Enabled by `auto_complete = true`.

## 5. Mobility Matters Programmable-Matter Axes (`config.rs`, `comm.rs`, `sim.rs`)

All fields on `SimConfig` use `#[serde(default)]` and default to parity-preserving values:

| Field | Type / JSON Values | Default | Axis / Task |
|---|---|---|---|
| `seed` | `u32` | `42` | PRNG seed |
| `block` | `{ width, height, depth }` | `14 × 12 × 30` | Lattice dimensions |
| `cavity_cells` | `Option<Vec<[i32; 3]>>` | `null` | Explicit cavity override |
| `spawn_interval` | `f64` (seconds) | `0.3` | Auto-fill injection cadence |
| `agent_speed` | `f64` | `1.2` | Continuous phase speed |
| `fall_multiplier` | `f64` | `5.0` | Continuous falling speed multiplier |
| `move_multiplier` | `f64` | `1.2` | Continuous horizontal speed multiplier |
| `detect_trapped` | `bool` | `false` | S#26 periodic stranded scan |
| `trapped_scan_interval` | `f64` (seconds) | `0.35` | S#26 scan cadence |
| `solidify_queue_interval` | `f64` (seconds) | `0.08` | S#26 gradual solidify cadence |
| `auto_complete` | `bool` | `false` | S#26 auto completion & funnel removal |
| `orientation` | `"full"`, `"direction"`, `"chirality"`, `"none"` | `"full"` | S#27 per-particle local HCP `LocalFrame` |
| `scheduler` | `"continuous"`, `"sequential"`, `"synchronous"`, `"weak_async"` (`"weak"`), `"strong_async"` (`"strong"`) | `"continuous"` | S#28 activation scheduler |
| `communication` | `"implicit"`, `"local"`, `"circuits"` | `"implicit"` | S#29 local messaging & amoebot pin circuits |
| `circuit_pins_per_edge` | `u8` (`1..=4`) | `2` | S#29 pins per bonded HCP edge |
| `pin_policy` | `"global_and_planar"`, `"all_connected"`, `"isolated"` | `"global_and_planar"` | S#29 internal pin-partitioning policy |
| `memory` | `"standard"`, `"oblivious"`, `{"constant_bits": k}` (`k` clamped `1..=16`) | `"standard"` | S#30 particle memory bound |
| `algorithm` | `"deterministic"`, `"randomized"` | `"deterministic"` | S#30 rule & tie-break selection |
| `shape` | `"default_tunnel"`, `"simply_connected_box"`, `"hollow_ring"`, `"multi_chamber_holes"` | `"default_tunnel"` | S#31 target cavity topology |
| `connectivity` | `"unchecked"`, `"connected"`, `"may_disconnect"` (`"may-disconnect"`) | `"unchecked"` | S#31 particle-graph connectivity policy |
| `push_order` | `"simultaneous"`, `"outward"` | `"simultaneous"` | Push-chain start order (section 4; from sohilthakur11/SILBOT-xx) |

### Headless CLI / WASM Extra Request Fields
- `steps`, `trace_every`, `inject_steps`, `force_solidify_at_step`, `remove_funnels_at_step`: `u64`, so a request means the same on native and wasm32 (`steps` is clamped to `1..=200000`; `2^32` clamps, it does not wrap). `dt` must be finite and positive, then is clamped to `0.001..=1`.
- `funnels`: absent means the default funnel; an explicit `[]` stays empty (a replay of a run whose funnels were removed).
- `include_telemetry: Option<bool>`: forces emission of `telemetry` even under default assumptions.
- `force_solidify_at_step: Option<u64>`: invokes `force_solidify_all()` on the specified step.
- `remove_funnels_at_step: Option<u64>`: invokes `remove_funnels()` on the specified step.

When all S#26–S#31 fields and `push_order` are at their defaults (and `include_telemetry`, `force_solidify_at_step`, `remove_funnels_at_step` are omitted), `telemetry` is omitted from the JSON output so all 6 parity fixtures stay bit-for-bit identical.

## 6. Telemetry Schema (`SimTelemetry`)

Returned by `Simulator::telemetry()` and included as `telemetry` in CLI/WASM JSON when any extension axis or `include_telemetry: true` is active:

- **S#26:** `trapped_solidified_count`, `solidify_queue_len`, `simulation_complete`.
- **S#27:** `orientation`.
- **S#28:** `scheduler`, `scheduler_rounds`, `scheduler_activations`, `scheduler_epochs`, `conflict_aborts`.
- **S#29:** `communication`, `local_messages_delivered`, `circuit_count`, `circuit_beeps_sent`, `circuit_beeps_received`.
- **S#30:** `memory`, `algorithm`, `random_decisions`.
- **S#31:** `shape`, `hole_count`, `hole_cell_count`, `hole_boundary_count`, `is_simply_connected`, `connectivity`, `component_count`, `max_component_count`, `disconnection_events`, `connectivity_rejections`, `endpoint_connected`.
- **Push order and rounds:** `push_order`, `round_number`, `last_round` (`number`, `expanded`, `contracted`, `expanded_now`, `contracted_now`).

## 7. GPU Instance Layout (`frame.rs`)

Each sphere and funnel instance packs into 15 `f32` values (60 bytes):
`[pos.x, pos.y, pos.z, quat.x, quat.y, quat.z, quat.w, scale.x, scale.y, scale.z, r, g, b, roughness, metalness]`.

## 8. The planar paper model (`planar/`)

A separate model, not part of the 3D simulator: the SILBOT model of D'Angelo, D'Emidio, Das, Navarra and Prencipe (AAMAS 2020) on the triangular lattice, with Algorithms LESC and CHLE, adapted from sohilthakur11/SILBOT-xx. It has its own seeded generator (`planar::rng`, SplitMix64, as in the fork) so the recorded runs of `docs/chle.md` reproduce exactly. See `docs/chle.md` for the model, the rule-to-code map, the CLI and the runs that end outside Theorem 5.1's conclusion through the line-9 fallback (section 6).

## 9. Request bounds and the audit corrections (2 Dec 2026)

An independent audit found twelve defects; these are the rules that came out of it. Regression tests: `crates/silbot-core/tests/audit_fixes.rs`, `crates/silbot-core/src/audit_fix_tests.rs`, and the tests in `silbot-cli` and `silbot-wasm`. The six recorded 3D fixtures and the 42 planar tests are unchanged.

- **Bounds (`config::validate_request`).** The CLI, the headless WASM runner, the page's settings (`build_config`) and `Simulator::try_new` apply one check before anything is allocated: block sides `1..=1024`, coordinates within `±100000`, at most `1,000,000` cavity cells, `1024` funnels, a padded grid of at most `1,000,000` cells, and a finite positive `dt`. `Simulator::new` panics on such a request; use `try_new` for untrusted input. `CellGrid` grows through `ensure_contains`, which refuses (and changes nothing) past the limit.
- **One solidification.** `Simulator::solidify` is the only transition from active to wall. It refuses an already solidified particle, and under `connectivity = "connected"` a removal that would split the contact graph (counted in `connectivity_rejections`; the particle stays and is retried). An `EXPANDING` particle whose target has become a wall is retracted before the hand-off.
- **Connectivity of every transition.** Under `connected`, solidifications, spawns (one that touches nothing is refused) and the whole batch of a `synchronous` round (or the earlier looks of a `weak_async` tick) are validated against the configuration they produce, together, not one move at a time. Under `may_disconnect` runs may disconnect; `endpoint_connected` records whether the final configuration is connected.
- **Bonds are held cells.** Local messages and circuit bonds (`comm::held_bonds`) join particles through cells they hold (their node, and their target while expanding), never through a reservation. A reservation next to an isolated particle transmits nothing. `CircuitSummary::bonds` lists the bonded pin edges (`CircuitBond { from, to, global_port, pin }`); the page draws those, not shared membership.
- **Trap detection mirrors the move rule.** `candidate_positions_for_trapped` uses the same candidate set as the move (the top-layer rule included).
- **Frames are HCP symmetries.** `LocalFrame` is one of the 12 automorphisms of the HCP neighbourhood (`D3h`): `yaw` is `0..3` in steps of 120° (not 60°), `chirality` is the sign of the determinant, `z_sign` swaps the two hemispheres, and the same permutation holds on even and odd layers. `Direction` keeps one fixed axis; `Chirality` draws a rotation and a private handedness; `None` draws any of the 12.
- **Discrete modes take HCP steps only.** `sequential`, `synchronous`, `weak_async` and `strong_async` move to one of the 12 neighbours (`lattice_step_ok`). The legacy diagonal falls stay in `continuous`.
- **Epochs.** `scheduler_epochs` counts fair epochs (every particle activated at least once) separately from `scheduler_rounds` (ticks). `weak_async` looks in one tick and acts in a later one (`weak_pending`), so a move can be stale when it acts (`conflict_aborts`); `strong_async` stays atomic.
- **Memory bounds.** `oblivious` clears the staged message bytes and `constant_bits(k)` keeps communication state within `k` bits at the end of every communication step. Pin partitions are `u64` masks: `isolated` numbers its sets `local_port * pins_per_edge + pin` (up to 48).
- **Hole analysis uses HCP adjacency** (12 neighbours) for cavity components, the exterior flood and hole boundaries: a blind top-open well in a block is not a sealed void or a hole, and two HCP-adjacent cavity cells are one component.
- **The page** reports the real end of a run (`end_reason`: `cavity_filled` when no cavity cell is left, `stalled` when the run completed with cells still empty) and the remaining cells.

## 10. The fillable cavity and the read-only picture summaries (2 Dec 2026)

- **Fillable cavity (`preset = "fill"`).** The 3D scenarios that start from the default tunnel, and the "Narrow shaft", do not complete a fill in the JS-parity engine: a particle on the free top layer (`y >= height - 2`) always "can move further", so the funnel mouth never settles, and the shaft's side wings make a pile that jams under its funnel (it stands one cell above the cavity top). `Preset::FillableCavity` is a one-cell-thick slab (`x = 7`, `y = 2..=9`, `z = 10..=15`, 48 cells) with the funnel on its top cell, `(7, 9, 12)`. With the full common orientation it fills every cell: seed 42 ends in 1,868 ticks of 0.1 s with `remaining_cavity_cells = 0`, and seeds 1, 7, 99 and 12345 fill as well (`crates/silbot-core/src/fillable_cavity_tests.rs`). The page forces `auto_complete` for it, so the particles left at the funnel solidify and the run ends with `end_reason = cavity_filled`. The models without a common orientation (`direction`, `chirality`, `none`) leave particles circling in it, as in every cavity. The six parity fixtures, the default tunnel and the narrow shaft are unchanged.
- **Summaries for the pictures (`crates/silbot-core/src/visuals.rs`).** Read-only, computed on request: `Simulator::last_conflicts()` (`ConflictRecord { cell, contenders, winner }` of the last discrete tick: a `synchronous` round's proposals, a `weak_async` move found stale at its Act), `hole_groups()` (`HoleGroup { cells, rim }`, one per HCP-connected set of hole cells), `pending_move(id)` (the target of an expanded particle, a planned push, or a `weak_async` look not yet acted on), `weak_pending_ids()`, `bonds_broken_by_move(id, to)` (held neighbours of the cell that the cell `to` is not next to) and `pin_dots(id)` / `pins_per_edge()` (`PinDot { port, pin, bonded, beeped, circuit }` for each pin of the 12 faces, from the last round's `CircuitSummary::bonds`).
