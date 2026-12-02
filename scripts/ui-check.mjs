// End-to-end check of the simulator page in headless Chrome: the shell, the settings, the theme, every
// toolbar button and shortcut, selection and the inspector, the turn's four beats, the marks of the
// programmable-matter axes, the exports, and light and dark screenshots at 1440×900 and 375×812.
//
//   node scripts/ui-check.mjs [screenshot-dir]
//
// Exits 1 if any check fails (see scripts/lib/browser.mjs for requirements). The page is read through
// its test handle, window.silbot, and nothing else.
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openBrowser } from "./lib/browser.mjs";

const OUT = process.argv[2] ?? join(tmpdir(), "silbot-ui");
const { send, js, sleep, shot, key, clickAt, click, until, check, finish, consoleErrors, openSim } = await openBrowser(OUT);
await send("Page.enable");
await send("Runtime.enable");
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "light" }] });

/* ------------------------------------------------------------------ helpers */
const stats = () => js("JSON.parse(silbot.app.stats_json())");
/** Waits for `n` animation frames, so what was asked for is on screen. */
const frames = (n = 3) => js(`new Promise((done) => { let n = ${n}; const f = () => (--n < 0 ? done(true) : requestAnimationFrame(f)); requestAnimationFrame(f); })`);
/** The 2D marks on screen, counted by "kind:style" (and "kind:style:dashed" for lines). */
const marks = async () => {
  await frames(2);
  const o = await js("silbot.renderer.overlay()");
  const count = {};
  for (let i = 0; i < o.length; i += 9) {
    const k = `${o[i]}:${o[i + 5]}`;
    count[k] = (count[k] ?? 0) + 1;
    if (o[i] === 2) { const d = `${k}:${o[i + 6] ? "dashed" : "solid"}`; count[d] = (count[d] ?? 0) + 1; }
  }
  return count;
};
const shown = (id) => js(`(() => { const e = document.getElementById(${JSON.stringify(id)}); return !!e && !e.hidden && getComputedStyle(e).display !== "none"; })()`);
const text = (id) => js(`document.getElementById(${JSON.stringify(id)}).innerText`);
const camera = () => js("[...silbot.app.camera()]");
const differs = (a, b, eps = 1e-3) => a.some((v, i) => Math.abs(v - b[i]) > eps);
const near = (a, b, eps = 1e-6) => Math.abs(a - b) <= eps;
/** The scene's palette beside the tokens it must hold: the names of the slots that differ. */
const paletteDiff = () => js(`(() => { const probe = document.createElement("canvas").getContext("2d");
  const hex = (v) => { probe.fillStyle = "black"; probe.fillStyle = v; probe.fillRect(0, 0, 1, 1); const d = probe.getImageData(0, 0, 1, 1).data; return [d[0], d[1], d[2]]; };
  const scene = silbot.renderer.palette();
  const wrong = silbot.renderer.tokens().filter((t, i) => { const a = hex(t.value), b = hex(scene[i]); return a.some((v, k) => Math.abs(v - b[k]) > 1); }).map((t) => t.name);
  return { wrong, canvas: scene[0], bg: hex(getComputedStyle(document.documentElement).getPropertyValue("--canvas").trim()) }; })()`);
/** The exported picture: its size, its top-left pixel and how much of it is not background. */
const picture = () => js(`(async () => { const img = new Image(); img.src = silbot.viewImage(); await img.decode();
  const c = document.createElement("canvas"); c.width = img.width; c.height = img.height;
  const g = c.getContext("2d", { willReadFrequently: true }); g.drawImage(img, 0, 0);
  const d = g.getImageData(0, 0, c.width, c.height).data, bg = [d[0], d[1], d[2]]; let other = 0, n = 0;
  for (let i = 0; i < d.length; i += 4 * 17) { n++; if (Math.abs(d[i] - bg[0]) + Math.abs(d[i + 1] - bg[1]) + Math.abs(d[i + 2] - bg[2]) > 24) other++; }
  const cv = document.getElementById("canvas");
  return { w: img.width, h: img.height, canvasW: cv.width, canvasH: cv.height, corner: bg, share: other / n, png: img.src.startsWith("data:image/png") }; })()`);
const press = {
  space: () => key(" ", "Space", 32),
  right: (shift = false) => key("ArrowRight", "ArrowRight", 39, shift),
  esc: () => key("Escape", "Escape", 27),
  char: (c, shift = false) => key(c, /[a-z]/i.test(c) ? `Key${c.toUpperCase()}` : /\d/.test(c) ? `Digit${c}` : "", c.toUpperCase().charCodeAt(0), shift),
};
const setSelect = (id, value) => js(`(() => { const e = document.getElementById(${JSON.stringify(id)}); e.value = ${JSON.stringify(value)}; e.dispatchEvent(new Event("change", { bubbles: true })); return e.value; })()`);
/** Plays until `cond(stats)` holds (at most `ms`), then pauses. */
async function playUntil(cond, ms = 15000) {
  await js("silbot.play(true)");
  const ok = await until(`(() => { const s = JSON.parse(silbot.app.stats_json()); return ${cond}; })()`, ms);
  await js("silbot.play(false)");
  return ok;
}

/* -------------------------------------------------------------------- start */
if (!(await openSim(""))) await finish();
await js("localStorage.clear()");
if (!(await openSim(""))) await finish();

