// Runs every simulation fixture through the WebAssembly build (web/pkg, in Node)
// and the native binary (target/release/silbot) and requires bit-for-bit identical
// JSON output, plus exact agreement with the recorded JS golden fixtures.
//
//   cargo build --release -p silbot-cli && ./scripts/build-wasm.sh
//   node scripts/check-wasm-parity.mjs
import { execFileSync } from "node:child_process";
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { initSync, run_headless_json } from "../web/pkg/silbot_wasm.js";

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
process.exit(failures ? 1 : 0);
