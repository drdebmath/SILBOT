/* SILBOT: the page.
 *
 * The Rust engine (crates/silbot-wasm, loaded from web/pkg) owns the simulation, the WebGL2 scene, the
 * camera and the canvas input. This file owns the chrome, built on the shared visual kit (web/kit/):
 * toolbar, settings, HUD, inspector, legend, view tools, shortcuts, theme, links and embedding. It drives
 * the engine from one animation loop: `app.frame(ts)` advances and draws, and returns what changed. */
import { icon, renderIcons } from "./icons.js";
import { buildSettings, readConfig } from "./kit/settings-kit.js";
import { buildEmbedDialog, copyText, hostMessages, linkQuery, pageAddress, readLink, setUpEmbed, whenFirstSeen } from "./kit/link-kit.js";
import { createInspector, createShortcuts, createTheme, createTip, createToast, measurePanels, toggleClean } from "./kit/shell.js";
import { DEFAULT_SPEED, LINK_ALIASES, PRESETS, SPEEDS, TURN_SPEEDS, schema, viewSchema } from "./settings.js";
import { PALETTE, paletteFloats, readMarks, readPalette } from "./theme.js";
import { cubeFaceAt, drawLocalView, drawOverlay, drawViewCube, fitCanvas } from "./overlay.js";

const $ = (id) => document.getElementById(id);
const escapeHtml = (t) => String(t).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;

renderIcons();

/* ------------------------------------------------------------------ state */
let wasm = null;
let app = null;            // the engine handle (SilbotApp)
let stats = null;          // the last `stats_json`
let marks = readMarks();   // token colours for the 2D drawings
let baseCamera = null;     // the camera a new page starts with
let baseFunnels = "[]";    // the funnels the scenario itself places
let state = "loading";
let failure = null;
let resolveReady, rejectReady;
const ready = new Promise((resolve, reject) => { resolveReady = resolve; rejectReady = reject; });
ready.catch(() => {}); // a page with no WebGL2 says so on screen; nothing else to do

const toast = createToast($("toast"));
const tip = createTip($("tip"));
const canvas = $("canvas");
const overlayCanvas = $("overlay2d");

/* ------------------------------------------------------------------- link */
const link = readLink(location.search, schema, { aliases: LINK_ALIASES });
if (link.embed) setUpEmbed(link);
const narrow = () => innerWidth <= 760 || innerHeight <= 520;

/* --------------------------------------------------------------- settings */
const settings = buildSettings($("settings_body"), schema, onSetting, { storage: "silbot" });
const view = buildSettings($("view_body"), viewSchema, onView, { storage: "silbot-view" });
$("funnel_tools").innerHTML = `<p id="funnel_note" class="sub"></p>
  <div class="row"><button id="remove_funnels" class="btn small outline" type="button" title="Remove every funnel and stop the fill">Remove funnels</button>
  <button id="force_solidify" class="btn small outline" type="button" title="Turn every remaining particle into wall, bottom-up">Force solidify</button></div>`;
$("algorithm").innerHTML = PRESETS.map(([v, label]) => `<option value="${v}">${label}</option>`).join("");
// A link's settings go into the panel before the engine starts, so the first run is already the linked one.
settings.apply(link.settings);

/** The values the engine builds a run from: every setting of the schema that is the core's. */
const coreSettings = () => readConfig(schema, settings.values);

function say(error) { toast(String(error?.message ?? error), true); }

function onSetting(key, values) {
  if (!app) return;
  try {
    if (key === null) {
      app.apply_settings(JSON.stringify(coreSettings()));
      afterRebuild(true);
    } else if (schema.SETTINGS.find((s) => s.key === key)?.local !== true) {
      const result = app.on_setting(key, JSON.stringify(values[key]));
      if (result === "rebuilt") afterRebuild(key === "preset");
    }
  } catch (e) { say(e); }
  syncRun();
  updateAddress();
}

function onView(key, values) {
  if (!app) return;
  try {
    for (const k of key === null ? Object.keys(values) : [key]) app.set_view(k, JSON.stringify(values[k]));
  } catch (e) { say(e); }
  $("structure").title = `Structure: ${viewSchema.SETTINGS[0].options.find(([v]) => v === values.structure)?.[1] ?? ""} (V cycles)`;
  drawLegend();
}

/** After the engine built a new run. `scenario`: it placed the scenario's own funnels. */
function afterRebuild(scenario) {
  if (scenario) baseFunnels = app.funnels_json();
  lastInspect = "";
  syncSelection();
  syncCaption();
}

/* -------------------------------------------------------------- transport */
const playback = $("playback");
let speedFromLink = link.speed === "max" ? "Infinity" : link.speed;
let discreteShown = null;