check("the page loads to ready", (await js("silbot.state")) === "ready" && !(await shown("loading")), await js("silbot.state"));
check("the status says what to do next", /Ready/.test(await text("hud_status")), await text("hud_status"));
const SHELL = ["stage", "canvas", "overlay2d", "toolbar", "settings", "view_panel", "hud", "inspector", "legend", "view_cube", "tools", "turn_caption", "log_panel", "export_menu", "tip", "toast", "shortcuts"];
const missing = await js(`${JSON.stringify(SHELL)}.filter((id) => !document.getElementById(id))`);
check("the shell has the kit's elements", missing.length === 0, missing.join(", "));
const transport = await js(`[...document.querySelectorAll("#toolbar > *")].map((e) => e.id).filter((id) => ["play", "step_event", "step_time", "reset", "playback"].includes(id))`);
check("one transport in the toolbar: play, step, step a second, reset, speed", transport.join(" ") === "play step_event step_time reset playback", transport.join(" "));
const icons = await js(`(() => { const empty = [...document.querySelectorAll("[data-icon]")].filter((e) => !e.querySelector("svg")).map((e) => e.dataset.icon);
  const bare = [...document.querySelectorAll("#toolbar .btn, #tools .btn, #export_menu .btn")].filter((b) => !b.querySelector("svg")).map((b) => b.id || b.textContent.trim());
  const glyphs = (document.body.innerText.match(/\\p{Extended_Pictographic}/gu) ?? []).join("");
  return { empty, bare, glyphs }; })()`);
check("every icon is a drawn SVG: no empty icon, no glyph or emoji", icons.empty.length === 0 && icons.bare.length === 0 && icons.glyphs === "", JSON.stringify(icons));
check("settings are open and the view options closed on a wide screen", (await shown("settings")) && !(await shown("view_panel")));

/* ----------------------------------------------------------------- settings */
const panel = await js(`(() => ({
  tabs: [...document.querySelectorAll("#settings_body .tab")].map((t) => t.textContent.trim()),
  groups: [...document.querySelectorAll("#settings_body details.group")].map((g) => g.dataset.group),
  fixed: document.querySelector('#settings_body [data-group="faults"] .fixed-value')?.textContent,
  controls: silbot.settings.fields ? Object.keys(silbot.settings.values).filter((k) => !document.getElementById("set-" + k)) : ["no fields"],
  view: [...document.querySelectorAll("#view_body details.group")].map((g) => g.dataset.group),
  funnelTools: !!document.querySelector("#funnel_tools #remove_funnels") && !!document.querySelector("#funnel_tools #force_solidify"),
}))()`);
check("settings tabs: Setup, Model, Timing", panel.tabs.join(" ") === "Setup Model Timing", panel.tabs.join(" "));
check("settings groups are the assumption axes, in order", panel.groups.join(" ") === "start topology movement frames visibility memory faults scheduler", panel.groups.join(" "));
check("an axis the core does not model says so", panel.fixed === "Not modelled here", String(panel.fixed));
check("every setting has its control (set-<key>)", panel.controls.length === 0, panel.controls.join(", "));
check("the view panel has its own groups: structure, cutaway, marks", panel.view.join(" ") === "structure cutaway marks", panel.view.join(" "));
check("the funnel and force-solidify controls are in the start group", panel.funnelTools);

await js("silbot.settings.set('seed', 7)");
let s = await stats();
check("a change before the run starts builds the new run at once", !s.dirty && !(await shown("dirty")) && (await js("silbot.runConfig().seed")) === 7);
await js("silbot.settings.set('memory', 'constant_bits')");
await js("silbot.settings.set('communication', 'circuits')");
const subs = await js(`["memory_bits", "circuit_pins_per_edge", "pin_policy"].map((k) => { const f = document.querySelector('#settings_body .field[data-key="' + k + '"]'); return !!f && !f.hidden && getComputedStyle(f).display !== "none"; })`);
const cfgBits = await js("silbot.runConfig().memory");
check("sub-options appear with their parent (memory bits, circuit pins)", subs.every(Boolean) && JSON.stringify(cfgBits) === '{"constant_bits":4}', `${subs} ${JSON.stringify(cfgBits)}`);
await setSelect("algorithm", "multi");
s = await stats();
check("the scenario menu loads a scenario with its funnels", s.preset === "multi" && s.funnels === 3 && (await js("document.getElementById('set-preset').value")) === "multi", `${s.preset}, ${s.funnels} funnels`);
await click("#defaults");
s = await stats();
const back = await js("(() => { const v = silbot.settings.values; return [v.preset, v.seed, v.memory, v.communication].join(' '); })()");
check("Defaults restores every setting", back === "default 42 standard implicit" && s.preset === "default" && s.funnels === 0, back);

/* -------------------------------------------------------------------- theme */
const themes = [];
for (let i = 0; i < 3; i++) {
  await click("#theme");
  await sleep(420); // the scene cross-fades in 250 ms
  const p = await paletteDiff();
  const pic = await picture();
  themes.push({ stored: await js("localStorage.getItem('silbot-theme')"), attr: await js("document.documentElement.dataset.theme ?? ''"), ...p, corner: pic.corner });
}
check("the theme button cycles system, light, dark under silbot-theme", themes.map((t) => t.stored).join(" ") === "light dark system" && themes.map((t) => t.attr).join("|") === "light|dark|", themes.map((t) => `${t.stored}/${t.attr}`).join(" "));
check("the 3D scene's palette is the tokens in each theme", themes.every((t) => t.wrong.length === 0), themes.map((t) => t.wrong.join(",")).join(" | "));
check("the scene is redrawn in the theme's colours (the canvas pixel is the canvas token)", themes.every((t) => t.corner.every((v, k) => Math.abs(v - t.bg[k]) <= 3)) && themes[0].canvas !== themes[1].canvas,
  themes.map((t) => `${t.canvas} drawn ${t.corner}`).join(" · "));
await press.char("t");
check("T cycles the theme too", (await js("localStorage.getItem('silbot-theme')")) === "light");
await js("silbot.theme.apply('system')");

