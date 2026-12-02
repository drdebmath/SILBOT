# SILBOT — Programmable Matter Simulator (Rust + WebAssembly)

A high-performance 3D Hexagonal Close-Packed (HCP) lattice programmable-matter simulator rewritten completely in Rust, with both a native CLI and a pure-Rust WebAssembly + WebGL2 interactive 3D visualizer.

## Features

- **Pure-Rust Simulation Core (`silbot-core`)**: Deterministic, `#![forbid(unsafe_code)]`, zero-I/O engine using dense flat 3D lattice arrays (`CellGrid`), generation-stamped cycle detection (zero heap allocations in `trigger_push`), single-pass in-place active agent compaction, and `libm` transcendental math for bit-for-bit native == WebAssembly parity.
- **Pure-Rust WebGL2 3D Visuals (`silbot-wasm`)**: Complete offline 3D visualization in ~315 KB of WASM with zero Three.js/CDN dependencies:
  - GPU-instanced PBR (`MeshStandardMaterial`-equivalent GGX + ambient/directional lighting) and `FogExp2` depth fog in GLSL ES 3.00.
  - Only 4 instanced WebGL2 draw calls for the entire scene (static block, incrementally uploaded solidified walls, animated stretching/squeezing agents, and dark metallic inverted funnel cones).
  - Pure-Rust `OrbitControls` (orbit, pan, wheel zoom) and AABB-accelerated analytic ray-sphere picking on the purple top nodes.
  - Full interactive side panel with live stats, Start/Stop Auto-Fill toggle, and timestamped Event Log.
- **Native CLI & Benchmarks (`silbot-cli`)**: Drop-in JSON headless runner (`silbot run`) and throughput benchmark (`silbot bench`).

## Performance

Measured on Apple Silicon (50,000 steps, `dt = 0.1`, 3 funnels, bit-identical results):

| Target | Wall Time | Speedup vs Original JS |
| --- | --- | --- |
| Original JS (Node.js) | 1274.7 ms | 1.0x |
| Rust WASM (`web/pkg` in Node.js) | 21.6 ms | **59.1x** |
| Rust Native (`silbot bench`) | ~15.8 ms (3.17M steps/s, 142.6M agent-steps/s) | **~80x** |

Rendering dropped from O(N) Three.js draw calls & per-agent material objects to 4 GPU-instanced WebGL2 draw calls with sub-millisecond (`< 0.1 ms`) frame time.

## Workspace Layout

```
crates/
  silbot-core/    # Deterministic HCP lattice & chain-push simulator core
  silbot-cli/     # Native CLI runner (`silbot run`) and benchmark (`silbot bench`)
  silbot-wasm/    # WASM bindings + pure-Rust WebGL2 3D renderer, camera, raycaster, UI
fixtures/         # Recorded golden runs from the original JS simulator for parity tests
scripts/
  build-wasm.sh         # Builds crates/silbot-wasm -> web/pkg/ + build.json
  serve.mjs             # Zero-cache local HTTP server
  check-wasm-parity.mjs # Verifies wasm == native == recorded JS baseline bit-for-bit
web/
  app.js          # Minimal cache-busting WASM loader
  styles.css      # Side panel & layout styles
  pkg/            # Committed wasm-bindgen output
index.html        # Root entry point
```

## Quick Start

### Run the interactive 3D simulator

```sh
node scripts/serve.mjs 8000
# Open http://127.0.0.1:8000/
```

Click any purple node on the top rim of the structure to place one or more funnels, then click **Start Auto-Fill**. Drag to orbit, right-drag or Shift-drag to pan, and scroll to zoom.

### Build & verify from source

```sh
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release -p silbot-cli
./scripts/build-wasm.sh
node scripts/check-wasm-parity.mjs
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
