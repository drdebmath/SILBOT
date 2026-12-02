# AGENTS.md: contributing to the SILBOT simulator

For people and coding agents. [`README.md`](README.md) explains what the project is and how the Rust workspace is laid out; [`docs/core-schema.md`](docs/core-schema.md) is the contract of the simulation core.

## Ground rules

- **The core is deterministic.** The same `SimConfig` and seed must give the same run on every machine, native and WebAssembly. Randomness comes only from `silbot_core::rng::Rng` (Mulberry32). Never use the system clock, `HashMap` iteration order, threads, or any other source of nondeterminism in `silbot-core`.
- **Order of operations is part of the behaviour.** Floating-point math uses `libm` and exact JS draw order is checked against recorded runs in `fixtures/`. Don't reorder random draws or alter tie-breaking rules in code covered by parity tests.
- **The core has no I/O.** No DOM, files, threads, or GPU in `silbot-core`. `silbot-cli` is a thin native CLI adapter; `silbot-wasm` hosts the WebAssembly bindings and pure-Rust WebGL2 3D renderer.
- **`unsafe` is forbidden** (workspace lint). Keep dependencies minimal; the WebAssembly bundle ships the entire simulation core and WebGL2 3D renderer in ~660 KB with zero external CDN dependencies.
- **`web/kit/` is vendored, not edited.** It is the Mobility Matters visual kit, copied from LCMmodel; `scripts/kit-check.mjs` compares it with `web/kit/kit.json`. A change to the kit is made in LCMmodel and copied here whole.
- **No colour outside the tokens.** `index.html`, `web/` and the renderer name design tokens (`web/kit/tokens.css`); the 3D scene draws from a palette that `web/theme.js` fills from them. `scripts/tokens-check.mjs` enforces it. No emoji or Unicode glyph as an icon: use `data-icon`.

## Setup

Rust (stable), Node >= 22, and for the WebAssembly build:

```sh
rustup target add wasm32-unknown-unknown
cargo install wasm-bindgen-cli --version 0.2.100 --locked   # must match the wasm-bindgen pin in Cargo.toml
```

## The loop

| You changed | Run |
| --- | --- |
| Rust code | `cargo test --workspace` and `cargo clippy --workspace --all-targets -- -D warnings` |
| Anything that affects the browser build (`silbot-core`, `silbot-wasm`) | `cargo build --release -p silbot-cli && ./scripts/build-wasm.sh`, then `node scripts/check-wasm-parity.mjs` |
| Browser visuals / `web/` / `index.html` / `crates/silbot-wasm` | `node scripts/kit-check.mjs`, `node scripts/tokens-check.mjs`, then the page checks: `node scripts/ui-check.mjs`, `node scripts/responsive-check.mjs`, `node scripts/embed-check.mjs`, `node scripts/docs-check.mjs` (headless Chrome; `CHROME=/path/to/chrome` if it is not on `PATH`) |
| A function a flowchart shows (`web/app.js`, `web/overlay.js`, `crates/silbot-wasm/src/app.rs`, `crates/silbot-core/src/{sim,agent}.rs`) | `node scripts/gen-flowcharts.mjs` (rewrites `web/docs.html` and `docs/flowcharts.md`; `--check` only compares) |

`web/pkg/` is **committed** so static hosting (e.g., GitHub Pages) works without a build step. Rebuild `web/pkg/` with `./scripts/build-wasm.sh` whenever Rust code reaching the browser changes. Never edit `web/pkg/` by hand.

## Where things go

- **Simulation core & physics:** `crates/silbot-core/src/` (`config.rs`, `lattice.rs`, `grid.rs`, `structure.rs`, `agent.rs`, `sim.rs`, `frame.rs`).
- **Native CLI & benchmarks:** `crates/silbot-cli/src/main.rs`.
- **Browser engine (simulation, WebGL2 scene, camera, canvas input, picking, turn beats, explanations):** `crates/silbot-wasm/src/` (`math.rs`, `mesh.rs`, `shaders.rs`, `camera.rs`, `renderer.rs`, `scene.rs`, `explain.rs`, `app.rs`, `lib.rs`). It has no DOM chrome: the page calls `SilbotApp` (`frame`, `on_setting`, `inspect_json`, `overlay`, …).
- **The page (chrome and the frame loop):** `index.html`, `web/app.js`, `web/settings.js` (the settings schema: keys are `SimConfig` fields), `web/theme.js` (palette slots, in the order of `scene.rs` `Slot`), `web/overlay.js`, `web/icons.js`, `web/styles.css`. Shared pieces come from `web/kit/`.
- **Flowchart page:** `scripts/gen-flowcharts.mjs` (the charts) writes `web/docs.html` and `docs/flowcharts.md`; `web/docs.js` and `web/docs.css` are its viewer.
- **Page checks:** `scripts/*-check.mjs` on `scripts/lib/browser.mjs`. They read the page only through its test handle, `window.silbot`.

## Useful commands

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release -p silbot-cli
./scripts/build-wasm.sh
node scripts/check-wasm-parity.mjs
node scripts/kit-check.mjs && node scripts/tokens-check.mjs && node scripts/gen-flowcharts.mjs --check
node scripts/ui-check.mjs && node scripts/responsive-check.mjs && node scripts/embed-check.mjs && node scripts/docs-check.mjs
cargo run --release -p silbot-cli -- bench --steps 500000
node scripts/serve.mjs 8000
```
