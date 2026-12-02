# SILBOT — Programmable Matter Simulator (Rust + WebAssembly)

A high-performance 3D Hexagonal Close-Packed (HCP) lattice programmable-matter simulator rewritten completely in Rust, with both a native CLI and a pure-Rust WebAssembly + WebGL2 interactive 3D visualizer. A separate mode runs the planar paper model of D'Angelo et al. (AAMAS 2020), with its leader election (LESC) and hole compaction (CHLE) algorithms: see [docs/chle.md](docs/chle.md). The 3D demo does not run CHLE.

## Features

- **Pure-Rust Simulation Core (`silbot-core`)**: Deterministic, `#![forbid(unsafe_code)]`, zero-I/O engine using dense flat 3D lattice arrays (`CellGrid`), generation-stamped cycle detection (zero heap allocations in `trigger_push`), single-pass in-place active agent compaction, and `libm` transcendental math for bit-for-bit native == WebAssembly parity.
- **Pure-Rust WebGL2 3D Visuals (`silbot-wasm`)**: Complete offline 3D visualization in ~790 KB of WASM (3D core, renderer and the planar engine) with zero Three.js/CDN dependencies:
  - GPU-instanced PBR (`MeshStandardMaterial`-equivalent GGX + ambient/directional lighting) and `FogExp2` depth fog in GLSL ES 3.00.
  - A dozen instanced WebGL2 draw calls for the entire scene (static block, incrementally uploaded solidified walls, animated stretching/squeezing agents, funnel cones, and the marks: open cavity cells, hole rims, a particle's local view, circuit bonds).
  - Pure-Rust `OrbitControls` (orbit, pan, wheel zoom) and AABB-accelerated analytic ray-sphere picking on the purple top nodes.
  - Every scene colour is a palette slot filled from the page's design tokens, so the 3D scene follows the light and dark themes.
- **The page (`index.html`, `web/`)**: built on the shared Mobility Matters visual kit (`web/kit/`, vendored from LCMmodel and checked by `scripts/kit-check.mjs`):
  - One toolbar (scenario, play, step, reset, speed), settings grouped by the survey's assumption axes (`web/settings.js`), a separate view panel, HUD, legend, view tools and a view cube.
  - A 2D overlay projected from the scene (rings, arrows, labels), an inspector with a particle's 12-neighbour local view in its own frame and the reason for its next move, and for the discrete schedulers a turn played as four beats: who, look, decide, move.
  - Marks for the programmable-matter axes: orientation gizmos, circuit tubes, hole rims, trapped rings, component colours.
  - Links that restore a case (settings, funnels, camera, speed), `?embed` for articles with `mm:*` `postMessage` control, and an interactive flowchart page (`web/docs.html`) generated from the source.
- **Push order and rounds (3D)**: the setting `push_order` keeps the recorded behaviour (`simultaneous`, the default: a push chain starts at once) or makes the chain an outward wave (`outward`: only the pushed particle expands, each next one once the particle behind it is fully expanded toward it). The HUD reports rounds, with how many particles expanded and contracted in each.
- **The planar paper model (`silbot_core::planar`, `web/planar.html`)**: particles on the triangular lattice with 2-hop vision, exterior awareness, no common orientation and an asynchronous Look / Act scheduler, running LESC or CHLE; every run is reproducible from its seed and checked against Theorem 5.1. The page shows the lattice, a particle's 19-node view in its own frame with the rule that fires, a replay slider, the last event and the last round in words, and the paper's assumptions apart from the 3D demo's.
- **Native CLI & Benchmarks (`silbot-cli`)**: Drop-in JSON headless runner (`silbot run`), throughput benchmark (`silbot bench`), and the planar model's `silbot presets | show | run SPEC | sweep`.

| Light | Dark |
| --- | --- |
| ![The simulator in the light theme](docs/screenshots/light-1440x900.png) | ![The simulator in the dark theme](docs/screenshots/dark-1440x900.png) |

(`docs/screenshots/` also has both themes at 375×812; `node scripts/ui-check.mjs <dir>` takes them again.)

## Performance

Measured on Apple Silicon (50,000 steps, `dt = 0.1`, 3 funnels, bit-identical results):

| Target | Wall Time | Speedup vs Original JS |
| --- | --- | --- |
| Original JS (Node.js) | 1274.7 ms | 1.0x |
| Rust WASM (`web/pkg` in Node.js) | 21.6 ms | **59.1x** |
| Rust Native (`silbot bench`) | ~15.8 ms (3.17M steps/s, 142.6M agent-steps/s) | **~80x** |

Rendering dropped from O(N) Three.js draw calls & per-agent material objects to a dozen GPU-instanced WebGL2 draw calls with sub-millisecond (`< 0.1 ms`) frame time.

## Workspace Layout

```
crates/
  silbot-core/    # Deterministic HCP lattice & chain-push simulator core; src/planar/: the planar paper model
  silbot-cli/     # Native CLI runner (`silbot run`), benchmark (`silbot bench`), planar commands
  silbot-wasm/    # WASM bindings + pure-Rust WebGL2 3D renderer, camera, raycaster, UI
fixtures/         # Recorded golden runs from the original JS simulator for parity tests
scripts/
  build-wasm.sh         # Builds crates/silbot-wasm -> web/pkg/ + build.json
  serve.mjs             # Zero-cache local HTTP server
  check-wasm-parity.mjs # Verifies wasm == native == recorded JS baseline bit-for-bit, and native == wasm planar runs
  kit-check.mjs         # web/kit/ is the kit, byte for byte (kit.json)
  tokens-check.mjs      # No colour outside the tokens; the 3D palette holds the tokens
  gen-flowcharts.mjs    # Writes web/docs.html and docs/flowcharts.md from the source
  ui-check.mjs, responsive-check.mjs, embed-check.mjs, docs-check.mjs
                        # Page checks in headless Chrome (scripts/lib/browser.mjs)
web/
  kit/            # The shared visual kit, vendored: tokens, chrome, icons, settings, links, shell
  app.js          # The page: chrome, settings, HUD, inspector, links; drives the engine's frame loop
  settings.js     # The settings and view options as one schema
  theme.js        # Fills the 3D scene's palette from the design tokens
  overlay.js      # 2D drawings: projected marks, view cube, the inspector's local view
  icons.js        # SILBOT's own icons, registered with the kit's
  styles.css      # Only what SILBOT adds to the kit (no colour literal)
  docs.html, docs.css, docs.js   # The flowchart page (docs.html is generated)
  planar.html, planar.js, planar.css   # The planar paper-model page (LESC / CHLE)
  pkg/            # Committed wasm-bindgen output
index.html        # Root entry point
```

## Quick Start

### Run the interactive 3D simulator

```sh
node scripts/serve.mjs 8000
# Open http://127.0.0.1:8000/
```

Press **Play** (Space): the default funnel is placed and the fill starts. Or pick a scenario, or click a node on the top rim of the block to place a funnel (a click on a funnel's node removes it). Drag to orbit, right-drag or Shift-drag to pan, scroll to zoom, click a particle to inspect it, and press `?` for every shortcut. The address bar is always the link to the case on screen; **Export** gives a picture, the run's configuration, and the code to embed it.

### The planar paper model (LESC / CHLE)

```sh
node scripts/serve.mjs 8000
# Open http://127.0.0.1:8000/web/planar.html (or the "Planar CHLE" button on the 3D page)

cargo build --release -p silbot-cli
./target/release/silbot presets
./target/release/silbot show ring6                               # every particle's view and eligible move
./target/release/silbot run hex3-hole7 --sched seq --seed 42 --final
./target/release/silbot sweep annulus --seeds 1..100
echo '{"planar": {"spec": "ring6", "sched": "seq", "seed": 1}}' | ./target/release/silbot run
```

[docs/chle.md](docs/chle.md) has the model, the rule-to-code map, the results and the runs that end outside Theorem 5.1's conclusion (each through the line-9 fallback, which the paper excludes), with the commands that reproduce them.

### Build & verify from source

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release -p silbot-cli
./scripts/build-wasm.sh
node scripts/check-wasm-parity.mjs
```

### Check the page

The page checks drive headless Chrome over the DevTools protocol (Node >= 22; `CHROME=/path/to/chrome` if it is not on `PATH`). The 3D scene needs a WebGL2 context: Chrome's software GL is enough, and a check says so plainly when there is none.

```sh
node scripts/kit-check.mjs          # the vendored kit is unchanged
node scripts/tokens-check.mjs       # colours come from the tokens (add --static to skip Chrome)
node scripts/gen-flowcharts.mjs --check   # web/docs.html is up to date with the source
node scripts/ui-check.mjs           # shell, settings, theme, shortcuts, inspector, beats, marks, exports; the planar page
node scripts/responsive-check.mjs   # seven screen sizes, both pages: nothing overlaps or scrolls sideways
node scripts/embed-check.mjs        # links, ?embed in an article, mm:* host messages
node scripts/docs-check.mjs         # the flowchart page
```

### Headless simulation & benchmark

```sh
# Native CLI (reads JSON config from stdin or file)
echo '{"seed":42,"steps":5000,"dt":0.1}' | cargo run --release -p silbot-cli -- run

# Throughput benchmark
cargo run --release -p silbot-cli -- bench --steps 500000

# Node WASM headless shim
echo '{"seed":42,"steps":500,"dt":0.1}' | node headless.mjs
```

## Credits

The planar paper model (`crates/silbot-core/src/planar/`, its 31 tests, the planar CLI commands, the planar page and [docs/chle.md](docs/chle.md)) and the outward push order with round reporting were written by [sohilthakur11](https://github.com/sohilthakur11) in the fork [sohilthakur11/SILBOT-xx](https://github.com/sohilthakur11/SILBOT-xx) (commits `dcc1d13`, `113bd3a`) and adapted into this repository's layout, CLI and visual kit.
