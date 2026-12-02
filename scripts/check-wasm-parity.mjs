// Runs every simulation fixture through the WebAssembly build (web/pkg, in Node)
// and the native binary (target/release/silbot) and requires bit-for-bit identical
// JSON output, plus exact agreement with the recorded JS golden fixtures. Then the planar paper
// model: the same configuration, options and seed through `silbot run SPEC --json` and through
// PlanarEngine in wasm must give the identical final status (matrix adapted from
// sohilthakur11/SILBOT-xx tests/wasm-parity.mjs).
//
//   cargo build --release -p silbot-cli && ./scripts/build-wasm.sh
//   node scripts/check-wasm-parity.mjs
import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { PlanarEngine, initSync, run_headless_json } from "../web/pkg/silbot_wasm.js";

const root = fileURLToPath(new URL("..", import.meta.url));
initSync({ module: readFileSync(join(root, "web/pkg/silbot_wasm_bg.wasm")) });
const native = join(
  process.env.CARGO_TARGET_DIR ?? join(root, "target"),
  "release",
  process.platform === "win32" ? "silbot.exe" : "silbot",
);

let failures = 0;
const files = readdirSync(join(root, "fixtures"))
  .filter((f) => f.endsWith(".json") && f !== "structure_snapshot.json")
  .sort();

for (const file of files) {
  const fx = JSON.parse(readFileSync(join(root, "fixtures", file), "utf8"));
  const input = JSON.stringify(fx.config);

  const wasmText = run_headless_json(input);
  const nativeText = execFileSync(native, ["run"], { input, encoding: "utf8" }).trim();

  const wasmOut = JSON.parse(wasmText);
  const nativeOut = JSON.parse(nativeText);
  const sameWasmNative = wasmText === nativeText;
  const sameExpected = JSON.stringify(wasmOut) === JSON.stringify(fx.expected);

  if (!sameWasmNative || !sameExpected) {
    failures++;
    console.log(`FAIL ${file.padEnd(26)} wasm==native:${sameWasmNative} wasm==js:${sameExpected}`);
  } else {
    console.log(
      `ok   ${file.padEnd(26)} solidified=${wasmOut.solidified_count} active=${wasmOut.active_agents} remaining=${wasmOut.remaining_cavity_cells}`,
    );
  }
}

console.log(
  failures
    ? `\n${failures} fixture(s) differed`
    : `\nwasm == native == recorded JS baseline (bit for bit across ${files.length} fixtures)`,
);

/* ------------------------------------------------------------ planar model */
const specs = ["ring6", "hex2-hole1", "hex3-hole7", "annulus", "two-holes", "hex2", "random:60,6,1"];
const variants = [
  { algo: "chle", sched: "async", contract: "any-empty", delay: 0 },
  { algo: "chle", sched: "seq", contract: "in-only", delay: 0 },
  { algo: "chle", sched: "async", contract: "any-empty", delay: 3 },
];
let planarSame = 0;
let planarFailures = 0;
for (const spec of specs) {
  for (const v of variants) {
    for (const seed of [1, 7]) {
      const args = ["run", spec, "--json", "--algo", v.algo, "--sched", v.sched, "--contract", v.contract, "--delay", String(v.delay), "--seed", String(seed)];
      let nativeText;
      try {
        nativeText = execFileSync(native, args, { encoding: "utf8" }).trim();
      } catch (e) {
        nativeText = String(e.stdout ?? "").trim(); // exit code 1: the run did not succeed; the status is still printed
      }
      const eng = new PlanarEngine(spec, v.algo, v.sched, seed, "occupied", v.contract, v.delay);
      while (eng.step_many(100000) > 0) { /* run to the end */ }
      const wasmText = eng.status_json();
      eng.free();
      if (wasmText === nativeText && nativeText.startsWith("{")) planarSame++;
      else {
        planarFailures++;
        console.log(`FAIL planar ${spec} ${JSON.stringify(v)} seed ${seed}\n  native ${nativeText}\n  wasm   ${wasmText}`);
      }
    }
  }
}
console.log(`planar model: native == wasm final status in ${planarSame}/${planarSame + planarFailures} runs`);
process.exit(failures || planarFailures ? 1 : 0);
