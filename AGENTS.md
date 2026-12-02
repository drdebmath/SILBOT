# AGENTS.md: contributing to the SILBOT simulator

For people and coding agents. [`README.md`](README.md) explains what the project is and how the Rust workspace is laid out; [`docs/core-schema.md`](docs/core-schema.md) is the contract of the simulation core.

## Ground rules

- **The core is deterministic.** The same `SimConfig` and seed must give the same run on every machine, native and WebAssembly. Randomness comes only from `silbot_core::rng::Rng` (Mulberry32). Never use the system clock, `HashMap` iteration order, threads, or any other source of nondeterminism in `silbot-core`.
- **Order of operations is part of the behaviour.** Floating-point math uses `libm` and exact JS draw order is checked against recorded runs in `fixtures/`. Don't reorder random draws or alter tie-breaking rules in code covered by parity tests.
- **The core has no I/O.** No DOM, files, threads, or GPU in `silbot-core`. `silbot-cli` is a thin native CLI adapter; `silbot-wasm` hosts the WebAssembly bindings and pure-Rust WebGL2 3D renderer.
- **`unsafe` is forbidden** (workspace lint). Keep dependencies minimal; the WebAssembly bundle ships the entire simulation core and WebGL2 3D renderer in ~315 KB with zero external CDN dependencies.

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
| Browser visuals / `web/` / `index.html` | `node scripts/serve.mjs 8000` and inspect in browser |

`web/pkg/` is **committed** so static hosting (e.g., GitHub Pages) works without a build step. Rebuild `web/pkg/` with `./scripts/build-wasm.sh` whenever Rust code reaching the browser changes. Never edit `web/pkg/` by hand.

## Where things go

- **Simulation core & physics:** `crates/silbot-core/src/` (`config.rs`, `lattice.rs`, `grid.rs`, `structure.rs`, `agent.rs`, `sim.rs`, `frame.rs`).
- **Native CLI & benchmarks:** `crates/silbot-cli/src/main.rs`.
- **Browser 3D visuals (WebGL2, OrbitControls, ray-sphere picking, UI wiring):** `crates/silbot-wasm/src/` (`math.rs`, `mesh.rs`, `shaders.rs`, `camera.rs`, `renderer.rs`, `app.rs`, `lib.rs`).
- **Static page shell:** `index.html`, `web/styles.css`, `web/app.js` (tiny cache-busting bootstrap).

## Useful commands

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release -p silbot-cli
./scripts/build-wasm.sh
node scripts/check-wasm-parity.mjs
cargo run --release -p silbot-cli -- bench --steps 500000
node scripts/serve.mjs 8000
```
