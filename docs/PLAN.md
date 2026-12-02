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

## Visual Plan (Fable Tasks S1–S8, aligned to LCMmodel)
**Status (2 Dec 2026): S1–S8 implemented (hub `sim_tasks` S#58–S#62).** The page is built on the vendored kit; the checks are `scripts/{kit,tokens,ui,responsive,embed,docs}-check.mjs` and `scripts/gen-flowcharts.mjs --check`. Not drawn, because the core does not expose them: the individual contenders of a conflict, a clickable hole cycle, a preview of the bond a move would break, pin dots on a particle's faces. An expanded particle is still the stretch pose, not a capsule.

SILBOT already shares LCM's `.panel`/`.btn`/`.keep` chrome, making it the fastest first adopter of `web/kit/`:
- **S1–S2:** Vendor `web/kit/{tokens.css,chrome.css,icons.js}`, add `system → light → dark` (`silbot-theme`), replace Unicode/emoji icons with `data-icon`, drive WebGL2 clear/fog/structure/wall/cavity/particle colours from CSS token uniforms so dark mode renders legibly.
- **S3–S5:** Align view tools column + 48 px view cube, split `#settings` (model) from `#view_panel` (cutaway/structure), declarative `web/settings.js` via `settings-kit.js`, `#overlay2d` projected labels/rings + 12-neighbour local view + 4-beat per-turn inspection.
- **S6–S8:** Shareable links, `?embed`, generated `web/docs.html` flowcharts, software-WebGL headless Chrome checks (`S7`), and 3D visual marks for new matter axes (orientation gizmos, circuit tubes + beep pulses, hole rims, component tints, expanded capsules).
