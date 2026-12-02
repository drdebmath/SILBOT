/* SILBOT: the planar paper-model page (web/planar.html).
 *
 * D'Angelo, D'Emidio, Das, Navarra, Prencipe (AAMAS 2020): LESC and CHLE on the triangular lattice. All
 * model logic (the rules, the scheduler, hole sensing, the checks) runs in the Rust core
 * (silbot_core::planar, through PlanarEngine in crates/silbot-wasm); this file draws the lattice and the
 * chrome, on the shared visual kit (web/kit/). Adapted from sohilthakur11/SILBOT-xx (web/js/planar.js,
 * commits dcc1d13 and 113bd3a). Colours come from the tokens only. */
import { renderIcons } from "./icons.js";
import { buildSettings } from "./kit/settings-kit.js";
import { copyText, linkQuery, pageAddress, readLink } from "./kit/link-kit.js";
import { createInspector, createShortcuts, createTheme, createToast, measurePanels, readTokens, toggleClean } from "./kit/shell.js";

const $ = (id) => document.getElementById(id);
const escapeHtml = (t) => String(t).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;
const SQ3_2 = Math.sqrt(3) / 2;
const DIRS = [[1, 0], [1, -1], [0, -1], [-1, 0], [-1, 1], [0, 1]];

renderIcons();