function speedOptions(discrete) {
  return discrete ? [...SPEEDS, ...TURN_SPEEDS.map(([v, label]) => [v, label, "Per turn"])] : SPEEDS;
}
function fillPlayback(discrete) {
  // A discrete scheduler is watched a turn at a time; continuous time has no turns.
  const fallback = discrete ? "turn:1" : DEFAULT_SPEED;
  const kept = discreteShown === discrete ? playback.value : fallback;
  const wanted = speedFromLink ?? kept;
  speedFromLink = null;
  const groups = new Map();
  for (const [v, label, group = ""] of speedOptions(discrete)) groups.set(group, [...(groups.get(group) ?? []), `<option value="${v}">${label}</option>`]);
  playback.innerHTML = [...groups].map(([g, opts]) => (g ? `<optgroup label="${g}">${opts.join("")}</optgroup>` : opts.join(""))).join("");
  discreteShown = discrete;
  setPlayback([...playback.options].some((o) => o.value === wanted) ? wanted : fallback);
}
function setPlayback(value) {
  if (![...playback.options].some((o) => o.value === value)) throw new Error(`unknown speed ${value}`);
  playback.value = value;
  app.set_speed(value === "Infinity" ? "200" : value);
  playback.title = value.startsWith("turn:") ? "Seconds per turn: each turn plays as who, look, decide, move" : "Simulated time per second";
  updateAddress();
}
function stepSpeed(by) {
  const i = Math.min(playback.options.length - 1, Math.max(0, playback.selectedIndex + by));
  setPlayback(playback.options[i].value);
}

function play(on = !stats?.playing) {
  if (!app) return;
  app.play(on);
  syncRun();
}
function step(unit = "tick", count = 1) {
  if (!app) return;
  app.step(unit === "second" || unit === "time" ? "second" : "tick", Math.max(1, Math.floor(Number(count) || 1)));
  syncRun();
}
function reset() {
  if (!app) return;
  try { app.reset(); } catch (e) { say(e); }
  afterRebuild(false);
  syncRun();
}

/** Reads the run's numbers and brings the buttons in line with them. */
function syncRun() {
  if (!app) return;
  stats = JSON.parse(app.stats_json());
  state = stats.state;
  const playing = stats.playing;
  $("play").innerHTML = `${icon(playing ? "pause" : "play")}<span class="label">${playing ? "Pause" : "Play"}</span>`;
  $("play").title = `${playing ? "Pause" : stats.ended ? "Play a new run" : "Play"} (Space)`;
  $("play").setAttribute("aria-label", playing ? "Pause" : "Play");
  $("dirty").hidden = !stats.dirty;
  $("autofill").setAttribute("aria-pressed", String(stats.is_auto_filling));
  $("autofill").disabled = stats.funnels === 0;
  $("inject").disabled = stats.funnels === 0;
  $("remove_funnels").disabled = stats.funnels === 0;
  $("force_solidify").disabled = stats.active_agents === 0;
  $("funnel_note").textContent = stats.funnels
    ? `${plural(stats.funnels, "funnel")} on the rim. Click a funnel's node to remove it, another rim node to add one.`
    : "No funnel yet: click a rim node on top of the block, or press Play to use the default one.";
  if ($("algorithm").value !== stats.preset) $("algorithm").value = stats.preset;
  $("step_event").title = stats.discrete ? "Step one round, shown as who, look, decide, move (→)" : "Step one tick (→)";
  if (discreteShown !== stats.discrete) fillPlayback(stats.discrete);
  drawHud();
  drawLegend();
}

/* -------------------------------------------------------------------- HUD */
function drawHud() {
  if (!stats) return;
  const t = stats.telemetry;
  const pct = Math.round(stats.fill * 1000) / 10;
  $("hud_time").textContent = `${pct.toFixed(pct === 100 || pct === 0 ? 0 : 1)}%`;
  $("hud_bar").style.width = `${Math.min(100, pct)}%`;
  const status = $("hud_status");
  status.textContent = { ready: "Ready: press Play", running: "Running", paused: "Paused", ended: "Run ended" }[stats.state] ?? stats.state;
  status.classList.toggle("ended", stats.state === "ended");
  $("hud_particles").textContent = `${stats.active_agents} active`;
  $("hud_clock").textContent = `${stats.time.toFixed(1)} s`;
  $("hud_solid").textContent = String(stats.solidified_count);
  $("hud_open").textContent = `${stats.remaining_cavity} / ${stats.initial_cavity}`;
  $("hud_funnels").textContent = `${stats.funnels}${stats.is_auto_filling ? " · filling" : ""}`;
  const row = (id, show, text) => { $(`${id}_row`).hidden = !show; if (show) $(id).textContent = text; };
  row("hud_rounds", stats.discrete, `${t.scheduler_rounds} · ${t.scheduler_activations}`);
  row("hud_waves", !stats.discrete && t.round_number > 0, `${t.round_number} · ${t.last_round.expanded} · ${t.last_round.contracted}`);
  const focus = stats.hole_focus === null ? "" : ` · hole ${stats.hole_focus + 1} shown`;
  row("hud_holes", t.hole_count > 0, `${t.hole_count} (${plural(t.hole_boundary_count, "rim cell")})${focus}`);
  $("hud_holes_row").title = "Click to draw one hole's cycle in full: its rim and its own cells. Click again for the next hole, then none.";
  row("hud_components", t.connectivity !== "unchecked" || stats.components > 1, `${Math.max(t.component_count, stats.components)} · ${t.disconnection_events}`);
  row("hud_circuits", t.communication === "circuits", `${stats.circuits} · ${t.circuit_beeps_received}`);
  row("hud_trapped", stats.trapped > 0 || t.trapped_solidified_count > 0, `${stats.trapped} · ${t.trapped_solidified_count}`);
  $("hud_perf").textContent = `${stats.last_frame_ms.toFixed(2)} ms per frame · ${stats.structure_nodes} nodes`;
}