/* ---------------------------------------------------- transport and shortcuts */
await press.space();
s = await stats();
check("Space plays: the default funnel is placed and the fill starts", s.playing && s.state === "running" && s.funnels === 1 && s.is_auto_filling && (await js("document.getElementById('play').getAttribute('aria-label')")) === "Pause", JSON.stringify({ playing: s.playing, funnels: s.funnels }));
await until("JSON.parse(silbot.app.stats_json()).active_agents >= 2", 10000);
await press.space();
s = await stats();
check("Space pauses", !s.playing && s.state === "paused" && s.active_agents >= 2, `${s.state}, ${s.active_agents} particles`);
let t0 = s.time;
await press.right();
s = await stats();
check("→ steps one tick (0.05 s)", near(s.time, t0 + 0.05), `${t0} → ${s.time}`);
t0 = s.time;
await press.right(true);
s = await stats();
check("Shift + → steps one second (20 ticks)", near(s.time, t0 + 1), `${t0} → ${s.time}`);
t0 = s.time;
await click("#step_event");
await click("#step_time");
s = await stats();
check("the step buttons do the same", near(s.time, t0 + 1.05), `${t0} → ${s.time}`);
const speed0 = await js("document.getElementById('playback').selectedIndex");
await key("]", "BracketRight", 221);
const speed1 = await js("document.getElementById('playback').selectedIndex");
await key("[", "BracketLeft", 219);
const speed2 = await js("document.getElementById('playback').selectedIndex");
check("] and [ change the speed", speed1 === speed0 + 1 && speed2 === speed0, `${speed0} ${speed1} ${speed2}`);
await setSelect("playback", "10");
check("the speed menu sets the engine's speed", (await stats()).playback === 10, String((await stats()).playback));
await setSelect("playback", "1");
await press.char("a");
s = await stats();
check("A turns auto-fill off", !s.is_auto_filling && (await js("document.getElementById('autofill').getAttribute('aria-pressed')")) === "false");
await click("#autofill");
check("the auto-fill button turns it on again", (await stats()).is_auto_filling);
await press.char("r");
s = await stats();
check("R resets the run and keeps the funnel", s.time === 0 && s.active_agents === 0 && s.funnels === 1 && s.state === "ready", JSON.stringify({ time: s.time, active: s.active_agents, funnels: s.funnels, state: s.state }));
// By hand: the mouth is free, so one particle enters.
await press.char("a");
await press.char("i");
s = await stats();
check("I injects one particle per funnel", s.active_agents === 1 && s.time === 0, `${s.active_agents} particle at ${s.time} s`);
await click("#inject");
s = await stats();
check("the inject button injects again: the line is pushed on, and the next particle enters when the mouth is free", s.active_agents >= 1 && s.active_agents <= 2 && s.moving >= 1, `${s.active_agents} particles, ${s.moving} moving`);
await press.char("a");

await press.char("s");
const hid = !(await shown("settings"));
await press.char("s");
check("S closes and opens the settings", hid && (await shown("settings")));
await press.char("o");
const viewOpen = (await shown("view_panel")) && !(await shown("settings"));
await press.char("o");
check("O opens the view options in the settings' place, and closes them", viewOpen && !(await shown("view_panel")));
await click("#toggle_settings");
check("the settings button brings the settings back", (await shown("settings")) && (await js("document.getElementById('toggle_settings').getAttribute('aria-pressed')")) === "true");
await press.char("l");
const logOpen = await shown("log_panel");
await press.char("l");
check("L opens and closes the event log", logOpen && !(await shown("log_panel")));
await click("#toggle_log");
check("the log button opens it, with the run's lines", (await shown("log_panel")) && (await js("document.getElementById('log_list').children.length")) > 0);
await click("#toggle_log");

const cams = [];
for (const c of ["1", "2", "3", "4"]) { await press.char(c); cams.push(await camera()); }
check("1–4 pick four different cameras", differs(cams[0], cams[1]) && differs(cams[1], cams[2]) && differs(cams[2], cams[3]) && differs(cams[3], cams[0]));
await press.char("c");
check("C goes to the next camera (back to the corner view)", !differs(await camera(), cams[0]));
await key("+", "Equal", 187, true);
const zoomed = await camera();
await key("-", "Minus", 189);
await key("-", "Minus", 189);
const far = await camera();
check("+ and − zoom", zoomed[2] < cams[0][2] && far[2] > zoomed[2], `${cams[0][2].toFixed(1)} → ${zoomed[2].toFixed(1)} → ${far[2].toFixed(1)}`);
await press.char("f");
check("F fits the block again", !differs(await camera(), cams[0]));
await click("#zoom_in");
const z1 = await camera();
await click("#zoom_out");
await click("#camera");
const c2 = await camera();
await click("#fit");
check("the view tools zoom, change camera and fit", z1[2] < cams[0][2] && !differs(c2, cams[1]) && !differs(await camera(), cams[1]));
await press.char("1");
await press.char("v");
const structure = await js("silbot.view.values.structure");
await click("#structure");
const structure2 = await js("silbot.view.values.structure");
check("V and the structure button cycle how much of the block is drawn", structure === "shell" && structure2 === "xray" && (await stats()).view_mode === "xray", `${structure}, ${structure2}`);
await js("silbot.view.set('structure', 'full')");
// The view cube: a click on a face looks from there.
const cube = await js("(() => { const r = document.getElementById('view_cube_canvas').getBoundingClientRect(); return [r.left + r.width / 2, r.top + r.height * 0.3, r.width]; })()");
await clickAt(cube[0], cube[1]);
check("the view cube is drawn, and a click on a face turns the camera", cube[2] >= 40 && differs(await camera(), cams[0]));
await press.char("1");

await press.char("h");
const clean = await js("document.body.classList.contains('clean')") && !(await shown("settings")) && !(await shown("hud"));
await press.char("h");
check("H hides the panels (clean view) and brings them back", clean && !(await js("document.body.classList.contains('clean')")) && (await shown("hud")));
await key("?", "Slash", 191, true);
const help = await js(`(() => { const o = document.getElementById("shortcuts"); return { open: !o.hidden, rows: o.querySelectorAll(".combo").length, keys: [...o.querySelectorAll("kbd")].map((k) => k.textContent) }; })()`);
await press.esc();
check("? lists the shortcuts from the one key table; Esc closes it", help.open && help.rows >= 22 && ["Space", "R", "S", "O", "L", "T", "H", "?"].every((k) => help.keys.includes(k)) && !(await shown("shortcuts")), `${help.rows} rows: ${help.keys.join(" ")}`);
await click("#help");
const helpByButton = await shown("shortcuts");
await press.esc();
check("the help button opens the same list", helpByButton);
await click("#export");
const menu = await js(`(() => { const m = document.getElementById("export_menu"); return { open: !m.hidden, items: [...m.querySelectorAll("[data-export]")].map((b) => b.dataset.export) }; })()`);
await press.esc();
check("the export button opens its menu; Esc closes it", menu.open && menu.items.join(" ") === "png json link embed" && !(await shown("export_menu")), menu.items.join(" "));