/* ----------------------------------------------------------------- schema */
// The presets are the core's (planar_presets()); listed here too so the panel can be drawn before the
// WebAssembly has loaded. ui-check compares the two lists.
const PRESETS = [
  ["ring6", "ring6: 6 around one hole node"],
  ["hex2-hole1", "hex2-hole1: 18, 1 hole node"],
  ["hex3-hole7", "hex3-hole7: 30, 7 hole nodes"],
  ["annulus", "annulus: 42, 19 hole nodes"],
  ["two-holes", "two-holes: 33, 2 holes"],
  ["line5", "line5: a line of 5"],
  ["hex2", "hex2: solid hexagon of 19"],
  ["triangle4", "triangle4: triangle of 10"],
  ["random", "Random shape"],
  ["custom", "Custom (text)"],
];
const countArt = (text) => (text.match(/[oO#]/g) ?? []).length;

const TABS = [["setup", "Setup"], ["model", "Model"]];
const GROUPS = [
  { id: "start", label: "Start & seed", tab: "setup",
    describe: (v) => (engine ? `${plural(engine.particle_count(), "particle")}, ${plural(initialHoles, "hole node")} at the start.` : "") },
  { id: "topology", label: "Space & topology", tab: "setup" },
  { id: "movement", label: "Movement", tab: "model" },
  { id: "frames", label: "Frames & orientation", tab: "model" },
  { id: "visibility", label: "Visibility & communication", tab: "model" },
  { id: "memory", label: "Memory & lights", tab: "model" },
  { id: "faults", label: "Faults", tab: "model", open: false },
  { id: "scheduler", label: "Scheduler", tab: "setup" },
];
const SETTINGS = [
  /* ---- start ---- */
  { key: "shape", group: "start", label: "Start shape", kind: "select", value: "hex3-hole7", options: PRESETS,
    hint: "The connected configuration the particles start in. A hole is an empty node they enclose.",
    note: (v) => presetNotes[v.shape] ?? "" },
  { key: "random_n", group: "start", parent: "shape", label: "Particles", kind: "range", min: 3, max: 300, step: 1, value: 80,
    showIf: (v) => v.shape === "random", hint: "A blob grown at random from one node." },
  { key: "random_holes", group: "start", parent: "shape", label: "Holes", kind: "range", min: 0, max: 40, step: 1, value: 8,
    showIf: (v) => v.shape === "random", hint: "Up to this many interior nodes are removed." },
  { key: "random_seed", group: "start", parent: "shape", label: "Shape seed", kind: "number", min: 0, max: 999999, step: 1, value: 2,
    dice: "Shape seed", showIf: (v) => v.shape === "random" },
  { key: "custom", group: "start", parent: "shape", label: "Shape", kind: "text", value: " o o\no . o\n o o",
    showIf: (v) => v.shape === "custom",
    dialog: { id: "custom_editor", title: "Start shape", label: "Particles",
      help: "ASCII art: o is a particle, . or a space is empty; cells sit two characters apart and each row is shifted by one. Or a list of q,r pairs." },
    status: (v) => ({ text: plural(countArt(v.custom), "particle") }) },
  { key: "seed", group: "start", label: "Schedule seed", kind: "number", min: 0, max: 999999, step: 1, value: 1, dice: "Schedule seed",
    hint: "Seeds each particle's private frame and the scheduler's order. The same seed gives the same run here and in the command-line tool." },

  /* ---- topology ---- */
  { key: "lattice", group: "topology", label: "Space", kind: "fixed", value: "triangular", local: true, text: "Triangular lattice",
    hint: "Fixed: the infinite triangular lattice; every node has six neighbours." },
  { key: "walls", group: "topology", label: "What bounds a hole", kind: "select", value: "occupied",
    options: [["occupied", "Every particle"], ["contracted", "Contracted particles only"]],
    hint: "An open point of the model: does an expanded particle's node close a hole?",
    note: (v) => (v.walls === "occupied" ? "Any particle's node bounds a hole." : "A hole leaks through an expanded particle's node and turns exterior.") },

  /* ---- movement ---- */
  { key: "moves", group: "movement", label: "Moves", kind: "fixed", value: "expand-contract", local: true, text: "Expand, then contract",
    hint: "Fixed: a contracted particle expands along one edge; an expanded one contracts into the node it points at." },
  { key: "contract", group: "movement", label: "Contract into", kind: "select", value: "any-empty",
    options: [["any-empty", "Any empty node"], ["in-only", "Hole nodes only"]],
    hint: "When may an expanded particle contract? The paper's Section 2: into its target when that node is empty.",
    note: (v) => (v.contract === "any-empty" ? "As the paper says: whenever the target is empty." : "Only into a hole node; not what the paper says.") },

  /* ---- frames, visibility, memory, faults: what the paper fixes ---- */
  { key: "orientation", group: "frames", label: "Orientation", kind: "fixed", value: "none", local: true, text: "Nothing in common",
    hint: "Fixed: no common orientation and no chirality. Each particle has its own seeded rotation and reflection." },
  { key: "vision", group: "visibility", label: "Vision", kind: "fixed", value: "2", local: true, text: "2 hops, 19 nodes",
    hint: "Fixed: a particle sees every node within two hops, as contracted, expanded or empty." },
  { key: "exterior", group: "visibility", label: "Exterior awareness", kind: "fixed", value: "oracle", local: true, text: "Given by the simulator",
    hint: "An empty node in view is known to be a hole node (in) or exterior (out). A global flood fill stands in for the paper's local sensing." },
  { key: "communication", group: "visibility", label: "Communication", kind: "fixed", value: "silent", local: true, text: "None (silent)",
    hint: "Fixed: particles do not communicate." },
  { key: "memory", group: "memory", label: "Memory", kind: "fixed", value: "shape", local: true, text: "Contracted or expanded only",
    hint: "Fixed: nothing is remembered beyond the particle's own shape." },
  { key: "faults", group: "faults", label: "Faults", kind: "fixed", value: "none", local: true, text: "Not modelled here",
    hint: "Fixed: every particle is correct." },

  /* ---- scheduler ---- */
  { key: "sched", group: "scheduler", label: "Scheduler", kind: "select", value: "async",
    options: [["async", "Asynchronous: Look and Act apart"], ["seq", "Sequential: Look + Act atomic"]],
    hint: "Both are fair: every pass activates every particle once, in a seeded random order.",
    note: (v) => (v.sched === "async" ? "Other particles may move between a Look and its Act." : "One particle at a time, on a fresh view.") },
  { key: "delay", group: "scheduler", parent: "sched", label: "Act delay", kind: "range", min: 0, max: 20, step: 1, value: 0,
    showIf: (v) => v.sched === "async", hint: "Each committed Act is deferred with probability k/(k+1): staler views." },
  { key: "max_rounds", group: "scheduler", label: "Round limit", kind: "number", min: 0, max: 10000000, step: 1, value: 0, more: true,
    hint: "Stop after this many rounds. 0: automatic, 4n² + 100." },
  { key: "max_steps", group: "scheduler", label: "Step limit", kind: "number", min: 0, max: 100000000, step: 1, value: 0, more: true,
    hint: "Stop after exactly this many scheduler events. 0: none." },
];
const schema = { TABS, GROUPS, SETTINGS };
const SPEEDS = [["1", "1 event / frame"], ["4", "4 / frame"], ["16", "16 / frame"], ["64", "64 / frame"], ["256", "256 / frame"], ["Infinity", "Max"]];
const DEFAULT_SPEED = "4";

/* ------------------------------------------------------------------ state */
let wasm = null;
let engine = null;
let presetNotes = {};
let initialHoles = 0;
let mode = "idle";            // idle | play | fast
let selected = -1;
let furthest = 0;             // furthest event reached, for the replay bar
let editing = false;
let state = "loading";
let failure = null;
let colors = {};
const view = { scale: 30, ox: 0, oy: 0 };
let resolveReady, rejectReady;
const ready = new Promise((resolve, reject) => { resolveReady = resolve; rejectReady = reject; });
ready.catch(() => {});

const toast = createToast($("toast"));
const canvas = $("canvas");
const link = readLink(location.search, schema, {});
const settings = buildSettings($("settings_body"), schema, onSetting, { storage: "silbot-planar" });
settings.apply(link.settings);
const algorithm = $("algorithm");
if (["chle", "lesc"].includes(link.algorithm)) algorithm.value = link.algorithm;
const playback = $("playback");
playback.innerHTML = SPEEDS.map(([v, l]) => `<option value="${v}">${l}</option>`).join("");
playback.value = SPEEDS.some(([v]) => v === link.speed) ? link.speed : link.speed === "max" ? "Infinity" : DEFAULT_SPEED;

/* --------------------------------------------------------------- geometry */
const toWorld = (q, r) => [q + r / 2, r * SQ3_2];
const toScreen = (q, r) => { const [x, y] = toWorld(q, r); return [x * view.scale + view.ox, y * view.scale + view.oy]; };
function fromScreen(px, py) {
  const x = (px - view.ox) / view.scale, y = (py - view.oy) / view.scale;
  const r = y / SQ3_2, q = x - r / 2, s = -q - r;
  let rq = Math.round(q), rr = Math.round(r), rs = Math.round(s);
  const dq = Math.abs(rq - q), dr = Math.abs(rr - r), ds = Math.abs(rs - s);
  if (dq > dr && dq > ds) rq = -rr - rs; else if (dr > ds) rr = -rq - rs;
  return [rq, rr];
}
const pairs = (flat) => { const out = []; for (let i = 0; i < flat.length; i += 2) out.push([flat[i], flat[i + 1]]); return out; };

/** The free part of the window: the stage minus the panels along its edges. A panel low on the screen
 *  raises its floor and a short one near the top lowers its ceiling; a tall panel at a side either narrows
 *  the free part or, when it ends higher up, the picture may go under it instead (or above it): whichever
 *  leaves the larger square is taken. */
function freeRect() {
  const W = innerWidth, H = innerHeight;
  const boxes = layoutPanels();
  let L = 8, R = W - 8, T = 8, B = H - 8;
  const sides = [];
  for (const [id, b] of Object.entries(boxes)) {
    if (!b || id === "inspector") continue;
    if (b.height > H * 0.25 && b.width < W * 0.5) sides.push(b);
    else if (b.top > H * 0.55) B = Math.min(B, b.top - 6);
    else if (b.top < H * 0.3) T = Math.max(T, b.bottom + 6);
  }
  let best = null;
  for (let mask = 0; mask < 1 << sides.length; mask++) {
    const f = { L, R, T, B };
    sides.forEach((b, k) => {
      const left = (b.left + b.right) / 2 < W / 2;
      if (mask & (1 << k)) {            // keep clear of it vertically: under it, or above it
        if (H - b.bottom > b.top) f.T = Math.max(f.T, b.bottom + 6); else f.B = Math.min(f.B, b.top - 6);
      } else if (left) f.L = Math.max(f.L, b.right + 6);
      else f.R = Math.min(f.R, b.left - 6);
    });
    const side = Math.min(f.R - f.L, f.B - f.T);
    if (!best || side > best.side) best = { ...f, side };
  }
  if (best.R - best.L < 160) { best.L = 8; best.R = W - 8; }
  if (best.B - best.T < 140) { best.T = 8; best.B = H - 8; }
  return best;
}

/** Publishes the lengths planar.css places panels with (--tools-w, --timeline-h, and --insp-max: how far
 *  down the inspector may reach before it meets a panel under it), and returns the panels' boxes. */
function layoutPanels() {
  const root = document.documentElement.style;
  const box = (id) => { const e = $(id); return e && !e.hidden && getComputedStyle(e).display !== "none" ? e.getBoundingClientRect() : null; };
  const boxes = measurePanels([]);
  root.setProperty("--tools-w", `${Math.round(boxes.tools?.width ?? 0)}px`);
  boxes.timeline = box("timeline");   // read after --tools-w: it is placed with it
  root.setProperty("--timeline-h", `${Math.round(boxes.timeline?.height ?? 0)}px`);
  for (const id of ["settings", "model_notes", "legend"]) boxes[id] = box(id);
  const card = box("inspector");
  if (card) {
    let floor = innerHeight - 12;
    for (const id of ["legend", "timeline", "tools"]) {
      const b = boxes[id];
      if (b && b.left < card.right && card.left < b.right && b.top > card.top) floor = Math.min(floor, b.top - 8);
    }
    root.setProperty("--insp-max", `${Math.max(160, Math.round(floor - card.top))}px`);
  }
  return boxes;
}

function fitView() {
  if (!engine) return;
  const pts = pairs(engine.initial_nodes()).map(([q, r]) => toWorld(q, r));
  const pad = 1.6;
  const xs = pts.map((p) => p[0]), ys = pts.map((p) => p[1]);
  const minX = Math.min(...xs) - pad, maxX = Math.max(...xs) + pad;
  const minY = Math.min(...ys) - pad, maxY = Math.max(...ys) + pad;
  const f = freeRect();
  view.scale = Math.min((f.R - f.L) / (maxX - minX), (f.B - f.T) / (maxY - minY), 60);
  view.ox = (f.L + f.R) / 2 - ((minX + maxX) / 2) * view.scale;
  view.oy = (f.T + f.B) / 2 - ((minY + maxY) / 2) * view.scale;
}

function sizeCanvas() {
  const dpr = devicePixelRatio || 1;
  canvas.width = Math.round(innerWidth * dpr);
  canvas.height = Math.round(innerHeight * dpr);
  canvas.getContext("2d").setTransform(dpr, 0, 0, dpr, 0, 0);
}

function readColors() {
  colors = readTokens({
    canvas: "--canvas", grid: "--c-grid", cont: "--s-idle", exp: "--s-moving", hole: "--x-cavity", lead: "--s-done",
    view: "--m-view", decide: "--m-view-decide", select: "--accent", text: "--text", on: "--surface-solid",
  });
  // --c-grid is an RGB triple: lattice dots and cell outlines take their own alpha.
  colors.node = `rgba(${colors.grid}, 0.45)`;
  colors.line = `rgba(${colors.grid}, 0.6)`;
}

/* ---------------------------------------------------------------- drawing */
function hexPath(ctx, x, y, rad) {
  ctx.beginPath();
  for (let k = 0; k < 6; k++) {
    const a = Math.PI / 6 + (k * Math.PI) / 3;
    ctx[k ? "lineTo" : "moveTo"](x + rad * Math.cos(a), y + rad * Math.sin(a));
  }
  ctx.closePath();
}

function arrow(ctx, x, y, dir, s, color) {
  const [dx, dy] = toWorld(DIRS[dir][0], DIRS[dir][1]);
  const ex = x + dx * s * 0.8, ey = y + dy * s * 0.8;
  ctx.strokeStyle = color; ctx.fillStyle = color; ctx.lineWidth = 1.6;
  ctx.setLineDash([4, 3]);
  ctx.beginPath(); ctx.moveTo(x, y); ctx.lineTo(ex, ey); ctx.stroke();
  ctx.setLineDash([]);
  const a = Math.atan2(ey - y, ex - x), h = Math.max(5, s * 0.16);
  ctx.beginPath(); ctx.moveTo(ex, ey);
  ctx.lineTo(ex - h * Math.cos(a - 0.45), ey - h * Math.sin(a - 0.45));
  ctx.lineTo(ex - h * Math.cos(a + 0.45), ey - h * Math.sin(a + 0.45));
  ctx.closePath(); ctx.fill();
}

let drawn = 0;
function render() {
  if (!engine) return;
  const ctx = canvas.getContext("2d");
  const W = innerWidth, H = innerHeight;
  ctx.fillStyle = colors.canvas; ctx.fillRect(0, 0, W, H);
  const s = view.scale, R = s * 0.36;

  // the lattice in the frame
  ctx.fillStyle = colors.node;
  const xMin = -view.ox / s, xMax = (W - view.ox) / s;
  const rMin = Math.floor(-view.oy / s / SQ3_2) - 1, rMax = Math.ceil((H - view.oy) / s / SQ3_2) + 1;
  const dot = Math.max(1.2, s * 0.05);
  for (let r = rMin; r <= rMax; r++) {
    for (let q = Math.floor(xMin - r / 2) - 1; q <= Math.ceil(xMax - r / 2) + 1; q++) {
      const [x, y] = toScreen(q, r);
      ctx.beginPath(); ctx.arc(x, y, dot, 0, 2 * Math.PI); ctx.fill();
    }
  }
  // hole nodes
  for (const [q, r] of pairs(engine.hole_nodes())) {
    const [x, y] = toScreen(q, r);
    hexPath(ctx, x, y, s * 0.55);
    ctx.globalAlpha = 0.3; ctx.fillStyle = colors.hole; ctx.fill(); ctx.globalAlpha = 1;
    ctx.strokeStyle = colors.hole; ctx.lineWidth = 1.2; ctx.stroke();
  }
  // semi-occupied nodes
  ctx.setLineDash([3, 3]);
  for (const [q, r] of pairs(engine.semi_nodes())) {
    const [x, y] = toScreen(q, r);
    ctx.beginPath(); ctx.arc(x, y, R, 0, 2 * Math.PI);
    ctx.strokeStyle = colors.exp; ctx.lineWidth = 1.5; ctx.stroke();
  }
  ctx.setLineDash([]);
  // the selected particle's 2-hop view
  const insp = selected >= 0 ? JSON.parse(engine.inspect_json(selected)) : null;
  if (insp) {
    for (const c of insp.cells) {
      const [x, y] = toScreen(c.at[0], c.at[1]);
      hexPath(ctx, x, y, s * 0.55);
      ctx.strokeStyle = colors.view; ctx.globalAlpha = 0.7; ctx.lineWidth = 1.2; ctx.stroke(); ctx.globalAlpha = 1;
    }
  }
  // particles: expanded bodies first, so contracted particles and leader rings stay on top
  const snap = engine.snapshot();
  const finished = engine.is_finished();
  const parts = [];
  for (let i = 0; i < snap.length; i += 5) parts.push(snap.slice(i, i + 5));
  ctx.strokeStyle = colors.exp; ctx.lineCap = "round"; ctx.lineWidth = R * 1.7;
  for (const [q, r, exp] of parts) {
    if (exp < 0) continue;
    const [x, y] = toScreen(q, r);
    const [tx, ty] = toScreen(q + DIRS[exp][0], r + DIRS[exp][1]);
    ctx.beginPath(); ctx.moveTo(x, y); ctx.lineTo(x + (tx - x) * 0.5, y + (ty - y) * 0.5); ctx.stroke();
  }
  ctx.lineCap = "butt";
  for (const [q, r, exp] of parts) {
    if (exp >= 0) continue;
    const [x, y] = toScreen(q, r);
    ctx.fillStyle = colors.cont;
    ctx.beginPath(); ctx.arc(x, y, R, 0, 2 * Math.PI); ctx.fill();
    if (finished) {
      const w = Math.max(2, s * 0.09);
      ctx.strokeStyle = colors.lead; ctx.lineWidth = w;
      ctx.beginPath(); ctx.arc(x, y, R + w, 0, 2 * Math.PI); ctx.stroke();
    }
  }
  parts.forEach(([q, r, exp, pk, pd], i) => {
    const [x, y] = toScreen(q, r);
    if (pk === 1) arrow(ctx, x, y, pd, s, colors.decide);              // committed expansion (asynchronous)
    if (pk === 2 && exp >= 0) arrow(ctx, x, y, exp, s, colors.decide); // committed contraction
    if (i === selected) {
      ctx.strokeStyle = colors.select; ctx.lineWidth = 2.5;
      ctx.beginPath(); ctx.arc(x, y, R + 4, 0, 2 * Math.PI); ctx.stroke();
    }
  });
  if (insp) fillInspector(insp);
  drawn++;
}

/* -------------------------------------------------------------- inspector */
const inspector = createInspector($("inspector"), {
  noun: "particle",
  onClose: () => select(-1),
  onCenter: () => {
    if (selected < 0) return;
    const p = engine.snapshot().slice(selected * 5, selected * 5 + 2);
    const [x, y] = toWorld(p[0], p[1]);
    const f = freeRect();
    view.ox = (f.L + f.R) / 2 - x * view.scale;
    view.oy = (f.T + f.B) / 2 - y * view.scale;
    render();
  },
});
const LABEL = { C: "contracted", E: "expanded", I: "hole node (in)", O: "exterior (out)" };
const dirWord = (d) => `d${d}`;
const actionWords = (a) => (!a ? "nothing" : a.kind === "expand" ? `expand toward ${dirWord(a.dir)}` : "contract");

function fillInspector(d) {
  const counts = { C: 0, E: 0, I: 0, O: 0 };
  for (const c of d.cells) if (!(c.local[0] === 0 && c.local[1] === 0)) counts[c.label]++;
  if (!inspector.open) { inspector.show(true); layoutPanels(); }
  const stateKey = d.expanded >= 0 ? "p-exp" : "p-cont";
  inspector.title(`Particle ${d.particle}`, `<span class="chip"><span class="dot ${stateKey}"></span>${d.expanded >= 0 ? "expanded" : "contracted"}</span>`);
  inspector.rows("identity", [["Algorithm", algorithm.value === "chle" ? "CHLE (Alg. 2)" : "LESC (Alg. 1)"]]);
  const target = d.expanded >= 0 ? [d.node[0] + DIRS[d.expanded][0], d.node[1] + DIRS[d.expanded][1]] : null;
  inspector.rows("position", [["Node (q, r)", `(${d.node[0]}, ${d.node[1]})`],
    ...(target ? [["Edge to", `(${target[0]}, ${target[1]}), ${dirWord(d.expanded)}`]] : [])]);
  inspector.rows("view", [
    ["Sees", `${d.cells.length} nodes: ${counts.C} C, ${counts.E} E, ${counts.I} I, ${counts.O} O`],
    ["Counted neighbours", d.considered.length ? d.considered.map(dirWord).join(", ") : "none"],
    ["Connected", d.connected ? "yes" : "no"],
    ["Sees a leader team (Π)", d.in_pi ? "yes" : "no"],
  ]);
  drawLocalView(inspector.inset, d);
  inspector.caption(`Its own frame (rotated ${d.orient.rot * 60}°${d.orient.mirror ? ", mirrored" : ""}): its d0 points right. `
    + "C contracted, E expanded, I hole node, O exterior; ringed: the neighbours its rule counts.");
  inspector.rows("memory", [["Own frame", `rotated ${d.orient.rot * 60}°${d.orient.mirror ? ", mirrored" : ""}`],
    ["Committed action", d.pending ? `${actionWords(d.pending)} (${escapeHtml(d.pending.rule)}), from an earlier look` : "none"]]);
  inspector.rows("next", [["Would do now", escapeHtml(actionWords(d.decision))]]);
  inspector.why(escapeHtml(d.reason), d.decision ? d.decision.rule : "No rule fires", "No explanation for this one.");
}

/** The 19 nodes the particle sees, drawn in its own frame (labels as the rules read them). */
function drawLocalView(c, d) {
  const box = c.getBoundingClientRect();
  const dpr = devicePixelRatio || 1;
  c.width = Math.round(box.width * dpr); c.height = Math.round(box.height * dpr);
  const ctx = c.getContext("2d");
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, box.width, box.height);
  const s = Math.min(box.width / 5.6, box.height / (4 * SQ3_2 + 1.3));
  const cx = box.width / 2, cy = box.height / 2;
  const at = (l) => { const [x, y] = toWorld(l[0], l[1]); return [cx + x * s, cy + y * s]; };
  const counted = new Set(d.local.considered.map((g) => `${DIRS[g][0]},${DIRS[g][1]}`));
  ctx.font = `600 ${Math.max(10, Math.round(s * 0.36))}px system-ui, sans-serif`;
  ctx.textAlign = "center"; ctx.textBaseline = "middle";
  for (const cell of d.cells) {
    const [x, y] = at(cell.local);
    const centre = cell.local[0] === 0 && cell.local[1] === 0;
    hexPath(ctx, x, y, s * 0.55);
    const fill = cell.label === "C" ? colors.cont : cell.label === "E" ? colors.exp : cell.label === "I" ? colors.hole : null;
    if (fill) { ctx.globalAlpha = cell.label === "I" ? 0.35 : 1; ctx.fillStyle = fill; ctx.fill(); ctx.globalAlpha = 1; }
    const isCounted = counted.has(`${cell.local[0]},${cell.local[1]}`);
    ctx.lineWidth = isCounted ? 2.5 : 1;
    ctx.strokeStyle = isCounted ? colors.decide : colors.line;
    ctx.stroke();
    ctx.fillStyle = cell.label === "C" || cell.label === "E" ? colors.on : colors.text;
    ctx.fillText(centre ? "p" : cell.label, x, y);
  }
  if (d.local.decision >= 0) arrow(ctx, cx, cy, d.local.decision, s, colors.decide);
  else if (d.decision && d.decision.kind === "contract" && d.local.expanded >= 0) arrow(ctx, cx, cy, d.local.expanded, s, colors.decide);
  c.title = Object.entries(LABEL).map(([k, v]) => `${k} = ${v}`).join(", ");
}

function select(i) {
  selected = engine && i >= 0 && i < engine.particle_count() ? i : -1;
  if (selected < 0) { inspector.show(false); layoutPanels(); }
  render();
  return selected;
}

/* ----------------------------------------------------------------- status */
/** One scheduler event in words (for stepping and replay). */
function describeEvent(e) {
  if (!e) return "none yet";
  const who = `#${e.i}, particle ${e.p}`;
  switch (e.kind) {
    case "look":
      if (!e.decision) return `${who} looks: no rule applies, it stays`;
      return `${who} looks: it will ${e.decision === "contract" ? "contract" : `expand toward d${e.decision.expand}`} (${e.rule})`;
    case "expand": return `${who} expands toward d${e.dir} (${e.rule})`;
    case "expand-blocked": return `${who} cannot expand toward d${e.dir}: that edge is already taken`;
    case "contract": return `${who} contracts from (${e.from}) into (${e.to})`;
    case "contract-blocked": return `${who} cannot contract into (${e.to}): the node is occupied, it stays expanded`;
    default: return `${who} ${e.kind}`;
  }
}
function describeRound(r) {
  if (!r) return "none finished yet";
  const blocked = r.blocked_expansions + r.blocked_contractions;
  return `#${r.round}${r.complete ? "" : " (cut short)"}: ${r.expansions} expanded, ${r.contractions} contracted`
    + `${blocked ? `, ${blocked} blocked` : ""}; then ${r.contracted} contracted, ${r.expanded} expanded, ${plural(r.in_nodes, "hole node")}`;
}
function describeFailure(st) {
  const parts = [];
  if (st.in_nodes) parts.push(`${plural(st.in_nodes, "hole node")} left`);
  if (!st.leaders_in_pi) parts.push(st.leaders.length > 3 ? `${st.leaders.length} contracted particles remain` : st.leaders.length ? "the leaders are not mutually adjacent" : "no contracted particle");
  if (st.connectivity_violations) parts.push("connectivity broke");
  return parts.join(", ");
}

let status = null;
function updateStatus() {
  const st = status = JSON.parse(engine.status_json());
  const events = engine.events(), rounds = engine.rounds();
  furthest = Math.max(furthest, events);
  state = engine.is_finished() ? "ended" : mode === "idle" ? (events ? "paused" : "ready") : "running";
  $("hud_time").textContent = String(rounds);
  $("hud_events").textContent = String(events);
  const hs = $("hud_status");
  hs.textContent = state === "ended" ? (st.success ? "done" : st.finish === "limit" ? "round limit" : st.finish === "step-limit" ? "step limit" : "settled") : state;
  hs.classList.toggle("ended", state === "ended");
  $("hud_bar").style.width = `${initialHoles ? Math.round(100 * (1 - st.in_nodes / Math.max(initialHoles, st.in_nodes))) : 100}%`;
  $("hud_particles").textContent = `${st.particles}: ${st.particles - st.expanded} C, ${st.expanded} E`;
  $("hud_holes").textContent = String(st.in_nodes);
  $("hud_breaks").textContent = String(st.connectivity_violations);
  $("hud_round").textContent = describeRound(JSON.parse(engine.last_round_json()));
  $("hud_event").textContent = describeEvent(JSON.parse(engine.last_event_json()));
  $("legend_cont").textContent = String(st.particles - st.expanded);
  $("legend_exp").textContent = String(st.expanded);
  $("legend_hole").textContent = String(st.in_nodes);
  const verdict = $("hud_verdict");
  verdict.hidden = state !== "ended";
  if (state === "ended") {
    verdict.className = `verdict hud-extra ${st.success ? "ok" : "bad"}`;
    // The line-9 fallback is a case the paper excludes, so a run that used it is
    // outside Theorem 5.1 and its end is an outcome of this implementation, not a
    // failed prediction (docs/chle.md, section 6). Name the fallback first.
    const fallback = st.line9_anomalies > 0
      ? `Line-9 fallback used ${st.line9_anomalies} time${st.line9_anomalies === 1 ? "" : "s"} (two or more hole nodes in a three-node arc, a case the paper excludes), so Theorem 5.1 does not cover this run. `
      : "";
    const outcome = st.success
      ? (st.leaders.length === 1 ? "Done: holes compacted, one leader elected." : `Done: holes compacted, ${st.leaders.length} mutually adjacent leaders elected.`)
      : st.finish === "limit" ? `Stopped at the round limit without settling (${st.verdict}).`
        : st.finish === "step-limit" ? `Stopped at the step limit (${st.verdict}).`
          : fallback ? `Outcome of this implementation: settled with ${describeFailure(st)}.`
            : `Settled, but not as Theorem 5.1 predicts: ${describeFailure(st)}.`;
    verdict.textContent = fallback + outcome;
  }
  const replay = $("replay");
  replay.max = String(furthest);
  replay.value = String(events);
  $("replay_label").textContent = `event ${events} / ${furthest} · round ${rounds}`;
  const playBtn = $("play");
  playBtn.querySelector("[data-icon]").dataset.icon = mode === "play" ? "pause" : "play";
  renderIcons(playBtn);
  playBtn.querySelector(".label").textContent = mode === "play" ? "Pause" : "Play";
  playBtn.title = `${mode === "play" ? "Pause" : "Play"} (Space)`;
}

/* ---------------------------------------------------------------- the run */
function values() { return settings.values; }
function specText(v = values()) {
  if (v.shape === "random") return `random:${v.random_n},${v.random_holes},${v.random_seed}`;
  if (v.shape === "custom") return v.custom;
  return v.shape;
}

/** Builds a new run from the settings; on an invalid shape, keeps the old run and says why. */
function rebuild({ keepView = false, spec = specText() } = {}) {
  const v = values();
  let next;
  try {
    next = new wasm.PlanarEngine(spec, algorithm.value, v.sched, Number(v.seed) || 0, v.walls, v.contract, Number(v.delay) || 0);
    next.set_limits(Number(v.max_rounds) || 0, Number(v.max_steps) || 0);
  } catch (e) {
    toast(String(e?.message ?? e), true);
    return false;
  }
  engine?.free();
  engine = next;
  handle.engine = engine;
  initialHoles = engine.hole_nodes().length / 2;
  selected = -1;
  furthest = 0;
  inspector.show(false);
  setMode("idle");
  if (!keepView) fitView();
  settings.refresh?.();
  render();
  updateStatus();
  updateAddress();
  return true;
}

function onSetting(key) {
  if (!wasm) return;
  if (key !== null && SETTINGS.find((s) => s.key === key)?.local) return;
  rebuild({ keepView: !["shape", "random_n", "random_holes", "random_seed", "custom"].includes(key) });
}

function setMode(m) { mode = m; if (engine) updateStatus(); }
function play(on = mode !== "play") { if (engine.is_finished() && on) return; setMode(on ? "play" : "idle"); }
function stepEvents(n = 1) { setMode("idle"); for (let k = 0; k < n && engine.step(); k++); render(); updateStatus(); }
function stepRound() {
  setMode("idle");
  const r = engine.rounds();
  while (engine.rounds() === r && engine.step());
  render(); updateStatus();
}
function runToEnd() { setMode("fast"); }
function reset() { setMode("idle"); engine.seek(0); furthest = 0; render(); updateStatus(); }
function seek(k) { setMode("idle"); engine.seek(Math.max(0, Number(k) || 0)); render(); updateStatus(); }

function frame() {
  if (engine && mode !== "idle") {
    const speed = mode === "fast" ? Infinity : Number(playback.value);
    if (speed === Infinity) {
      const t0 = performance.now();
      while (performance.now() - t0 < 12 && engine.step_many(2000) > 0);
    } else engine.step_many(speed);
    if (engine.is_finished()) { setMode("idle"); toast("The run has ended: see the verdict in the panel"); }
    render();
    updateStatus();
  }
  requestAnimationFrame(frame);
}

/* ------------------------------------------------------------------ links */
function caseLink() {
  const q = linkQuery({ values: values(), algorithm: algorithm.value === "chle" ? null : algorithm.value, playback: playback.value }, schema,
    { defaultSpeed: DEFAULT_SPEED, omit: (s, v) => s.parent === "shape" && !(s.showIf?.(v) ?? true) });
  return `${pageAddress()}${q ? `?${q}` : ""}`;
}
function updateAddress() { try { history.replaceState(null, "", caseLink()); } catch {} }

/* ------------------------------------------------------------------ input */
algorithm.addEventListener("change", () => rebuild({ keepView: true }));
playback.addEventListener("change", updateAddress);
$("play").addEventListener("click", () => play());
$("step_event").addEventListener("click", () => stepEvents(1));
$("step_time").addEventListener("click", stepRound);
$("run_end").addEventListener("click", runToEnd);
$("reset").addEventListener("click", reset);
$("defaults").addEventListener("click", () => settings.reset());
$("replay").addEventListener("input", (e) => seek(e.target.value));
$("replay_back").addEventListener("click", () => seek(engine.events() - 1));
$("fit").addEventListener("click", () => { fitView(); render(); });
const togglePanel = (id, on) => {
  const el = $(id);
  el.hidden = on === undefined ? !el.hidden : !on;
  $("toggle_settings").setAttribute("aria-pressed", String(!$("settings").hidden));
  fitView(); render();
};
$("toggle_settings").addEventListener("click", () => togglePanel("settings"));
$("close_settings").addEventListener("click", () => togglePanel("settings", false));
$("model_notes_head").addEventListener("click", () => {
  const notes = $("model_notes"), body = $("model_notes_body");
  const open = body.hidden;
  body.hidden = !open;
  notes.classList.toggle("folded", !open);
  $("model_notes_head").setAttribute("aria-expanded", String(open));
});
$("edit").addEventListener("click", () => {
  editing = !editing;
  $("edit").setAttribute("aria-pressed", String(editing));
  document.body.classList.toggle("editing", editing);
  if (editing) { seek(0); toast("Editing: click a node to add or remove a particle. The shape must stay connected."); }
});
$("copy_shape").addEventListener("click", async () => {
  const art = engine.initial_art();
  const ok = await copyText(art).then(() => true, () => false);
  toast(ok ? "The start shape is copied as text: paste it into Custom (text)." : "Could not reach the clipboard.");
});
canvas.addEventListener("click", (ev) => {
  if (!engine) return;
  const [q, r] = fromScreen(ev.clientX, ev.clientY);
  if (editing) {
    const nodes = pairs(engine.initial_nodes());
    const i = nodes.findIndex(([a, b]) => a === q && b === r);
    if (i >= 0) nodes.splice(i, 1); else nodes.push([q, r]);
    const spec = nodes.map(([a, b]) => `${a},${b}`).join(" ");
    if (rebuild({ keepView: true, spec })) {
      // The edited shape becomes the custom setting, so the link and a reload keep it.
      settings.set("custom", engine.initial_art(), false);
      settings.set("shape", "custom", false);
      updateAddress();
    }
    return;
  }
  select(engine.particle_at(q, r));
});
canvas.addEventListener("wheel", (ev) => {
  ev.preventDefault();
  const k = Math.exp(-ev.deltaY * 0.0015);
  const scale = Math.min(120, Math.max(4, view.scale * k));
  view.ox = ev.clientX - ((ev.clientX - view.ox) * scale) / view.scale;
  view.oy = ev.clientY - ((ev.clientY - view.oy) * scale) / view.scale;
  view.scale = scale;
  render();
}, { passive: false });
addEventListener("resize", () => { sizeCanvas(); fitView(); render(); });

const theme = createTheme({ key: "silbot-theme", button: $("theme"), onChange: () => { readColors(); render(); } });
const shortcuts = createShortcuts({
  overlay: $("shortcuts"),
  button: $("help"),
  rows: [
    { label: "Play / pause", keys: [{ key: " ", run: () => play() }] },
    { label: "One event (a Look or an Act)", keys: [{ key: "ArrowRight", shift: false, run: () => stepEvents(1) }] },
    { label: "One round", keys: [{ key: "ArrowRight", shift: true, run: stepRound }] },
    { label: "One event back (replay)", keys: [{ key: "ArrowLeft", run: () => seek(engine.events() - 1) }] },
    { label: "Run to the end", keys: [{ key: "e", run: runToEnd }] },
    { label: "Back to the start", keys: [{ key: "r", run: reset }] },
    { label: "Settings", keys: [{ key: "s", run: () => togglePanel("settings") }] },
    { label: "Edit the start shape", keys: [{ key: "d", run: () => $("edit").click() }] },
    { label: "Fit in view", keys: [{ key: "f", run: () => $("fit").click() }] },
    { label: "Clean view", keys: [{ key: "h", run: () => { toggleClean(); fitView(); render(); } }] },
    { label: "Theme", keys: [{ key: "t", run: () => theme.cycle() }] },
    { label: "This list", keys: [{ key: "?", run: () => shortcuts.open(!shortcuts.isOpen) }] },
    { label: "Close the inspector", keys: [{ key: "Escape", always: true, run: () => select(-1) }] },
    { label: "Inspect a particle (or, editing, add or remove one)", show: "Click" },
    { label: "Zoom", show: "Scroll" },
  ],
});

/* ------------------------------------------------------------ test handle */
const handle = window.silbot = {
  page: "planar",
  ready,
  get state() { return state; },
  get error() { return failure; },
  settings,
  theme,
  engine: null,
  get algorithm() { return algorithm.value; },
  get selected() { return selected; },
  get drawn() { return drawn; },
  /** The final-status JSON of the run as it stands (events and rounds added). */
  stats: () => ({ ...JSON.parse(engine.status_json()), events: engine.events(), rounds: engine.rounds(), finished: engine.is_finished() }),
  lastEvent: () => JSON.parse(engine.last_event_json()),
  lastRound: () => JSON.parse(engine.last_round_json()),
  inspect: (i = selected) => (i >= 0 ? JSON.parse(engine.inspect_json(i)) : null),
  presets: () => JSON.parse(wasm.planar_presets()).map((p) => p.name),
  schemaPresets: () => PRESETS.map(([v]) => v).filter((v) => v !== "random" && v !== "custom"),
  select, play, step: stepEvents, stepRound, runToEnd, reset, seek,
  /** Where particle i is drawn, in CSS pixels. */
  screenOf: (i) => { const s = engine.snapshot(); return toScreen(s[i * 5], s[i * 5 + 1]); },
  setAlgorithm: (a) => { algorithm.value = a; rebuild({ keepView: true }); },
  caseLink,
};

/* ------------------------------------------------------------------ start */
async function start() {
  const pkg = new URL("./pkg/", import.meta.url);
  // The package is loaded with its build id, so new page code never meets a cached old binary.
  const { id } = await fetch(new URL("build.json", pkg), { cache: "no-store" }).then((r) => (r.ok ? r.json() : {})).catch(() => ({}));
  const suffix = id ? `?v=${encodeURIComponent(id)}` : "";
  wasm = await import(new URL(`silbot_wasm.js${suffix}`, pkg));
  await wasm.default({ module_or_path: new URL(`silbot_wasm_bg.wasm${suffix}`, pkg) });
  presetNotes = Object.fromEntries(JSON.parse(wasm.planar_presets()).map((p) => [p.name, p.description]));
  presetNotes.random = "A connected blob of random shape, with interior nodes removed as holes.";
  presetNotes.custom = "Your own shape, as text: edit it in its window, or with the pencil on the lattice.";
  theme.apply(link.theme ?? theme.current, false);
  readColors();
  sizeCanvas();
  if (!rebuild()) rebuild({ spec: "hex3-hole7" });
  $("loading").hidden = true;
  if (innerWidth <= 760) togglePanel("settings", false);
  requestAnimationFrame(frame);
  resolveReady(true);
}

start().catch((e) => {
  failure = String(e?.message ?? e);
  state = "error";
  console.error(e);
  $("loading").hidden = false;
  $("loading").querySelector(".spinner").hidden = true;
  $("loading_text").textContent = `The planar model could not start: ${failure}`;
  rejectReady(new Error(failure));
});
