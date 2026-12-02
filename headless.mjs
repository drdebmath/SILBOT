#!/usr/bin/env node
// Headless deterministic runner for SILBOT, backed by the Rust/WASM core (web/pkg).
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { initSync, run_headless_json } from "./web/pkg/silbot_wasm.js";

const ROOT = path.dirname(fileURLToPath(import.meta.url));
initSync({ module: fs.readFileSync(path.join(ROOT, "web/pkg/silbot_wasm_bg.wasm")) });

const raw = fs.readFileSync(0, "utf8").trim();
process.stdout.write(run_headless_json(raw || "{}") + "\n");