/* ------------------------------------------------------- Reset to apply */
await playUntil("s.active_agents >= 3");
await setSelect("set-orientation", "none");
s = await stats();
const stale = await js("silbot.runConfig().orientation");
check("a model change during a run shows Reset to apply, and the run keeps its model", s.dirty && (await shown("dirty")) && /Reset to apply/.test(await text("dirty")) && stale === "full" && s.active_agents >= 3, `dirty ${s.dirty}, run has ${stale}`);
await js("silbot.settings.set('spawn_interval', 0.5)");
check("a live setting (injection interval) applies at once", (await js("silbot.runConfig().spawn_interval")) === 0.5);
await click("#reset");
s = await stats();
check("Reset builds the run with the new model", !s.dirty && !(await shown("dirty")) && (await js("silbot.runConfig().orientation")) === "none" && s.time === 0);

/* ------------------------------------------------- selection and inspector */
await js("silbot.view.set('structure', 'agents')");
await playUntil("s.active_agents >= 4");
const ids = await js("[...silbot.app.agent_ids()]");
const at = await js(`[...silbot.app.agent_screen(${ids.at(-1)})]`);
await send("Input.dispatchMouseEvent", { type: "mouseMoved", x: at[0], y: at[1] });
await frames(3);
const tipText = (await shown("tip")) ? await text("tip") : "";
check("hovering a particle names it", /Particle \d+/.test(tipText), tipText);
await clickAt(at[0], at[1]);
await frames(3);
const sel = await js("silbot.renderer.selected");
const insp = await js(`(() => { const card = document.getElementById("inspector");
  const groups = [...card.querySelectorAll(".insp-group")].map((g) => ({ key: g.dataset.group, rows: g.querySelectorAll("dt").length, text: g.innerText.trim().length }));
  const inset = card.querySelector(".insp-inset"); const d = inset.getContext("2d").getImageData(0, 0, inset.width, inset.height).data; let ink = 0;
  for (let i = 3; i < d.length; i += 4) if (d[i] > 0) ink++;
  return { open: !card.hidden, title: card.querySelector("[data-field=title]").textContent, groups, ink, why: card.querySelector("[data-field=why]").textContent.length }; })()`);
check("a click on a particle selects it", sel >= 0 && ids.includes(sel), `particle ${sel}`);
check("the inspector shows its six groups, filled", insp.open && insp.title === `Particle ${sel}` && insp.groups.map((g) => g.key).join(" ") === "identity position view memory next why"
  && insp.groups.every((g) => g.text > 0) && insp.groups.slice(0, 5).every((g) => g.rows >= 1) && insp.why > 10, JSON.stringify(insp.groups.map((g) => [g.key, g.rows])));
check("the local view is drawn, in the particle's own frame", insp.ink > 200, `${insp.ink} drawn pixels`);
let m = await marks();
s = await stats();
check("the selection has its ring, its frame's three arms with port numbers, and its 12-cell view in the scene", m["1:0"] === 1 && m["2:5"] >= 3 && m["3:6"] === 3 && s.scene.local_view >= 1 && s.scene.local_view <= 12, JSON.stringify({ ...m, scene: s.scene }));
const one = await js("silbot.inspect()");
check("the inspector's data: 12 neighbour cells, a frame, a next move and a reason", one.neighbors.length === 12 && [1, -1].includes(one.frame.chirality) && typeof one.next === "string" && typeof one.why === "string", JSON.stringify({ next: one.next, frame: one.frame }));
await js("silbot.view.set('local_view', false)");
await frames(2);
check("the local view can be switched off", (await stats()).scene.local_view === 0);
await js("silbot.view.set('local_view', true)");
await press.esc();
await frames(2);
check("Esc clears the selection and closes the inspector", (await js("silbot.renderer.selected")) === -1 && !(await shown("inspector")));
const first = await js("silbot.select(0)");
check("select(i) picks the i-th particle; select(-1) clears", first === ids[0] && (await shown("inspector")) && (await js("silbot.select(-1)")) === -1 && !(await shown("inspector")));
m = await marks();
check("with nothing in common, every particle in sight carries its own dashed frame", m["2:5:dashed"] >= 3 && m["2:5:dashed"] % 3 === 0 && !m["2:5:solid"], JSON.stringify(m));
check("particles are numbered", m["3:5"] >= 1, JSON.stringify(m));
await js("silbot.view.set('gizmos', false); silbot.view.set('labels', false)");
m = await marks();
check("gizmos and numbers can be switched off", !m["2:5"] && !m["3:5"], JSON.stringify(m));
await js("silbot.view.set('gizmos', true); silbot.view.set('labels', true)");
await js("silbot.view.set('color_by', 'channel')");
check("colour by channel: the legend says so", /Channel/.test(await text("legend")), await text("legend"));
await js("silbot.view.set('color_by', 'state'); silbot.view.set('structure', 'full')");

