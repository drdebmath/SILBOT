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

/* ---------------------------------------- planar entry points (review of adapt-fork-chle) */
let guardFailures = 0;
const guard = (ok, what) => {
  if (!ok) {
    guardFailures++;
    console.log(`FAIL ${what}`);
  }
};
// Finding 6: an out-of-range delay is an error, never a trap (k + 1 wrapped on wasm32).
for (const delay of [4294967295, 1001, -1, 1.5, NaN]) {
  let e = null;
  try {
    new PlanarEngine("ring6", "chle", "async", 1, "occupied", "any-empty", delay).free();
  } catch (err) {
    e = err;
  }
  guard(e && !(e instanceof WebAssembly.RuntimeError) && String(e).includes("delay"), `wasm delay ${delay}: ${e}`);
}
// Finding 5: far-apart coordinates are refused, not wrapped into neighbours.
for (const spec of ["2147483647,0 -2147483648,0", "1073741824,0"]) {
  let e = null;
  try {
    new PlanarEngine(spec, "chle", "async", 1, "occupied", "any-empty", 0).free();
  } catch (err) {
    e = err;
  }
  guard(e && String(e).includes("coordinate"), `wasm coordinates ${spec}: ${e}`);
}
// Finding 4: seek(k) lands on event k and --max-steps N stops after N events, in both schedulers.
for (const sched of ["seq", "async"]) {
  const eng = new PlanarEngine("hex3-hole7", "chle", sched, 42, "occupied", "any-empty", 0);
  for (const k of [0, 1, 2, 3, 7, 40, 41, 3, 0, 120]) {
    eng.seek(k);
    guard(eng.events() === k, `wasm ${sched} seek(${k}) landed at ${eng.events()}`);
  }
  eng.free();
  for (const n of [1, 2, 5]) {
    let out;
    try {
      out = execFileSync(native, ["run", "ring6", "--json", "--sched", sched, "--max-steps", String(n)], { encoding: "utf8" });
    } catch (e) {
      out = String(e.stdout ?? ""); // exit code 1: a stopped run did not succeed
    }
    const st = JSON.parse(out.trim());
    guard(st.events === n, `native ${sched} --max-steps ${n} gave ${st.events} events`);
  }
}
// Second review, finding 2: a deferred Act (async with a delay) is not an event, so
// every step_many(1) that returns 1 advances events() by exactly 1, the stepped run
// ends where the full run ends, and --max-steps N with --delay stops after N events.
for (const [spec, seed, delay] of [["ring6", 1, 20], ["hex3-hole7", 42, 5], ["annulus", 7, 1000]]) {
  const full = new PlanarEngine(spec, "chle", "async", seed, "occupied", "any-empty", delay);
  while (full.step_many(100000) > 0) { /* run to the end */ }
  const fullText = full.status_json();
  full.free();
  const eng = new PlanarEngine(spec, "chle", "async", seed, "occupied", "any-empty", delay);
  let calls = 0;
  for (;;) {
    const before = eng.events();
    const got = eng.step_many(1);
    if (got === 0) break;
    calls++;
    if (eng.events() !== before + 1) {
      guard(false, `wasm ${spec} delay ${delay}: step_many(1) call ${calls} returned ${got}, events ${before} -> ${eng.events()}`);
      break;
    }
  }
  guard(eng.events() === calls, `wasm ${spec} delay ${delay}: ${calls} counted steps, ${eng.events()} events`);
  guard(eng.status_json() === fullText, `wasm ${spec} delay ${delay}: stepped run differs from the full run`);
  eng.free();
  for (const n of [1, 7, 33]) {
    let out;
    try {
      out = execFileSync(native, ["run", spec, "--json", "--sched", "async", "--seed", String(seed), "--delay", String(delay), "--max-steps", String(n)], { encoding: "utf8" });
    } catch (e) {
      out = String(e.stdout ?? "");
    }
    const st = JSON.parse(out.trim());
    guard(st.events === n, `native ${spec} --delay ${delay} --max-steps ${n} gave ${st.events} events`);
  }
}
console.log(`planar entry points: ${guardFailures ? `${guardFailures} failure(s)` : "delay, coordinates, seek, --max-steps and delayed-step checks pass"}`);
process.exit(failures || planarFailures || guardFailures ? 1 : 0);