function drawLegend() {
  if (!stats) return;
  const item = (cls, label, count) => `<span class="item"><span class="dot ${cls}"></span>${label}${count === null ? "" : ` <span class="count">${count}</span>`}</span>`;
  const by = view.values.color_by;
  const items = [];
  if (by === "state") {
    items.push(item("k-idle", "Idle", stats.idle), item("k-moving", "Moving", stats.moving));
    if (stats.trapped > 0) items.push(item("k-held", "Trapped", stats.trapped));
  } else {
    items.push(`<span class="item"><span class="swatches">${[1, 2, 3, 4, 5].map((n) => `<span class="dot k-light-${n}"></span>`).join("")}</span>${by === "channel" ? "Channel" : "Component"} <span class="count">${stats.active_agents}</span></span>`);
  }
  items.push(item("k-solid", "Solidified", stats.solidified_count));
  if (view.values.cavity_markers) items.push(item("k-cavity", "Open cell", stats.remaining_cavity));
  if (stats.funnels) items.push(item("k-home", "Funnel", stats.funnels));
  if (stats.telemetry.hole_count > 0 && view.values.holes) items.push(item("k-suspect", "Hole rim", stats.telemetry.hole_boundary_count));
  const html = items.join("");
  if ($("legend").innerHTML !== html) $("legend").innerHTML = html;
}

/* -------------------------------------------------------------- inspector */
const inspector = createInspector($("inspector"), {
  noun: "particle",
  onClose: () => app?.select(-1),
  onCenter: () => app?.center_on_selected(),
});
let lastInspect = "";
let inspected = null;
const cellText = (p) => `(${p[0]}, ${p[1]}, ${p[2]})`;
const NEXT = {
  fall: "Falls straight down", diagonal: "Falls diagonally", trench: "Crawls along the trench", crawl: "Crawls sideways",
  move: "Moves", arrive: "Arrives: pulls its tail in", wait: "Waits", solidify: "Solidifies at its next look",
  trapped: "Trapped: cannot move", solid: "None: it is wall now",
};

function syncSelection() {
  if (!app) return;
  const text = app.inspect_json();
  if (text === lastInspect) return;
  lastInspect = text;
  const was = inspector.open;
  inspected = JSON.parse(text);
  if (!inspected) {
    inspector.show(false);
    if (was) layout();
    return;
  }
  const d = inspected;
  inspector.show(true); // first, so the local view is drawn at its real size
  inspector.title(`Particle ${d.id}`, `<span class="chip"><span class="dot k-${d.state_key}"></span>${escapeHtml(d.state_key === "held" ? "trapped" : d.state_label)}</span>`);
  const identity = [["Channel", `<span class="chip"><span class="dot k-light-${d.channel}"></span>${d.channel}</span>`]];
  if (d.component) identity.push(["Component", String(d.component)]);
  if (d.communication === "circuits") identity.push(["Circuits", d.circuits.length ? d.circuits.map((c) => `#${c}`).join(", ") : "none"]);
  inspector.rows("identity", identity);
  const position = [["Cell", cellText(d.pos)], ["World", d.world.map((v) => v.toFixed(2)).join(", ")]];
  if (d.hole_boundary) position.push(["Hole", "on the rim of a hole"]);
  inspector.rows("position", position);
  const c = d.counts;
  const sees = [["Neighbours", `${c.free} free · ${c.particle} held · ${c.wall} wall`]];
  if (d.communication !== "implicit") {
    const heard = d.neighbors.filter((n) => n.msg).map((n) => `port ${n.local}: ${n.msg}`);
    sees.push(["Messages", heard.length ? heard.join(", ") : "none"]);
  }
  if (d.communication === "circuits") {
    sees.push(["Beeps heard", String(d.received_beeps)]);
    sees.push(["Pins", `${d.pins[1]} of ${d.pins[0]} bonded · ${d.pins[2]} lit`]);
  }
  inspector.rows("view", sees);
  drawLocalView(inspector.inset, d, marks);
  inspector.caption("Its own frame: ports 0–5 around it in its plane, 6–8 ahead, 9–11 behind. Ring: free, disc: particle, square: wall.");
  const bits = d.memory_bits ? `<span class="bits" title="${d.memory_bits} bits: ${d.mem_state}">${Array.from({ length: d.memory_bits }, (_, i) => `<i class="${(d.mem_state >> i) & 1 ? "on" : ""}"></i>`).join("")}</span>` : "";
  const memory = [["Memory", `${escapeHtml(d.memory_note)}${bits}`]];
  if (d.memory === "standard") {
    memory.push(["Last cell", d.last_pos ? cellText(d.last_pos) : "none yet"]);
    memory.push(["Prefers", `${d.pref[0] > 0 ? "+X" : "−X"}, ${d.pref[1] > 0 ? "+Z" : "−Z"}`]);
  }
  memory.push(["Orientation", escapeHtml(d.orientation_note)]);
  // Its own frame: where its port 0 points, which way it counts its ports, and which side it calls ahead.
  memory.push(["Port 0", d.frame.yaw ? `turned ${d.frame.yaw} × 120°` : "along +X"]);
  memory.push(["Chirality", `<span class="chip">${icon(d.frame.chirality > 0 ? "rotl" : "rotr", 13)}${d.frame.chirality > 0 ? "counter-clockwise" : "clockwise"}</span>`]);
  memory.push(["Ahead", d.frame.z_sign > 0 ? "+Z" : "−Z"]);
  memory.push(["Talks", escapeHtml(d.communication_note)]);
  inspector.rows("memory", memory);
  const next = [["Next", NEXT[d.next] ?? "—"]];
  if (d.target) next.push(["Target", `${cellText(d.target)}${d.target_port === null ? "" : ` · its port ${d.target_port}`}`], ["Progress", `${Math.round(d.progress * 100)}%`]);
  if (d.pending) {
    const cut = d.pending.breaks;
    next.push(["Bonds it breaks", cut.length ? `${plural(cut.length, "contact")}: ${cut.map((o) => `particle ${o}`).join(", ")}` : "none"]);
  }
  if (d.pushed_by !== null) next.push(["Pushed by", `particle ${d.pushed_by}`]);
  if (d.pushes !== null) next.push(["Pushes", `particle ${d.pushes}`]);
  inspector.rows("next", next);
  inspector.why(d.why ? escapeHtml(d.why) : null, d.why_head ?? "", "No explanation for this one.");
  if (!was) layout();
}