// Funnels: a click on a rim node places one, a click on a funnel's node removes it.
await js("silbot.settings.reset()");
const rim = await js("[...silbot.app.find_clickable_top_node_screen()]");
await clickAt(rim[0], rim[1]);
s = await stats();
const placed = s.funnels;
await clickAt(rim[0], rim[1]);
s = await stats();
check("a click on a rim node places a funnel, a second click removes it", rim.length === 2 && placed === 1 && s.funnels === 0, `${placed} then ${s.funnels}`);
await clickAt(rim[0], rim[1]);
await playUntil("s.active_agents >= 3");
await click("#force_solidify");
await js("silbot.step('second', 4)");
s = await stats();
check("Force solidify turns the particles into wall", s.solidified_count >= 3, `${s.solidified_count} solidified`);
await click("#remove_funnels");
s = await stats();
check("Remove funnels removes them and stops the fill", s.funnels === 0 && !s.is_auto_filling && (await js("document.getElementById('autofill').disabled")));

/* ----------------------------------------------------------- the four beats */
await js("silbot.settings.apply({ preset: 'multi', scheduler: 'sequential' })");
s = await stats();
const speeds = await js(`(() => { const p = document.getElementById("playback"); return { value: p.value, group: p.querySelector("optgroup")?.label, turn: [...p.querySelectorAll("optgroup option")].map((o) => o.value) }; })()`);
check("a discrete scheduler offers a turn at a time", s.discrete && speeds.group === "Per turn" && speeds.value === "turn:1" && speeds.turn.length === 3 && (await shown("hud_rounds_row")), JSON.stringify(speeds));
await click("#inject");
await js("silbot.step('tick')");
const turn = await js(`new Promise((done) => { const seen = [], kinds = new Set(); let head = "", texts = [], chips = 0; const t0 = performance.now();
  const f = () => { const c = silbot.caption();
    if (c) { if (seen.at(-1) !== c.beat) seen.push(c.beat); head = c.head; texts = c.beats;
      const o = silbot.renderer.overlay(); for (let i = 0; i < o.length; i += 9) kinds.add(o[i] + ":" + o[i + 5]);
      chips = Math.max(chips, document.querySelectorAll("#turn_caption .cap-beats span").length); }
    if (performance.now() - t0 > 1500) done({ seen, kinds: [...kinds], head, texts, chips, shown: !document.getElementById("turn_caption").hidden }); else requestAnimationFrame(f); };
  f(); })`);
check("one step of a discrete scheduler plays who, look, decide, move", turn.seen.join("") === "0123" && turn.chips === 4 && turn.head.length > 3 && turn.texts.length === 4 && turn.texts.every((t) => t.length > 3), JSON.stringify({ seen: turn.seen, head: turn.head }));
check("the acting particle is ringed during its turn", turn.kinds.includes("1:2"), turn.kinds.join(" "));
await js("silbot.setPlayback('turn:0.25')");
const r0 = (await stats()).telemetry.scheduler_rounds;
await js("silbot.play(true)");
await sleep(2000);
await js("silbot.play(false)");
const r1 = (await stats()).telemetry.scheduler_rounds;
check("played per turn, rounds follow the chosen seconds per turn", r1 - r0 >= 4 && r1 - r0 <= 10, `${r1 - r0} rounds in 2 s at 0.25 s per turn`);
check("the HUD counts rounds and activations", /\d+ · \d+/.test(await text("hud_rounds")), await text("hud_rounds"));
await shot("turn-caption");

/* ------------------------------------------ marks of the matter axes (S8) */
if (await openSim("?shape=hollow_ring&connectivity=may_disconnect")) {
  s = await stats();
  check("a cavity with a hole: the HUD counts it and its rim cells are marked in the scene", s.telemetry.hole_count === 1 && (await shown("hud_holes_row")) && s.telemetry.hole_boundary_count > 0 && s.scene.hole_marks === s.telemetry.hole_boundary_count && /Hole rim/.test(await text("legend")),
    `${s.telemetry.hole_count} hole, ${s.telemetry.hole_boundary_count} rim cells, ${s.scene.hole_marks} marks`);
  await js("silbot.view.set('holes', false)");
  await frames(2);
  check("hole marks can be switched off", (await stats()).scene.hole_marks === 0 && !/Hole rim/.test(await text("legend")));
  await playUntil("s.active_agents >= 4");
  s = await stats();
  check("with a connectivity rule, the HUD counts components and splits", (await shown("hud_components_row")) && s.components >= 1 && /\d+ · \d+/.test(await text("hud_components")), await text("hud_components"));
  await js("silbot.view.set('color_by', 'component')");
  check("colour by component: the legend says so", /Component/.test(await text("legend")), await text("legend"));
  await js("silbot.view.reset()");
}
if (await openSim("?scenario=multi&communication=circuits")) {
  await js("silbot.view.set('structure', 'agents')");
  await js("silbot.play(true); silbot.play(false); silbot.app.advance(400, 0.05)");
  await frames(3);
  s = await stats();
  check("reconfigurable circuits: bonds are drawn as tubes and the HUD counts circuits and beeps", s.circuits > 0 && s.scene.bonds > 0 && (await shown("hud_circuits_row")) && /\d+ · \d+/.test(await text("hud_circuits")), `${s.circuits} circuits, ${s.scene.bonds} tubes, HUD ${await text("hud_circuits")}`);
  await js("silbot.select(0)");
  check("the inspector names the selection's circuits", /Circuits/.test(await text("inspector")));
  await js("silbot.select(-1)");
  await shot("circuits");
  await js("silbot.view.set('circuits', false)");
  await frames(2);
  check("circuit tubes can be switched off", (await stats()).scene.bonds === 0);
  await js("silbot.view.reset()");
}
if (await openSim("?scenario=shaft")) {
  await js("silbot.view.set('structure', 'agents')");
  await js("silbot.play(true); silbot.play(false); silbot.app.advance(3000, 0.05)");
  await until("JSON.parse(silbot.app.stats_json()).trapped > 0", 4000);
  s = await stats();
  m = await marks();
  check("trapped particles are counted, ringed and named in the legend", s.trapped > 0 && m["1:3"] === Math.min(s.trapped, 80) && (await shown("hud_trapped_row")) && /Trapped/.test(await text("legend")), `${s.trapped} trapped, ${m["1:3"]} rings`);
  await shot("trapped");
  await js("silbot.view.set('trapped', false)");
  await until("JSON.parse(silbot.app.stats_json()).trapped === 0", 3000);
  m = await marks();
  check("the trapped marks can be switched off", !m["1:3"], JSON.stringify(m));
  await js("silbot.view.reset()");
}

