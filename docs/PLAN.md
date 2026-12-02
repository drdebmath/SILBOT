# SILBOT Feature, Assumption & Visual Plan

*Centralized master plan: `/Users/debasish/Research/lean-hub/builds/simulator-master-plan.md` · Visual design plan (Fable): `/Users/debasish/Research/lean-hub/builds/simulator-visual-design-plan.md`.*

## Current Status & Open PR Alignment
- **Local vs `origin/main`:** The complete Rust + WebGL2 WASM rebuild (`crates/silbot-core`, `crates/silbot-cli`, `crates/silbot-wasm`, `web/`, `fixtures/`, `scripts/`, `docs/core-schema.md`) is built and verified locally (~80× faster natively, ~59× in WASM) but **uncommitted**. Commit it on `main` first (prereq **P4**).
- **Open PRs:**
  - **#2 (`updated`, July 2026):** Targets deleted legacy JS `js/simulator.js`. Cannot merge onto the Rust rewrite; **close PR #2** after capturing its useful mechanics (`removeFunnels`, `checkTrapped`, `scanForStrandedAgent`, `checkIfSimulationComplete`, `forceSolidifyAll`, `processSolidifyQueue`) as a Rust `silbot-core` task below.

## Target Structure Alignment
- Already matches the target Rust workspace layout (`crates/silbot-{core,cli,wasm}`, `web/`, `fixtures/`, `scripts/`, `docs/core-schema.md`).
- Vendor `web/kit/` from `LCMmodel` + add `scripts/kit-check.mjs` and headless Chrome WebGL page checks in CI.

## Missing Mobility Matters Assumptions (`programmable-matter`)
Tracked as MCP `sim_tasks` (`simulator="silbot"`):
1. **`pr-followup` (from PR #2):** Port trapped-agent detection (`checkTrapped`, `scanForStrandedAgent`), completion detection, `removeFunnels`, and `forceSolidifyAll` cleanly into `silbot-core` + CLI/WASM.
2. **`orientation:none,chirality,direction,full`:** Per-particle local HCP coordinate frames, chirality flips, and single-axis agreement in `silbot-core`.
3. **`scheduler:weak,strong,sequential,synchronous`:** Discrete activation schedulers (sequential, synchronous, weak/strong asynchronous with target-conflict resolution) alongside the continuous `dt` tick mode.
4. **`communication:local,circuits`:** Explicit 12-neighbour local message passing + reconfigurable amoebot circuits (pin configurations and beeps).
5. **`memory:oblivious,constant` & `algorithm:randomized`:** Strict oblivious vs constant-bit finite-state particle memory + deterministic vs per-activation randomized rule engine.
6. **`shape:holes,simply-connected` & `connectivity:connected,may-disconnect`:** General 2D/3D target shapes with hole detection, connected-component tracking, and connectivity-preservation move guards (including amoebot head/tail expansion).

## Planar paper model and push order (adapted from the fork sohilthakur11/SILBOT-xx)
**Status (2 Dec 2026): adapted on branch `adapt-fork-chle`** from the fork's commits `dcc1d13` and `113bd3a` (merge base `11e5c06`), not merged into `main`.
- **Planar model (O3: CHLE in the paper's model):** `crates/silbot-core/src/planar/` (lattice, 2-hop view, exterior oracle, LESC and CHLE rules, asynchronous scheduler, Theorem 5.1 checks), all 31 of the fork's tests; CLI `silbot presets | show | run SPEC | sweep` and a `{"planar": …}` JSON request for `silbot run`; `PlanarEngine` in `crates/silbot-wasm`; page `web/planar.html` on the kit; chart 8 of `web/docs.html`. Results and the three runs that end outside Theorem 5.1's conclusion (each through the line-9 fallback, a case the paper excludes) are in `docs/chle.md` and reproduce exactly.
- **3D push order:** `push_order: "outward"` (default `"simultaneous"`, the recorded behaviour) and per-round reporting in the HUD.
- **Connectivity count corrected (behaviour change under `connectivity: "connected"`, both push orders):** components are now counted over the cells particles physically hold (`docs/core-schema.md`, "Connectivity"). `main`'s count made the particle on a move's target node invisible, so the connected policy refused pushes that keep the particles connected (48 default-tunnel runs: 15,912 refusals on `main`, now 3,216 with `simultaneous` and 4,768 with `outward`, no disconnection in any); connected-policy runs differ from `main`. The default `unchecked` policy and the 6 parity fixtures are unchanged.
- **Open:** compare with the IEEE Access extended version of the paper; model exterior awareness locally instead of the global flood fill; an exhaustive (not random) adversary for small shapes; decide with the professor the open points of `docs/chle.md` section 4.

## Visual Plan (Fable Tasks S1–S8, aligned to LCMmodel)
**Status (2 Dec 2026): S1–S8 implemented (hub `sim_tasks` S#58–S#62).** The page is built on the vendored kit; the checks are `scripts/{kit,tokens,ui,responsive,embed,docs}-check.mjs` and `scripts/gen-flowcharts.mjs --check`. **S8 remainder (2 Dec 2026, `visuals.rs`):** the five marks the core did not expose are drawn: the contenders of a conflict (the cell ringed, the winner's line solid, the others dashed; under `weak_async` a ring on each particle that has looked and not yet acted), a clickable hole cycle (the HUD's Holes row shows one hole's rim and cells in full, then the next), the bonds a pending move would break (dashed lines, and a row in the inspector), pin dots on a selected particle's 12 faces (faint free, solid bonded, lit beeping), and an expanded particle as a capsule with a ghost on the node it reserves. Each has a switch in the view panel's Marks group. The "Fillable cavity" scenario fills to the last cell (`docs/core-schema.md`, section 10).

SILBOT already shares LCM's `.panel`/`.btn`/`.keep` chrome, making it the fastest first adopter of `web/kit/`:
- **S1–S2:** Vendor `web/kit/{tokens.css,chrome.css,icons.js}`, add `system → light → dark` (`silbot-theme`), replace Unicode/emoji icons with `data-icon`, drive WebGL2 clear/fog/structure/wall/cavity/particle colours from CSS token uniforms so dark mode renders legibly.
- **S3–S5:** Align view tools column + 48 px view cube, split `#settings` (model) from `#view_panel` (cutaway/structure), declarative `web/settings.js` via `settings-kit.js`, `#overlay2d` projected labels/rings + 12-neighbour local view + 4-beat per-turn inspection.
- **S6–S8:** Shareable links, `?embed`, generated `web/docs.html` flowcharts, software-WebGL headless Chrome checks (`S7`), and 3D visual marks for new matter axes (orientation gizmos, circuit tubes + beep pulses, hole rims, component tints, expanded capsules).
