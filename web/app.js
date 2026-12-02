// Thin bootstrap: loads the cache-busted Rust/WASM bundle (web/pkg) and starts
// the pure-Rust WebGL2 3D SILBOT simulator.
const pkgBase = new URL("./pkg/", import.meta.url);
const { id } = await fetch(new URL("build.json", pkgBase), { cache: "no-store" })
  .then((r) => (r.ok ? r.json() : {}))
  .catch(() => ({}));
const suffix = id ? `?v=${encodeURIComponent(id)}` : "";

const wasm = await import(new URL(`silbot_wasm.js${suffix}`, pkgBase));
await wasm.default({ module_or_path: new URL(`silbot_wasm_bg.wasm${suffix}`, pkgBase) });

const seedParam = new URLSearchParams(location.search).get("seed");
const seed = seedParam !== null && /^\d+$/.test(seedParam) ? Number(seedParam) : undefined;
const app = wasm.start_app(seed);
window.silbot = { app, buildId: id ?? null };