/* ------------------------------------------------- the fillable cavity, and the S8 pictures */
if (await openSim("?scenario=fill")) {
  await js("silbot.view.set('structure', 'agents')");
  await js("silbot.play(true); silbot.play(false); silbot.app.advance(1868, 0.1)");
  await frames(2);
  s = await stats();
  check("the fillable cavity fills every cell and the run ends with cavity_filled (1868 ticks of 0.1 s)", s.remaining_cavity === 0 && s.end_reason === "cavity_filled" && s.state === "ended", `${s.remaining_cavity} open, ${s.end_reason}, ${s.state}`);
  await js("silbot.view.reset()");
}
if (await openSim("?shape=multi_chamber_holes&scenario=default")) {
  await js("silbot.view.set('structure', 'agents')");
  s = await stats();
  check("hole cycles: two holes are listed, none drawn in full at first", s.holes.length === 2 && s.hole_focus === null, JSON.stringify(s.holes));
  const base = s.scene.hole_marks;
  await js("silbot.app.cycle_hole()");
  await frames(2);
  s = await stats();
  check("hole cycles: one click on the Holes row draws the first hole's rim and cells", s.hole_focus === 0 && s.scene.hole_marks > base, `${s.hole_focus}, ${s.scene.hole_marks} marks from ${base}`);
  await js("silbot.app.cycle_hole(); silbot.app.cycle_hole()");
  await frames(2);
  s = await stats();
  check("hole cycles: the next click shows the second hole, then none", s.hole_focus === null && s.scene.hole_marks === base, `${s.hole_focus}, ${s.scene.hole_marks}`);
  await js("silbot.view.reset()");
}
if (await openSim("?scenario=multi&scheduler=synchronous")) {
  await js("silbot.view.set('structure', 'agents')");
  let conflicts = 0, drawn = 0;
  for (let i = 0; i < 60 && !conflicts; i++) {
    await js("silbot.app.advance(40, 0.05)");
    s = await stats();
    if (s.conflicts) { conflicts = s.conflicts; m = await marks(); drawn = m["2:4"] ?? 0; }
  }
  check("conflicts: a cell several particles wanted is ringed and each contender has a line to it", conflicts > 0 && drawn >= 2, `${conflicts} conflict cells, ${drawn} danger lines`);
  await js("silbot.view.set('conflicts', false)");
  m = await marks();
  check("conflicts: the marks can be switched off", !m["2:4"], JSON.stringify(m));
  await js("silbot.view.reset()");
}
if (await openSim("?scenario=multi&scheduler=weak_async")) {
  await js("silbot.view.set('structure', 'agents')");
  await js("silbot.play(true); silbot.play(false)");
  for (let i = 0; i < 40; i++) {
    await js("silbot.app.advance(20, 0.05)");
    s = await stats();
    if (s.pending_looks > 0) break;
  }
  m = await marks();
  check("pending looks: under weak_async a ring marks each particle that has looked and not yet acted", s.pending_looks > 0 && m["1:2:dashed"] === undefined && (m["1:2"] ?? 0) >= Math.min(s.pending_looks, 80), `${s.pending_looks} pending, ${JSON.stringify(m)}`);
  await js("silbot.view.reset()");
}
if (await openSim("?scenario=multi")) {
  await js("silbot.view.set('structure', 'agents')");
  let seen = null;
  for (let i = 0; i < 80 && !seen; i++) {
    await js("silbot.app.advance(10, 0.05)");
    const found = await js(`(() => { for (let id = 0; id < 60; id++) { silbot.select(id); const d = JSON.parse(silbot.app.inspect_json() ?? "null"); if (d?.pending) return d; } return null; })()`);
    if (found) seen = found;
  }
  await frames(2);
  s = await stats();
  check("capsules: an expanded particle is drawn as a capsule with a ghost on the node it reserves", s.scene.pins_and_capsules >= 2, `${s.scene.pins_and_capsules} capsule parts`);
  check("bond preview: the selection's pending move names the contacts it would break", seen && Array.isArray(seen.pending.breaks), JSON.stringify(seen?.pending));
  await js("silbot.view.set('capsules', false)");
  await frames(2);
  s = await stats();
  check("capsules: can be switched off", s.scene.pins_and_capsules === 0, `${s.scene.pins_and_capsules}`);
  await js("silbot.view.reset()");
}
if (await openSim("?scenario=multi&communication=circuits&pins=2")) {
  await js("silbot.view.set('structure', 'agents')");
  await js("silbot.view.set('capsules', false)");
  await js("silbot.play(true); silbot.play(false); silbot.app.advance(400, 0.05)");
  await js("silbot.select(0)");
  await frames(3);
  s = await stats();
  check("pin dots: the selection shows a dot for each pin of each of its 12 faces", s.scene.pins_and_capsules === 24, `${s.scene.pins_and_capsules}`);
  check("pin dots: the inspector reads the bonded pins", /Pins/.test(await text("inspector")), "");
  await js("silbot.view.set('pins', false)");
  await frames(2);
  s = await stats();
  check("pin dots: can be switched off", s.scene.pins_and_capsules === 0, `${s.scene.pins_and_capsules}`);
  await js("silbot.view.reset()");
}