/* ------------------------------------------------------- caption, tip, log */
function syncCaption() {
  const cap = app ? JSON.parse(app.caption_json()) : null;
  const el = $("turn_caption");
  if (!cap) { el.hidden = true; return; }
  const names = ["Who", "Look", "Decide", "Move"];
  el.innerHTML = `<div class="cap-head">${escapeHtml(cap.head)}</div>`
    + `<div class="cap-beats">${names.map((n, i) => `<span class="${i === cap.beat ? "on" : ""}">${n}</span>`).join("")}</div>`
    + `<div class="cap-body">${escapeHtml(cap.beats[cap.beat])}</div>`;
  el.dataset.beat = String(cap.beat);
  el.hidden = false;
}
function syncHover() {
  const hover = JSON.parse(app.hover_json());
  if (hover) tip.show(escapeHtml(hover.text), hover.x, hover.y); else tip.hide();
}
const LOG_KEEP = 200;
function appendLogs() {
  const lines = JSON.parse(app.take_logs());
  if (!lines.length) return;
  const list = $("log_list");
  for (const line of lines) {
    const li = document.createElement("li");
    li.textContent = `${(stats?.time ?? 0).toFixed(1)} s  ${line}`;
    list.append(li);
  }
  while (list.children.length > LOG_KEEP) list.firstElementChild.remove();
  list.scrollTop = list.scrollHeight;
  $("hud_last").textContent = lines.at(-1);
  $("hud_last").hidden = false;
}

/* ------------------------------------------------------------------ theme */
function applyPalette(animate = true) {
  marks = readMarks();
  if (!app) return;
  app.set_palette(paletteFloats(), animate);
  lastCube = "";
  if (inspected) drawLocalView(inspector.inset, inspected, marks);
}
const theme = createTheme({ key: "silbot-theme", button: $("theme"), onChange: () => applyPalette(true) });

/* ----------------------------------------------------------------- layout */
function togglePanel(which, on) {
  const el = $(which), other = $(which === "settings" ? "view_panel" : "settings");
  const show = on ?? el.hidden;
  el.hidden = !show;
  if (show) other.hidden = true; // one slot on the left: the model, or the view
  $("toggle_settings").setAttribute("aria-pressed", String(!$("settings").hidden));
  $("toggle_view").setAttribute("aria-pressed", String(!$("view_panel").hidden));
  layout();
}
function toggleLog(on = $("log_panel").hidden) {
  $("log_panel").hidden = !on;
  $("toggle_log").setAttribute("aria-pressed", String(on));
}

/** Publishes the panels' lengths (the kit's --top-h, --hud-bottom, --tools-top) and tells the engine how
 *  much of each edge they cover, so the block is centred in what is left. */
function layout() {
  const boxes = measurePanels(["settings", "view_panel", "inspector"]);
  fitPanels();
  if (!app) return;
  app.resize();
  if (document.body.classList.contains("embed") || document.body.classList.contains("clean")) { app.set_insets(0, 0, 0, 0); return; }
  const side = boxes.settings ?? boxes.view_panel;
  if (innerWidth <= 760) {
    // Phones: the toolbar and the HUD on top, the tools (or a sheet) at the bottom.
    const top = boxes.hud?.bottom ?? boxes.toolbar?.bottom ?? 0;
    const bottom = innerHeight - (side ? side.top : boxes.tools?.top ?? innerHeight);
    app.set_insets(top, 0, bottom, 0);
  } else {
    app.set_insets(boxes.toolbar ? boxes.toolbar.bottom * 0.5 : 0, boxes.hud ? innerWidth - boxes.hud.left : 0, 0, side ? side.right : 0);
  }
}