/* ------------------------------------------------------------------ exports */
if (await openSim("?scenario=dual&seed=7&orientation=chirality")) {
  const cfg = await js("silbot.runConfig()");
  const values = await js("silbot.settings.values");
  const keys = Object.keys(cfg.settings);
  check("the JSON export carries the settings exactly as the panel has them (the schema's readConfig)", keys.length >= 19 && keys.every((k) => JSON.stringify(cfg.settings[k]) === JSON.stringify(values[k])) && !("faults" in cfg.settings)
    && cfg.seed === 7 && cfg.orientation === "chirality" && cfg.preset === "dual" && cfg.funnels.length === 2, `${keys.length} settings, seed ${cfg.seed}, ${cfg.funnels.length} funnels`);
  await js("silbot.app.advance(400, 0.05)");
  s = await stats();
  const run = await js(`(() => { const r = silbot.runHeadless({ ...${JSON.stringify(cfg)}, steps: 400, dt: 0.05 }); return { ok: r.ok, active: r.active_agents, solid: r.solidified_count, open: r.remaining_cavity_cells }; })()`);
  check("the exported configuration, run headless by the same core, gives the run on screen", run.ok && run.active === s.active_agents && run.solid === s.solidified_count && run.open === s.remaining_cavity && s.active_agents > 0,
    `headless ${run.active} active, ${run.solid} solid; page ${s.active_agents} active, ${s.solidified_count} solid`);
  await frames(2);
  const pic = await picture();
  check("the PNG export is the view at the canvas's size, with the scene in it", pic.png && pic.w === pic.canvasW && pic.h === pic.canvasH && pic.share > 0.02, `${pic.w}×${pic.h}, ${(pic.share * 100).toFixed(1)}% drawn`);
  const address = await js("silbot.caseLink()");
  await js("silbot.settings.set('spawn_interval', 0.5)");
  await sleep(400);
  const now = await js("[location.href, silbot.caseLink()]");
  check("the address bar is the link to the case, and follows the settings", /scenario=dual/.test(address) && /seed=7/.test(address) && /orientation=chirality/.test(address) && now[0] === now[1] && /inject=0\.5/.test(now[0]), now[0]);
  await click("#export");
  await click('#export_menu [data-export="link"]');
  check("Copy link answers with a message", await shown("toast"), await text("toast"));
  await click("#export");
  await click('#export_menu [data-export="embed"]');
  const embed = await js(`(() => { const d = document.getElementById("embed_dialog"); return { open: !!d && !d.hidden, code: document.getElementById("embed_code")?.value ?? "" }; })()`);
  check("Embed opens a dialog with the iframe code for this case", embed.open && /<iframe/.test(embed.code) && /embed/.test(embed.code) && /scenario=dual/.test(embed.code), embed.code.slice(0, 160));
  await click("#embed_dialog [data-action=close]");
  await click("#export");
  await click('#export_menu [data-export="json"]');
  await click("#export");
  await click('#export_menu [data-export="png"]');
  await sleep(200);
}

/* -------------------------------------------------------------- screenshots */
for (const [w, h, mobile, scale] of [[1440, 900, false, 1], [375, 812, true, 2]]) {
  for (const theme of ["light", "dark"]) {
    if (!(await openSim(`?scenario=multi&orientation=none&theme=${theme}`, { width: w, height: h, mobile, scale }))) continue;
    await js("silbot.view.set('structure', 'xray')");
    await js("silbot.play(true); silbot.play(false); silbot.app.advance(240, 0.05)");
    if (!mobile) await js("silbot.select(3)"); // on a phone the picture is of the scene
    await sleep(500);
    const p = await paletteDiff();
    const dark = await js("document.documentElement.dataset.resolvedTheme");
    check(`${theme} at ${w}×${h}: page and scene are in the theme`, dark === theme && p.wrong.length === 0, `${dark}, canvas ${p.canvas}`);
    await shot(`${theme}-${w}x${h}`);
    await js("silbot.view.reset()");
  }
}

/* -------------------------------------------------------------- planar page */
// web/planar.html: the paper model (CHLE / LESC on the triangular lattice), adapted from
// sohilthakur11/SILBOT-xx. Read through its own test handle, window.silbot (page "planar").
const main = await js(`fetch("index.html").then((r) => r.text())`);
check("planar: the main page links to it and says the 3D demo does not run CHLE",
  /id="planar_link"[^>]*href="web\/planar\.html"[^>]*does not run CHLE/.test(main));