/** What the stylesheet cannot know: the legend's height (the caption and the log sit above it), and how
 *  far down the inspector may reach before it meets a panel below it. */
function fitPanels() {
  const root = document.documentElement.style;
  const seen = (el) => !el.hidden && getComputedStyle(el).display !== "none";
  root.setProperty("--legend-h", `${seen($("legend")) ? $("legend").offsetHeight : 0}px`);
  const card = $("inspector");
  if (!seen(card)) return;
  let floor = innerHeight - 12;
  for (const id of ["legend", "turn_caption", "log_panel", "tools", "view_cube"]) {
    const el = $(id);
    if (!seen(el)) continue;
    const beside = el.offsetLeft < card.offsetLeft + card.offsetWidth && card.offsetLeft < el.offsetLeft + el.offsetWidth;
    if (beside && el.offsetTop > card.offsetTop) floor = Math.min(floor, el.offsetTop - 8);
  }
  root.setProperty("--insp-max", `${Math.max(140, Math.round(floor - card.offsetTop))}px`);
}

/* -------------------------------------------------------------- view cube */
const cube = $("view_cube_canvas");
let lastCube = "";
let cubeHover = null;
function drawCube() {
  const [theta, phi] = app.camera();
  const key = `${theta.toFixed(3)} ${phi.toFixed(3)} ${cubeHover}`;
  if (key === lastCube) return;
  lastCube = key;
  drawViewCube(cube, theta, phi, marks, cubeHover);
}
const cubeFace = (e) => {
  const rect = cube.getBoundingClientRect();
  const [theta, phi] = app.camera();
  return cubeFaceAt(cube, theta, phi, e.clientX - rect.left, e.clientY - rect.top);
};
cube.addEventListener("pointermove", (e) => { if (app) cubeHover = cubeFace(e)?.name ?? null; });
cube.addEventListener("pointerleave", () => { cubeHover = null; });
cube.addEventListener("click", (e) => {
  if (!app) return;
  const face = cubeFace(e);
  if (face) app.look_from(...face.n);
});

/* ------------------------------------------------------------ view tools */
const CAMERAS = ["iso", "top", "front", "side"];
let cameraIndex = 0;
function camera(name) {
  cameraIndex = Math.max(0, CAMERAS.indexOf(name));
  app?.camera_preset(CAMERAS[cameraIndex]);
  updateAddress();
}
const nextCamera = () => camera(CAMERAS[(cameraIndex + 1) % CAMERAS.length]);
function cycleStructure() {
  const options = viewSchema.SETTINGS[0].options.map(([v]) => v);
  view.set("structure", options[(options.indexOf(view.values.structure) + 1) % options.length]);
  toast(`Structure: ${viewSchema.SETTINGS[0].options.find(([v]) => v === view.values.structure)[1]}`);
}
function toggleFullscreen() {
  if (document.fullscreenElement) document.exitFullscreen();
  else document.documentElement.requestFullscreen?.().catch(() => toast("Full screen is not allowed here", true));
}
document.addEventListener("fullscreenchange", () => {
  const on = Boolean(document.fullscreenElement);
  $("fullscreen").innerHTML = icon(on ? "exitFullscreen" : "fullscreen");
  $("fullscreen").setAttribute("aria-pressed", String(on));
});

/* ------------------------------------------------------- links and export */
const round3 = (v) => Math.round(v * 1000) / 1000;
/** The link's query for the run on screen, at playback speed `speed`. */
function caseQuery(speed = playback.value) {
  return linkQuery({ values: settings.values, algorithm: null, playback: speed }, schema, {
    aliases: LINK_ALIASES,
    defaultSpeed: stats?.discrete ? "turn:1" : DEFAULT_SPEED,
    // A setting that is not in use says nothing about the run.
    omit: (s, v) => (s.showIf && !s.showIf(v)) || (s.key === "shape" && (v.preset === "shaft" || v.preset === "fill")),
    extra: (parts) => {
      if (!app) return;
      const funnels = app.funnels_json();
      if (funnels !== baseFunnels) parts.push(["funnels", JSON.parse(funnels).map((f) => f.join(".")).join(";") || "none"]);
      const cam = [...app.camera()].map(round3);
      if (baseCamera && cam.some((v, i) => Math.abs(v - baseCamera[i]) > 0.002)) parts.push(["cam", cam.join(",")]);
    },
  });
}
const caseLink = () => { const q = caseQuery(); return q ? `${pageAddress()}?${q}` : pageAddress(); };
let addressTimer = 0;
/** Keeps the address bar in step with the run, so the address itself is the link. */
function updateAddress() {
  if (!app || link.embed || state === "loading") return;
  clearTimeout(addressTimer);
  addressTimer = setTimeout(() => {
    try { history.replaceState(null, "", caseLink()); } catch {}
  }, 250);
}