if (await openSim("web/planar.html?shape=hex3-hole7&seed=3")) {
  const P = (expr) => js(`(() => { const s = window.silbot; return ${expr}; })()`);
  check("planar: the page loads to ready", (await P("s.page")) === "planar" && (await P("s.state")) === "ready" && !(await shown("loading")), await P("s.state"));
  const missingP = await js(`["canvas", "toolbar", "settings", "model_notes", "hud", "inspector", "legend", "tools", "timeline", "replay", "toast", "shortcuts"].filter((id) => !document.getElementById(id))`);
  check("planar: the shell has the kit's elements", missingP.length === 0, missingP.join(", "));
  const iconsP = await js(`[...document.querySelectorAll("[data-icon]")].filter((e) => !e.querySelector("svg")).map((e) => e.dataset.icon)`);
  check("planar: every icon is a drawn SVG", iconsP.length === 0, iconsP.join(", "));
  check("planar: the preset menu is the core's presets", JSON.stringify(await P("s.presets()")) === JSON.stringify(await P("s.schemaPresets()")), JSON.stringify(await P("s.presets()")));
  const notes = await js(`(() => ({ items: document.querySelectorAll("#assumptions li").length, text: document.getElementById("model_notes").textContent, link: document.getElementById("three_d_link").title }))()`);
  check("planar: the paper's assumptions are listed apart from the 3D demo's", notes.items === 6 && /does not run CHLE/.test(notes.text) && /does not run CHLE/.test(notes.link), `${notes.items} items`);
  await click("#model_notes_head");
  check("planar: the model notes unfold", await shown("model_notes_body"));
  await click("#model_notes_head");
  check("planar: the start shape is the preset (30 particles, 7 hole nodes)", (await P("s.stats().particles")) === 30 && (await text("hud_holes")) === "7", await text("hud_holes"));

  // stepping, and the status in words
  await P("s.step(1)");
  let st = await P("s.stats()");
  check("planar: one step is one scheduler event (a Look first)", st.events === 1 && (await P("s.lastEvent().kind")) === "look", JSON.stringify(await P("s.lastEvent()")));
  check("planar: the last event is said in words", /particle \d+ looks/.test(await text("hud_event")), await text("hud_event"));
  check("planar: no round has finished yet", /none finished yet/.test(await text("hud_round")), await text("hud_round"));
  await P("s.stepRound()");
  st = await P("s.stats()");
  check("planar: one round activates every particle once", st.rounds === 1 && (await P("s.lastRound().round")) === 1, `${st.rounds} rounds, ${st.events} events`);
  check("planar: the round is said in words", /^#1: \d+ expanded, \d+ contracted/.test(await text("hud_round")), await text("hud_round"));
  const e0 = st.events;
  await key("ArrowRight", "ArrowRight", 39);
  check("planar: → steps one event", (await P("s.stats().events")) === e0 + 1);

  // the inspector: the 2-hop view
  await P("s.select(0)");
  await frames(2);
  const insp = await P("s.inspect()");
  const inset = await js(`(() => { const c = document.querySelector("#inspector .insp-inset"); const d = c.getContext("2d").getImageData(0, 0, c.width, c.height).data; let n = 0; for (let i = 3; i < d.length; i += 4) if (d[i]) n++; return n; })()`);
  check("planar: the inspector shows the particle's 19-node view", (await shown("inspector")) && insp.cells.length === 19 && /Sees\s*19 nodes/.test(await text("inspector")) && inset > 500, `${insp.cells.length} cells, ${inset} inset pixels`);
  check("planar: the view is drawn in its own frame, the centre at local (0, 0)", insp.cells.filter((c) => c.local[0] === 0 && c.local[1] === 0).length === 1 && insp.cells.every((c) => "CEIO".includes(c.label)));
  const at = await P("s.screenOf(5)");
  await clickAt(at[0], at[1]);
  check("planar: clicking a particle inspects it", (await P("s.selected")) === 5, String(await P("s.selected")));
  await key("Escape", "Escape", 27);
  check("planar: Esc closes the inspector", !(await shown("inspector")) && (await P("s.selected")) === -1);

  // replay: the run is deterministic, so seeking back shows the same configuration
  await P("s.reset()");
  await P("s.step(50)");
  const snap50 = await P("Array.from(s.engine.snapshot())");
  await P("s.step(150)");
  await P("s.seek(50)");
  const again = await P("Array.from(s.engine.snapshot())");
  const bar = await js(`(() => { const r = document.getElementById("replay"); return [Number(r.value), Number(r.max)]; })()`);
  check("planar: replay seeks back to an event and shows the same configuration", JSON.stringify(snap50) === JSON.stringify(again) && bar[0] === 50 && bar[1] === 200, `bar ${bar}`);
  await js(`(() => { const r = document.getElementById("replay"); r.value = "120"; r.dispatchEvent(new Event("input", { bubbles: true })); })()`);
  check("planar: the replay slider moves the run", (await P("s.stats().events")) === 120 && /event 120 \/ 200/.test(await text("replay_label")), await text("replay_label"));

  // to the end, with the verdict
  await P("s.runToEnd()");
  const ended = await until("window.silbot.state === 'ended'", 30000);
  st = await P("s.stats()");
  check("planar: the run ends with a verdict in words", ended && st.finished && (await shown("hud_verdict")) && (await text("hud_verdict")).length > 20, `${st.verdict}: ${ended ? await text("hud_verdict") : "not ended"}`);

  // the sequential scheduler: a Look and its Act are two steps, one right after the other;
  // outcome A of docs/chle.md section 6 (seq, seed 42) names the line-9 fallback at the end
  await P("s.settings.set('sched', 'seq')");
  await P("s.settings.set('seed', 42)");
  let look = null;
  for (let k = 0; k < 200 && !(look && look.kind === "look" && look.decision !== null); k++) {
    await P("s.step(1)");
    look = await P("s.lastEvent()");
  }
  const before = await P("s.stats().events");
  await P("s.step(1)");
  const act = await P("s.lastEvent()");
  check("planar: in seq one step is the Look, the next its Act", look.i === before - 1 && act.i === before && (await P("s.stats().events")) === before + 1 && act.p === look.p && act.kind !== "look", JSON.stringify([look, act]));
  await P("s.runToEnd()");
  await until("window.silbot.state === 'ended'", 30000);
  const verdictA = await text("hud_verdict");
  check("planar: outcome A's verdict names the line-9 fallback (4 times) first, as an implementation outcome", /^Line-9 fallback used 4 times\b/.test(verdictA) && /Outcome of this implementation: settled with 1 hole node left/.test(verdictA) && !/not as Theorem 5\.1 predicts/.test(verdictA), verdictA);

  // settings start a new run, and the address follows them
  await P("s.settings.set('seed', 9)");
  check("planar: a setting starts a new run", (await P("s.stats().events")) === 0 && (await P("s.state")) === "ready");
  check("planar: the address is the link to the case", /seed=9/.test(await js("location.search")) && /shape=hex3-hole7|^\?seed/.test(await js("location.search")), await js("location.search"));
  await P("s.setAlgorithm('lesc')");
  check("planar: the algorithm menu switches to LESC", (await P("s.algorithm")) === "lesc" && /algorithm=lesc/.test(await js("location.search")));

  for (const [w, h, mobile, sc] of [[1440, 900, false, 1], [375, 812, true, 2]]) {
    for (const theme of ["light", "dark"]) {
      if (!(await openSim(`web/planar.html?shape=annulus&seed=4&theme=${theme}`, { width: w, height: h, mobile, scale: sc }))) continue;
      await P("s.step(400)");
      if (!mobile) await P("s.select(7)");
      await frames(2);
      check(`planar ${theme} at ${w}×${h}: the page is in the theme`, (await js("document.documentElement.dataset.resolvedTheme")) === theme);
      await shot(`planar-${theme}-${w}x${h}`);
    }
  }
}

check("no errors in the console", consoleErrors.length === 0, consoleErrors.join(" / "));
await finish();