function download(name, blob) {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(blob);
  a.download = name;
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}
/** The view as a picture: the 3D scene with the 2D marks over it. */
function viewImage() {
  app.render(); // the WebGL buffer is only readable in the task that drew it
  const out = document.createElement("canvas");
  out.width = canvas.width;
  out.height = canvas.height;
  const ctx = out.getContext("2d");
  ctx.drawImage(canvas, 0, 0);
  ctx.drawImage(overlayCanvas, 0, 0, out.width, out.height);
  return out;
}
/** The run as a configuration: the core's `SimConfig` with its funnels (what `silbot-cli run` takes), and
 *  the settings exactly as the panel has them. */
function runConfig() {
  return { ...JSON.parse(app.config_json()), steps: 5000, dt: 0.05, settings: coreSettings() };
}
let embedDialog = null;
const exporters = {
  png() { viewImage().toBlob((blob) => { if (blob) download("silbot-view.png", blob); }); },
  json() { download("silbot-run.json", new Blob([JSON.stringify(runConfig(), null, 2)], { type: "application/json" })); },
  async link() {
    if (await copyText(caseLink())) toast("Link to this case copied");
    else toast("The browser did not allow copying: the link is in the address bar", true);
  },
  embed() {
    if (!embedDialog) {
      embedDialog = buildEmbedDialog({ query: (speed) => caseQuery(speed), speeds: () => speedOptions(stats.discrete), speed: () => playback.value },
        toast, { frameTitle: "SILBOT simulation" });
      renderIcons($("embed_dialog"));
    }
    embedDialog.open();
  },
};
const exportMenu = $("export_menu");
$("export").addEventListener("click", (e) => { e.stopPropagation(); exportMenu.hidden = !exportMenu.hidden; });
exportMenu.addEventListener("click", (e) => {
  const kind = e.target.closest("[data-export]")?.dataset.export;
  if (!kind || !app) return;
  exportMenu.hidden = true;
  exporters[kind]();
});
document.addEventListener("pointerdown", (e) => { if (!exportMenu.hidden && !e.target.closest("#export_menu, #export")) exportMenu.hidden = true; });

/* ---------------------------------------------------------------- buttons */
$("play").addEventListener("click", () => play());
$("step_event").addEventListener("click", () => step("tick"));
$("step_time").addEventListener("click", () => step("second"));
$("reset").addEventListener("click", reset);
playback.addEventListener("change", () => { try { setPlayback(playback.value); } catch (e) { say(e); } });
$("algorithm").addEventListener("change", (e) => settings.set("preset", e.target.value));
$("hud_holes_row").addEventListener("click", () => { app?.cycle_hole(); syncRun(); });
$("autofill").addEventListener("click", () => { app?.set_autofill(!stats.is_auto_filling); syncRun(); });
$("inject").addEventListener("click", () => { app?.inject(); syncRun(); });
$("toggle_settings").addEventListener("click", () => togglePanel("settings"));
$("close_settings").addEventListener("click", () => togglePanel("settings", false));
$("toggle_view").addEventListener("click", () => togglePanel("view_panel"));
$("close_view").addEventListener("click", () => togglePanel("view_panel", false));
$("toggle_log").addEventListener("click", () => toggleLog());
$("defaults").addEventListener("click", () => { settings.reset(); toast("Default settings"); });
$("zoom_in").addEventListener("click", () => { app?.zoom_by(0.8); updateAddress(); });
$("zoom_out").addEventListener("click", () => { app?.zoom_by(1.25); updateAddress(); });
$("fit").addEventListener("click", () => camera(CAMERAS[cameraIndex]));
$("camera").addEventListener("click", nextCamera);
$("structure").addEventListener("click", cycleStructure);
$("fullscreen").addEventListener("click", toggleFullscreen);
$("remove_funnels").addEventListener("click", () => {
  const n = app.action("remove_funnels");
  toast(n ? `${plural(n, "funnel")} removed: the fill has stopped` : "There is no funnel to remove");
  syncRun(); updateAddress();
});
$("force_solidify").addEventListener("click", () => {
  const n = app.action("force_solidify");
  toast(n ? `${plural(n, "particle")} queued: they solidify bottom-up` : "No particle is left to solidify");
  syncRun();
});
canvas.addEventListener("pointerup", updateAddress);
canvas.addEventListener("wheel", updateAddress, { passive: true });

/* -------------------------------------------------------------- shortcuts */
const shortcuts = createShortcuts({
  overlay: $("shortcuts"),
  button: $("help"),
  // Embedded in an article, only Space is the simulator's: every other key belongs to the page around it.
  guard: (e) => link.embed && e.key !== " ",
  rows: [
    { label: "Play / pause", keys: [{ key: " ", run: () => play() }] },
    { label: "Step one tick (one round of a discrete scheduler)", keys: [{ key: "ArrowRight", shift: false, run: () => step("tick") }] },
    { label: "Step one second", keys: [{ key: "ArrowRight", shift: true, run: () => step("second") }] },
    { label: "Reset", keys: [{ key: "r", run: reset }] },
    { label: "Slower / faster", keys: [{ key: "[", run: () => stepSpeed(-1) }, { key: "]", run: () => stepSpeed(1) }] },
    { label: "Auto-fill on or off", keys: [{ key: "a", run: () => $("autofill").click() }] },
    { label: "Inject one particle per funnel", keys: [{ key: "i", run: () => $("inject").click() }] },
    { label: "Settings", keys: [{ key: "s", run: () => togglePanel("settings") }] },
    { label: "View options", keys: [{ key: "o", run: () => togglePanel("view_panel") }] },
    { label: "Event log", keys: [{ key: "l", run: () => toggleLog() }] },
    { label: "Camera: corner, top, front, side", keys: CAMERAS.map((name, i) => ({ key: String(i + 1), run: () => camera(name) })) },
    { label: "Next camera", keys: [{ key: "c", run: nextCamera }] },
    { label: "Fit the block in view", keys: [{ key: "f", shift: false, run: () => camera(CAMERAS[cameraIndex]) }] },
    { label: "Zoom in / out", keys: [{ key: "+", run: () => $("zoom_in").click() }, { key: "=", run: () => $("zoom_in").click(), hidden: true }, { key: "-", run: () => $("zoom_out").click() }] },
    { label: "Structure: whole, walls, X-ray, particles", keys: [{ key: "v", run: cycleStructure }] },
    { label: "Full screen", keys: [{ key: "f", shift: true, run: toggleFullscreen }] },
    { label: "Clean view", keys: [{ key: "h", run: () => { toggleClean(); layout(); } }] },
    { label: "Theme", keys: [{ key: "t", run: () => theme.cycle() }] },
    { label: "This list", keys: [{ key: "?", run: () => shortcuts.open(!shortcuts.isOpen) }] },
    { label: "Close, or clear the selection", keys: [{ key: "Escape", always: true, run: () => {
      if (!exportMenu.hidden) exportMenu.hidden = true;
      else if (app && app.selected() >= 0) app.select(-1);
    } }] },
    { label: "Orbit", show: "Drag" },
    { label: "Pan", show: "Right-drag" },
    { label: "Zoom", show: "Scroll" },
    { label: "Inspect a particle · place or remove a funnel on a rim node", show: "Click" },
  ],
});

/* ----------------------------------------------------------- host control */
const hostState = () => (stats ? {
  state, time: stats.time, fill: stats.fill, active: stats.active_agents, solidified: stats.solidified_count,
  open: stats.remaining_cavity, funnels: stats.funnels, speed: playback.value, settings: coreSettings(),
} : { state });
const known = new Set(schema.SETTINGS.filter((s) => s.kind !== "fixed").map((s) => s.key));
function hostSet({ key, value, settings: many, algorithm, speed }) {
  const entries = { ...(many ?? {}) };
  if (key !== undefined) entries[key] = value;
  if (algorithm !== undefined) entries.preset = algorithm;
  const resolved = Object.fromEntries(Object.entries(entries).map(([k, v]) => [LINK_ALIASES[k] ?? k, v]));
  for (const k of Object.keys(resolved)) if (!known.has(k)) throw new Error(`unknown setting ${k}`);
  // In the schema's order, as a link's settings are.
  const ordered = Object.fromEntries(schema.SETTINGS.filter((s) => s.key in resolved).map((s) => [s.key, resolved[s.key]]));
  if (Object.keys(ordered).length) settings.apply(ordered);
  if (speed !== undefined) setPlayback(String(speed) === "max" ? "Infinity" : String(speed));
}
const host = hostMessages({
  sim: "silbot",
  origin: link.origin,
  state: hostState,
  methods: {
    play: () => play(true),
    pause: () => play(false),
    step: ({ unit, count } = {}) => step(unit, count),
    reset,
    set: hostSet,
  },
});

/* ------------------------------------------------------------- frame loop */
const EV = { selection: 1, logs: 2, hover: 4, caption: 8, run: 16, ended: 32 };
let hudAt = 0;
let overlayCount = 0;
function frame(ts) {
  const events = app.frame(ts);
  if (events & (EV.run | EV.ended)) { syncRun(); host.update(events & EV.ended ? "end" : "update"); }
  if (events & EV.ended) onEnded();
  if (events & EV.logs) appendLogs();
  if (events & EV.hover) syncHover();
  if (events & EV.caption) syncCaption();
  if (ts - hudAt > 120) {
    hudAt = ts;
    stats = JSON.parse(app.stats_json());
    state = stats.state;
    drawHud();
    drawLegend();
    syncSelection();
  } else if (events & EV.selection) syncSelection();
  // The 2D marks are projected by the engine every frame, so they follow the camera exactly.
  const list = app.overlay();
  if (list.length || overlayCount) {
    const ctx = fitCanvas(overlayCanvas, innerWidth, innerHeight);
    overlayCount = drawOverlay(ctx, innerWidth, innerHeight, list, marks);
  }
  drawCube();
  requestAnimationFrame(frame);
}
function onEnded() {
  // What ended the run, from the engine: "cavity filled" only when no cavity cell is left.
  const now = JSON.parse(app.stats_json());
  const left = now.remaining_cavity;
  toast(now.end_reason === "cavity_filled"
    ? "The cavity is filled: the run has ended"
    : `The run has ended with ${plural(left, "cavity cell")} still empty: every funnel is blocked and every particle is trapped`);
  if (link.loop) setTimeout(() => { reset(); play(true); }, 1500);
}

/* ------------------------------------------------------------------ start */
async function start() {
  const pkg = new URL("./pkg/", import.meta.url);
  // The package is loaded with its build id, so new page code never meets a cached old binary.
  // index.html (scripts/preload.mjs) asked for the current id at once and preloads the package under
  // the id it was written for; the answer wins, so a stale cached page cannot pair new glue with an
  // old cached core. build.json is the fallback for a page without the block.
  const tagged = (await globalThis.wasmBuild) ?? document.querySelector('meta[name="wasm-build"]')?.content;
  const { id } = tagged ? { id: tagged }
    : await fetch(new URL("build.json", pkg), { cache: "no-store" }).then((r) => (r.ok ? r.json() : {})).catch(() => ({}));
  const suffix = id ? `?v=${encodeURIComponent(id)}` : "";
  wasm = await import(new URL(`silbot_wasm.js${suffix}`, pkg));
  await wasm.default({ module_or_path: new URL(`silbot_wasm_bg.wasm${suffix}`, pkg) });
  handle.buildId = id ?? null;

  app = wasm.start_app(canvas, settings.values.seed);
  handle.app = app;
  // The reader's own theme, unless the link asks for one (which is shown, not stored).
  theme.apply(link.theme ?? theme.current, false);
  applyPalette(false);
  app.set_embed(link.embed);
  app.apply_settings(JSON.stringify(coreSettings()));
  baseFunnels = app.funnels_json();
  onView(null, view.values);

  // What a link carries beside the settings: the funnels and the camera.
  const funnels = link.params.get("funnels");
  if (funnels !== null) {
    const list = funnels === "none" ? [] : funnels.split(";").map((f) => f.split(".").map(Number)).filter((f) => f.length === 3 && f.every(Number.isInteger));
    app.set_funnels(JSON.stringify(list));
  }
  if (narrow() || link.embed) $("settings").hidden = true;
  $("toggle_settings").setAttribute("aria-pressed", String(!$("settings").hidden));
  syncRun();
  layout();
  // The block, fitted to what the panels leave free; a link's own camera replaces it.
  app.camera_preset("iso");
  baseCamera = [...app.camera()].map(round3);
  const cam = link.params.get("cam")?.split(",").map(Number);
  if (cam?.length === 6 && cam.every(Number.isFinite)) app.set_camera(new Float32Array(cam));
  const resized = new ResizeObserver(layout);
  for (const id of ["toolbar", "hud", "legend", "turn_caption", "log_panel"]) resized.observe($(id));
  addEventListener("resize", layout);

  requestAnimationFrame((ts) => {
    frame(ts);
    $("loading").hidden = true;
    state = stats.state;
    resolveReady();
    host.ready();
    if (link.embed && link.autoplay) whenFirstSeen(() => play(true));
  });
}

/* ------------------------------------------------------------ test handle */
// The page checks (scripts/*-check.mjs) read the page through this and nothing else.
const handle = window.silbot = {
  ready,
  get state() { return state; },
  get error() { return failure; },
  settings,
  view,
  renderer: {
    /** The scene's palette as the engine holds it: `#rrggbb` per slot. */
    palette: () => JSON.parse(app.palette_json()),
    /** The tokens the palette is read from, by slot, as they compute now. */
    tokens: () => { const t = readPalette(); return PALETTE.map(([name, token]) => ({ name, token, value: t[name] })); },
    readTheme: () => applyPalette(false),
    frame: () => app.render(),
    get options() { return view.values; },
    get selected() { return app.selected(); },
    overlay: () => [...app.overlay()],
    get overlayCount() { return overlayCount; },
  },
  get stats() { return stats; },
  caseLink,
  /** The embed window once it has been opened: { open, close, code, src }. */
  get embedDialog() { return embedDialog; },
  host,
  theme,
  link,
  /** Selects the i-th active particle (creation order); a negative index clears the selection. */
  select(i) {
    const ids = app.agent_ids();
    app.select(i >= 0 && i < ids.length ? ids[i] : -1);
    lastInspect = "";
    syncSelection();
    return app.selected();
  },
  inspect: () => JSON.parse(app.inspect_json()),
  caption: () => JSON.parse(app.caption_json()),
  play, step, reset, setPlayback,
  runConfig,
  viewImage: () => viewImage().toDataURL("image/png"),
  /** Runs a configuration through the same core, headless (the function behind `silbot-cli run`). */
  runHeadless: (config) => JSON.parse(wasm.run_headless_json(JSON.stringify(config))),
  app: null,
  buildId: null,
};

start().catch((e) => {
  failure = String(e?.message ?? e);
  state = "error";
  console.error(e);
  const noGl = /webgl/i.test(failure);
  $("loading").hidden = false;
  $("loading").querySelector(".spinner").hidden = true;
  $("loading_text").textContent = noGl
    ? "This browser has no WebGL2, which the 3D view needs. Try a current Chrome, Firefox or Safari."
    : `The simulator could not start: ${failure}`;
  rejectReady(new Error(failure));
});
