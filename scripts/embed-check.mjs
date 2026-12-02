// The simulator set up from its link, and embedded in another page, in headless Chrome:
//  - a link sets the scenario, the settings, the funnels, the camera and the speed; the page does not
//    start by itself, and the links the page makes open the same case;
//  - in an <iframe> with ?embed only the chosen buttons show (play/pause, reset and speed by default), with
//    a link to the full page; it starts playing the first time it is scrolled into view, and only then;
//  - the wheel scrolls the article, not the demo (Ctrl + wheel zooms); only Space works as a key; a click
//    places no funnel;
//  - a theme in the link does not change the reader's own choice;
//  - the page around it can drive it with mm:* messages (web/kit/link-kit.js).
//
//   node scripts/embed-check.mjs [screenshot-dir]   (CHROME=… on Windows)
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openBrowser } from "./lib/browser.mjs";

const OUT = process.argv[2] ?? join(tmpdir(), "silbot-embed");
const { base, send, js, sleep, shot, until, check, finish, consoleErrors, openSim } = await openBrowser(OUT);
await send("Page.enable");
await send("Runtime.enable");
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "light" }] });

async function navigate(url) {
  await send("Page.navigate", { url: "about:blank" });
  await sleep(50);
  await send("Page.navigate", { url });
}
/** An empty page of the test server (same origin as the simulator), with `html` written into it. */
async function openBlank(html = "") {
  await navigate(`${base}/__blank`);
  await until("document.readyState === 'complete'", 10000);
  if (html) await js(`document.open(); document.write(${JSON.stringify(html)}); document.close(); true`);
}
const size = (width, height, mobile = false) =>
  send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: mobile ? 2 : 1, mobile });
const setSelect = (id, value, win = "window") => js(`(() => { const e = ${win}.document.getElementById(${JSON.stringify(id)}); e.value = ${JSON.stringify(value)}; e.dispatchEvent(new Event("change", { bubbles: true })); return e.value; })()`);
const frameOf = (id) => `document.getElementById(${JSON.stringify(id)}).contentWindow`;
const stateOf = (w) => js(`${w}?.silbot?.state ?? "none"`);
const statsOf = (w) => js(`JSON.parse(${w}.silbot.app.stats_json())`);
/** A run that ends by itself in moments at Max: the shaft scenario, finishing on its own. */
const ENDING = "scenario=shaft&detect_trapped=1&auto_complete=1&scheduler=synchronous";

if (!(await openSim("", { width: 1280, height: 800 }))) await finish();
await js("localStorage.clear()");

// ── a run set up from the link (the full page) ─────────────────────────────
const LINK = "scenario=dual&seed=9&detect_trapped=1&shape=hollow_ring&connectivity=connected&inject=0.5&orientation=none&communication=circuits&pins=3&pin_policy=isolated&memory=constant_bits&bits=6&algorithm=randomized&scheduler=sequential&speed=turn:3";
if (!(await openSim(`?${LINK}`, { width: 1280, height: 800 }))) await finish();
const set = await js(`(() => { const v = silbot.settings.values, c = silbot.runConfig();
  return { preset: v.preset, seed: v.seed, trapped: v.detect_trapped, shape: v.shape, connectivity: v.connectivity, inject: v.spawn_interval, orientation: v.orientation,
    communication: v.communication, pins: v.circuit_pins_per_edge, policy: v.pin_policy, memory: v.memory, bits: v.memory_bits, algorithm: v.algorithm, scheduler: v.scheduler,
    playback: document.getElementById("playback").value, menu: document.getElementById("algorithm").value,
    run: [c.seed, c.shape, c.orientation, c.communication, c.circuit_pins_per_edge, JSON.stringify(c.memory), c.scheduler].join(" ") }; })()`);
check("link: scenario, seed, shape, model settings (by key or short name) and speed are taken from it",
  set.preset === "dual" && set.menu === "dual" && set.seed === 9 && set.trapped === true && set.shape === "hollow_ring" && set.connectivity === "connected" && set.inject === 0.5
  && set.orientation === "none" && set.communication === "circuits" && set.pins === 3 && set.policy === "isolated" && set.memory === "constant_bits" && set.bits === 6
  && set.algorithm === "randomized" && set.scheduler === "sequential" && set.playback === "turn:3", JSON.stringify(set));
check("link: the run on screen is built from those settings", set.run === '9 hollow_ring none circuits 3 {"constant_bits":6} sequential', set.run);
check("link: the full page, in no frame, has no host to talk to", (await js("silbot.host.active")) === false);
check("link: the full page keeps its panels and does not start by itself",
  (await js("silbot.state")) === "ready" && (await js("!document.body.classList.contains('embed') && getComputedStyle(document.getElementById('settings')).display !== 'none'")));
if (await openSim("?scenario=nothing&seed=banana&shape=zzz&speed=7", { width: 1280, height: 800 })) {
  const bad = await js("[silbot.state, silbot.settings.values.preset, silbot.settings.values.seed, silbot.settings.values.shape, document.getElementById('playback').value].join(' ')");
  check("link: unknown or bad values fall back to the defaults", bad === "ready default 42 default_tunnel 1", bad);
}

// ── links made by the page ─────────────────────────────────────────────────
// "Copy link to this case" gives a link that opens the same case: every setting, the funnels, the camera
// and the playback speed come back as they were.
const SETUPS = [
  ["the defaults", {}, null, ""],
  ["three funnels, one particle at a time", { preset: "multi", scheduler: "sequential" }, "turn:3", ""],
  ["the shaft, finishing by itself", { preset: "shaft", detect_trapped: true, trapped_scan_interval: 0.5, auto_complete: true, solidify_queue_interval: 0.02 }, "25", ""],
  ["a ring with circuits, synchronous", { shape: "hollow_ring", connectivity: "may_disconnect", communication: "circuits", circuit_pins_per_edge: 3, pin_policy: "isolated", scheduler: "synchronous" }, "turn:0.25", ""],
  ["few bits, a coin, a private start, its own speeds", { seed: 99, orientation: "chirality", memory: "constant_bits", memory_bits: 6, algorithm: "randomized", agent_speed: 2.5, spawn_interval: 0.15, fall_multiplier: 3, move_multiplier: 2 }, "Infinity", ""],
  ["funnels placed by hand, seen from above and closer", { preset: "dual", communication: "local", memory: "oblivious" }, "3",
    "silbot.app.set_funnels('[[3,11,5],[10,11,15],[7,11,24]]'); silbot.app.camera_preset('top'); silbot.app.zoom_by(0.7);"],
  ["no funnel at all", { preset: "multi" }, null, "document.getElementById('remove_funnels').click();"],
];
const snapshot = () => js(`(() => ({ values: { ...silbot.settings.values }, playback: document.getElementById("playback").value,
  funnels: silbot.app.funnels_json(), camera: [...silbot.app.camera()], state: silbot.state }))()`);
for (const [name, values, playback, extra] of SETUPS) {
  if (!(await openSim("", { width: 1280, height: 800 }))) continue;
  await js(`silbot.settings.apply(${JSON.stringify(values)})`);
  if (playback) await setSelect("playback", playback);
  if (extra) await js(`${extra} document.getElementById("canvas").dispatchEvent(new PointerEvent("pointerup")); true`);
  await sleep(350);
  const want = await snapshot();
  const link = await js("silbot.caseLink()");
  const inBar = await js("location.href");
  if (!(await openSim(link.replace(`${base}/`, ""), { width: 1280, height: 800 }))) continue;
  const got = await snapshot();
  const diff = Object.keys(want.values).filter((k) => JSON.stringify(want.values[k]) !== JSON.stringify(got.values[k]));
  if (want.playback !== got.playback) diff.push("playback");
  if (want.funnels !== got.funnels) diff.push("funnels");
  if (want.camera.some((v, i) => Math.abs(v - got.camera[i]) > 0.01)) diff.push("camera");
  check(`copied link, ${name}: opens the same case`, diff.length === 0 && got.state === "ready" && inBar === link,
    diff.length ? JSON.stringify({ link, diff: diff.map((k) => [k, want.values[k] ?? want[k], got.values[k] ?? got[k]]) }) : link.replace(base, "") || "/");
}

// The address bar follows the case: change the speed and a setting, and it says so; reloading keeps them.
if (await openSim("?scenario=dual&seed=5", { width: 1280, height: 800 })) {
  await setSelect("playback", "10");
  await js("silbot.settings.set('orientation', 'direction')");
  const followed = await until("location.search === '?scenario=dual&seed=5&orientation=direction&speed=10'", 3000);
  check("address bar: follows changes to the speed and the settings", followed, await js("location.search"));
  await send("Page.reload");
  await sleep(300);
  await until("!!window.silbot && silbot.state !== 'loading'", 15000);
  await js("silbot.ready");
  check("address bar: reloading the page keeps the case",
    (await js("document.getElementById('playback').value")) === "10" && (await js("silbot.settings.values.orientation")) === "direction" && (await js("silbot.stats.funnels")) === 2);
  await js("silbot.settings.reset()");
  await setSelect("playback", "1");
  check("address bar: back to the defaults, it is the plain address again", await until("location.search === ''", 3000), await js("location.search"));
}

// "Embed in a web page…": the iframe code for the current case, with the buttons and size chosen.
if (await openSim("?scenario=multi&seed=3&scheduler=sequential&speed=turn:3", { width: 1280, height: 800 })) {
  await js("document.getElementById('export').click()");
  await js("document.querySelector('[data-export=embed]').click()");
  await sleep(200);
  const dialog = await js(`({ open: !document.getElementById("embed_dialog").hidden, code: silbot.embedDialog.code, src: silbot.embedDialog.src })`);
  const src = new URL(dialog.src);
  check("embed window: opens from the Export menu with iframe code for this case",
    dialog.open && dialog.code.startsWith('<iframe src="') && dialog.code.includes('width="100%" height="420"') && dialog.code.includes("SILBOT simulation")
    && src.searchParams.has("embed") && !src.searchParams.has("controls") && src.searchParams.get("scenario") === "multi" && src.searchParams.get("seed") === "3"
    && src.searchParams.get("scheduler") === "sequential" && src.searchParams.get("speed") === "turn:3", dialog.code);
  check("embed window: its icons are drawn", await js("[...document.querySelectorAll('#embed_dialog [data-icon]')].every((e) => e.querySelector('svg'))"));
  await shot("embed-dialog");
  await js(`(() => { const d = document.getElementById("embed_dialog");
    d.querySelector("[data-control=step]").click(); d.querySelector("[data-control=speed]").click();
    const w = d.querySelector("#embed_w"), h = d.querySelector("#embed_h");
    w.value = "500"; h.value = "500px"; w.dispatchEvent(new Event("input", { bubbles: true })); })()`);
  const changed = await js("({ code: silbot.embedDialog.code, src: silbot.embedDialog.src })");
  check("embed window: the buttons and size chosen go into the code",
    new URL(changed.src).searchParams.get("controls") === "play,reset,step" && changed.code.includes('width="500" height="500"'), changed.code);
  await send("Browser.grantPermissions", { origin: base, permissions: ["clipboardReadWrite", "clipboardSanitizedWrite"] });
  await send("Emulation.setFocusEmulationEnabled", { enabled: true });
  await js("document.querySelector('#embed_dialog [data-action=copy-code]').click()");
  const said = await until("/copied/i.test(document.getElementById('toast').textContent) && !document.getElementById('toast').hidden", 3000);
  check("embed window: Copy code copies the code and says so", said && (await js("navigator.clipboard.readText()")) === changed.code, await js("document.getElementById('toast').textContent"));
  const speeds = await js(`[...document.getElementById("embed_speed").options].map((o) => o.value)`);
  check("embed window: its speed menu lists the page's speeds, per turn too, and starts at the current one",
    speeds.includes("turn:0.25") && speeds.includes("Infinity") && (await js(`document.getElementById("embed_speed").value`)) === "turn:3", JSON.stringify(speeds));
  await js(`document.getElementById("embed_dialog").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }))`);
  check("embed window: Esc closes it", await js("document.getElementById('embed_dialog').hidden"));
  // The code works: in an iframe it shows the same case, with the buttons chosen.
  const frameSrc = changed.code.match(/src="([^"]+)"/)[1].replace(/&amp;/g, "&");
  await js(`document.body.insertAdjacentHTML("beforeend", '<iframe id="made" style="position:fixed;left:0;top:0;width:500px;height:500px;z-index:99" src="${frameSrc}"></iframe>')`);
  const made = frameOf("made");
  await until(`${made}?.silbot && ${made}.silbot.state !== "loading"`, 20000);
  await js(`${made}.silbot.ready`);
  const madeState = await js(`(() => { const w = ${made}, d = w.document, shown = (id) => getComputedStyle(d.getElementById(id)).display !== "none";
    const v = w.silbot.settings.values, s = JSON.parse(w.silbot.app.stats_json());
    return { case: [v.preset, v.seed, v.scheduler, s.funnels].join(" "), buttons: ["play", "reset", "step_event", "playback"].filter(shown), embed: d.body.classList.contains("embed") }; })()`);
  check("embed window: the code works (same case, chosen buttons)", madeState.embed && madeState.case === "multi 3 sequential 3"
    && JSON.stringify(madeState.buttons) === JSON.stringify(["play", "reset", "step_event"]), JSON.stringify(madeState));
  await js(`document.getElementById("made").remove()`);
  // Options that can be added to the link by hand: theme, no autoplay, no link to the full page.
  await js(`document.body.insertAdjacentHTML("beforeend", '<iframe id="made2" style="position:fixed;left:0;top:0;width:500px;height:500px;z-index:99" src="${changed.src}&theme=dark&autoplay=0&open=0"></iframe>')`);
  const made2 = frameOf("made2");
  await until(`${made2}?.silbot && ${made2}.silbot.state !== "loading"`, 20000);
  await js(`${made2}.silbot.ready`);
  await sleep(1500);
  const opts = await js(`(() => { const w = ${made2}, d = w.document; return { state: w.silbot.state, open: !!d.getElementById("embed_open"),
    dark: d.documentElement.dataset.resolvedTheme, canvas: w.silbot.renderer.palette()[0], speed: d.getElementById("playback").value }; })()`);
  check("embed: options added to the link by hand work (dark page and scene, waits for play, no link)",
    opts.state === "ready" && !opts.open && opts.dark === "dark" && opts.canvas === "#0e1014" && opts.speed === "turn:3", JSON.stringify(opts));
  await js(`document.getElementById("made2").remove()`);
  // "Starts again after a moment": a looping demo plays to its end, then from the beginning again.
  await js(`document.body.insertAdjacentHTML("beforeend", '<iframe id="loop" style="position:fixed;left:0;top:0;width:400px;height:300px;z-index:99" src="${base}/?embed&loop=1&${ENDING}&speed=max"></iframe>')`);
  const loopWin = frameOf("loop");
  const loopEnded = await until(`${loopWin}?.silbot?.state === "ended"`, 30000);
  const loopAgain = loopEnded && await until(`${loopWin}.silbot.state === "running" || (${loopWin}.silbot.state === "ended" && ${loopWin}.silbot.stats.time > 0 && false)`, 8000);
  check("embed: with loop=1 it starts again after it ends", loopEnded && loopAgain, await stateOf(loopWin));
  await js(`document.getElementById("loop").remove()`);
}

// ── embedded in an article ─────────────────────────────────────────────────
// A test article: text, then embedded demos further down (as on a lecture page). It is written into an
// empty page of the test server, so the demos are on the same origin and can be inspected.
const DEMO_LINKS = {
  demo_tunnel: "scenario=dual&seed=1",
  demo_turns: "controls=play,reset,step,speed&scenario=multi&scheduler=sequential&orientation=none&speed=turn:1&theme=dark",
  demo_ring: "shape=hollow_ring&communication=circuits&scheduler=synchronous&speed=turn:0.25",
};
const ARTICLE = `<!doctype html><html><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<style>body { font: 16px/1.6 system-ui, sans-serif; max-width: 760px; margin: 0 auto; padding: 24px 16px 400px; }
.tall { height: 1400px; } iframe { display: block; width: 100%; height: 420px; border: 1px solid; border-radius: 8px; margin: 24px 0; }</style></head>
<body><h1>Article</h1><p class="tall">Text of the article…</p>
${Object.entries(DEMO_LINKS).map(([id, q]) => `<iframe id="${id}" title="${id}" loading="lazy" src="${base}/?embed&${q}"></iframe>`).join("\n")}
</body></html>`;
await js("localStorage.setItem('silbot-theme', 'light')");
await size(1000, 800);
await openBlank(ARTICLE);
const tunnel = frameOf("demo_tunnel"), turns = frameOf("demo_turns");
await sleep(2500);
check("embed: a demo further down the page does not start before it is seen", (await stateOf(tunnel)) !== "running", await stateOf(tunnel));

await js("document.getElementById('demo_tunnel').scrollIntoView({ block: 'center' })");
const started = await until(`${tunnel}?.silbot?.state === "running"`, 20000);
check("embed: it starts playing once scrolled into view", started, await stateOf(tunnel));
await until(`JSON.parse(${tunnel}.silbot.app.stats_json()).active_agents >= 4`, 8000);
await shot("embed-tunnel-desktop");
const ui = await js(`(() => {
  const d = ${tunnel}.document, shown = (id) => { const e = d.getElementById(id); return !!e && getComputedStyle(e).display !== "none" && !e.hidden; };
  return { play: shown("play") && shown("reset") && shown("playback"),
    others: ["algorithm", "step_event", "step_time", "autofill", "inject", "toggle_settings", "toggle_log", "docs_link", "planar_link", "settings", "view_panel", "hud", "tools", "view_cube", "legend", "inspector", "log_panel"].filter(shown),
    // Every link a reader can see or reach, except the one to the full page.
    links: [...d.querySelectorAll("a[href]")].filter((a) => a.id !== "embed_open" && a.getClientRects().length > 0 && getComputedStyle(a).visibility !== "hidden").map((a) => a.id || a.getAttribute("href")),
    open: d.getElementById("embed_open")?.href ?? "" }; })()`);
check("embed: only play/pause, reset and the speed menu show by default", ui.play && ui.others.length === 0, JSON.stringify(ui));
check("embed: no visible link but 'Open in simulator' (no 'How it works', no 'Planar CHLE')", ui.links.length === 0, JSON.stringify(ui.links));
const open = new URL(ui.open || "http://x/");
check("embed: the demo leaves its own address alone (it is not the reader's page)", (await js(`${tunnel}.location.search`)) === "?embed&scenario=dual&seed=1", await js(`${tunnel}.location.search`));
check("embed: 'Open in simulator' opens the same case in the full page", open.searchParams.get("scenario") === "dual" && open.searchParams.get("seed") === "1" && !open.searchParams.has("embed"), ui.open);
const inView = await js(`(() => { const w = ${tunnel}; let out = 0; const ids = [...w.silbot.app.agent_ids()];
  for (const id of ids) { const p = w.silbot.app.agent_screen(id); if (p.length < 2 || p[0] < 0 || p[1] < 0 || p[0] > w.innerWidth || p[1] > w.innerHeight) out++; }
  return { n: ids.length, out, sideways: w.document.documentElement.scrollWidth > w.innerWidth }; })()`);
check("embed: the particles are in the demo's box, with no sideways scrolling", inView.n >= 4 && inView.out === 0 && !inView.sideways, JSON.stringify(inView));

await js(`${tunnel}.document.getElementById("reset").click()`);
check("embed: reset starts the case again from the beginning", await until(`${tunnel}.silbot.state === "ready" && JSON.parse(${tunnel}.silbot.app.stats_json()).time === 0`, 3000), await stateOf(tunnel));
await js(`${tunnel}.document.getElementById("play").click()`);
check("embed: the play button plays it", await until(`${tunnel}.silbot.state === "running"`, 3000));
await until(`JSON.parse(${tunnel}.silbot.app.stats_json()).active_agents >= 1`, 5000);
await js(`${tunnel}.document.getElementById("play").click()`);
check("embed: the play button pauses it", await until(`${tunnel}.silbot.state === "paused"`, 3000));
await js("window.scrollTo(0, 0)");
await sleep(400);
await js("document.getElementById('demo_tunnel').scrollIntoView({ block: 'center' })");
await sleep(1200);
check("embed: scrolled away and back, it stays paused (it starts by itself only once)", (await stateOf(tunnel)) === "paused", await stateOf(tunnel));

// The wheel over the demo scrolls the article; it does not zoom the scene. Ctrl + wheel zooms.
const box = await js("(() => { const r = document.getElementById('demo_tunnel').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 }; })()");
const before = await js(`({ y: window.scrollY, radius: ${tunnel}.silbot.app.camera()[2] })`);
await send("Input.dispatchMouseEvent", { type: "mouseWheel", x: box.x, y: box.y, deltaX: 0, deltaY: 300 });
await sleep(500);
const after = await js(`({ y: window.scrollY, radius: ${tunnel}.silbot.app.camera()[2] })`);
check("embed: the mouse wheel over the demo scrolls the article, it does not zoom", after.y > before.y && after.radius === before.radius, JSON.stringify({ before, after }));
await js("document.getElementById('demo_tunnel').scrollIntoView({ block: 'center' })");
await sleep(200);
const box2 = await js("(() => { const r = document.getElementById('demo_tunnel').getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, scroll: window.scrollY }; })()");
await js(`${tunnel}.document.getElementById("canvas").dispatchEvent(new (${tunnel}.WheelEvent)("wheel", { deltaY: -240, ctrlKey: true, bubbles: true, cancelable: true, clientX: 200, clientY: 200 }))`);
await sleep(300);
const zoomed = await js(`({ y: window.scrollY, radius: ${tunnel}.silbot.app.camera()[2] })`);
check("embed: Ctrl + wheel zooms the scene and leaves the article where it is", zoomed.radius < after.radius && zoomed.y === box2.scroll, JSON.stringify({ after, zoomed }));
check("embed: a finger on the demo scrolls the article", (await js(`getComputedStyle(${tunnel}.document.getElementById("canvas")).touchAction`)) !== "none");
// A drag still turns the camera; a click places no funnel.
const cam0 = await js(`[...${tunnel}.silbot.app.camera()]`);
for (const [type, dx] of [["mousePressed", 0], ["mouseMoved", 30], ["mouseMoved", 60], ["mouseReleased", 60]]) {
  await send("Input.dispatchMouseEvent", { type, x: box2.x + dx, y: box2.y + 40, button: "left", buttons: type === "mouseReleased" ? 0 : 1, clickCount: 1 });
}
await sleep(200);
const cam1 = await js(`[...${tunnel}.silbot.app.camera()]`);
check("embed: a drag still turns the camera", Math.abs(cam1[0] - cam0[0]) > 0.01, `${cam0[0].toFixed(3)} → ${cam1[0].toFixed(3)}`);
const funnels0 = (await statsOf(tunnel)).funnels;
const rimAt = await js(`(() => { const w = ${tunnel}; w.silbot.app.camera_preset("iso"); const p = [...w.silbot.app.find_clickable_top_node_screen()]; const r = document.getElementById("demo_tunnel").getBoundingClientRect(); return p.length ? [r.left + p[0], r.top + p[1]] : []; })()`);
let clicked = "no rim node in view";
if (rimAt.length) {
  for (const type of ["mouseMoved", "mousePressed", "mouseReleased"]) await send("Input.dispatchMouseEvent", { type, x: rimAt[0], y: rimAt[1], button: "left", buttons: type === "mousePressed" ? 1 : 0, clickCount: 1 });
  await sleep(200);
  clicked = `${funnels0} → ${(await statsOf(tunnel)).funnels} funnels`;
}
check("embed: a click on the block places no funnel", (await statsOf(tunnel)).funnels === funnels0, clicked);
const keys = await js(`(() => { const w = ${tunnel}, press = (key) => w.dispatchEvent(new w.KeyboardEvent("keydown", { key }));
  const view = w.silbot.view.values.structure; press("v"); press("s"); press("h");
  const same = w.silbot.view.values.structure === view && w.document.body.classList.contains("embed") && !w.document.body.classList.contains("clean");
  press(" "); return { same, state: JSON.parse(w.silbot.app.stats_json()).state }; })()`);
check("embed: Space plays and pauses; the other shortcut keys do nothing", keys.same && keys.state === "running", JSON.stringify(keys));

await js("document.getElementById('demo_turns').scrollIntoView({ block: 'center' })");
check("embed: the second demo starts when it is scrolled to", await until(`${turns}?.silbot?.state === "running"`, 20000), await stateOf(turns));
await until(`!${turns}.document.getElementById("turn_caption").hidden`, 6000);
await sleep(600);
await shot("embed-turns-desktop");
const t2 = await js(`(() => { const w = ${turns}, d = w.document, shown = (id) => getComputedStyle(d.getElementById(id)).display !== "none";
  const hit = (a, b) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom, r = (id) => d.getElementById(id).getBoundingClientRect();
  return { shown: ["play", "step_event", "step_time", "reset", "playback", "algorithm"].filter(shown), dark: d.documentElement.dataset.resolvedTheme, canvas: w.silbot.renderer.palette()[0],
    caption: !d.getElementById("turn_caption").hidden, clash: hit(r("turn_caption"), r("toolbar")), funnels: JSON.parse(w.silbot.app.stats_json()).funnels, playback: d.getElementById("playback").value }; })()`);
check("embed: controls=play,reset,step,speed shows all four; the link's scenario, speed and dark theme are used, and the turn caption shows",
  JSON.stringify(t2.shown) === JSON.stringify(["play", "step_event", "step_time", "reset", "playback"]) && t2.dark === "dark" && t2.canvas === "#0e1014" && t2.caption && !t2.clash && t2.funnels === 3 && t2.playback === "turn:1", JSON.stringify(t2));
check("embed: the link's theme does not change the reader's own choice", (await js("localStorage.getItem('silbot-theme')")) === "light");
await js("document.getElementById('demo_ring').scrollIntoView({ block: 'center' })");
const ringWin = frameOf("demo_ring");
const ringGoing = await until(`${ringWin}?.silbot?.state === "running"`, 20000);
await until(`JSON.parse(${ringWin}.silbot.app.stats_json()).telemetry.scheduler_rounds >= 8`, 8000);
await shot("embed-ring-desktop");
const ring = await statsOf(ringWin);
check("embed: the third demo runs its own model (a ring, circuits, synchronous rounds)", ringGoing && ring.telemetry.hole_count === 1 && ring.telemetry.communication === "circuits" && ring.discrete && ring.telemetry.scheduler_rounds >= 8,
  JSON.stringify({ holes: ring.telemetry.hole_count, rounds: ring.telemetry.scheduler_rounds }));

// ── driven by the page that embeds it (mm:* messages, web/kit/link-kit.js) ──
// The host page talks to the demo with window.postMessage only; here it also looks inside, to check the answers.
const HOST = (query, id = "driven") => `<!doctype html><html><head><meta charset="utf-8"><script>
  window.heard = [];
  const frame = () => document.getElementById("${id}").contentWindow;
  addEventListener("message", (e) => { if (e.source === frame()) window.heard.push(e.data); });
  let n = 0;
  window.ask = (type, params = {}) => new Promise((resolve) => {
    const id = "q" + (++n);
    const on = (e) => { if (e.source !== frame() || e.data?.id !== id) return; removeEventListener("message", on); resolve(e.data); };
    addEventListener("message", on);
    setTimeout(() => { removeEventListener("message", on); resolve({ type: "silence" }); }, 4000);
    frame().postMessage({ type, id, ...params }, "*");
  });
</script></head><body style="margin:8px"><iframe id="${id}" style="width:500px;height:400px" src="${base}/?embed&autoplay=0&${query}"></iframe></body></html>`;
await openBlank(HOST("scenario=dual&seed=1"));
const driven = frameOf("driven");
const heardReady = await until(`window.heard.some((m) => m.type === "mm:ready")`, 20000);
const ready = await js(`window.heard.find((m) => m.type === "mm:ready") ?? null`);
check("mm:ready: the demo tells its host it can be driven, with its methods and state",
  heardReady && ready.sim === "silbot" && ["play", "pause", "step", "reset", "set", "state"].every((m) => ready.methods.includes(m))
  && ready.state.state === "ready" && ready.state.funnels === 2 && ready.state.time === 0 && ready.state.settings.preset === "dual", JSON.stringify(ready).slice(0, 300));
const told = await js(`window.ask("mm:state")`);
check("mm:state: answers with the run's state", told.type === "mm:state" && told.sim === "silbot" && told.event === "reply"
  && told.state.state === "ready" && told.state.settings.seed === 1 && told.state.speed === "1", JSON.stringify(told).slice(0, 300));
const played = await js(`window.ask("mm:play")`);
check("mm:play: starts the run", played.type === "mm:state" && played.state.state === "running" && (await stateOf(driven)) === "running", JSON.stringify(played.state ?? played).slice(0, 200));
check("mm:state: the host also hears the change by itself", await until(`window.heard.some((m) => m.type === "mm:state" && m.event === "update" && m.state.state === "running")`, 3000));
await until(`JSON.parse(${driven}.silbot.app.stats_json()).time > 0.3`, 5000);
const paused = await js(`window.ask("mm:pause")`);
check("mm:pause: pauses it", paused.type === "mm:state" && paused.state.state === "paused" && (await stateOf(driven)) === "paused", JSON.stringify(paused.state ?? paused).slice(0, 200));
const timeBefore = (await js(`window.ask("mm:state")`)).state.time;
const stepped = await js(`window.ask("mm:step", { unit: "tick", count: 3 })`);
check("mm:step: runs that many ticks and stays paused", stepped.type === "mm:state" && stepped.state.state === "paused" && Math.abs(stepped.state.time - timeBefore - 0.15) < 1e-6,
  JSON.stringify({ timeBefore, after: stepped.state?.time, state: stepped.state?.state }));
const again = await js(`window.ask("mm:reset")`);
check("mm:reset: starts the case again from the beginning", again.type === "mm:state" && again.state.state === "ready" && again.state.time === 0 && again.state.active === 0, JSON.stringify(again.state ?? again).slice(0, 200));
const changed2 = await js(`window.ask("mm:set", { settings: { scenario: "multi", scheduler: "synchronous", inject: 0.5 }, speed: "max" })`);
check("mm:set: changes settings (by key or short name) and the speed, and builds the new run",
  changed2.type === "mm:state" && changed2.state.state === "ready" && changed2.state.funnels === 3 && changed2.state.settings.scheduler === "synchronous" && changed2.state.settings.spawn_interval === 0.5
  && changed2.state.speed === "Infinity" && (await js(`${driven}.document.getElementById("playback").value`)) === "Infinity" && (await statsOf(driven)).discrete, JSON.stringify(changed2.state ?? changed2).slice(0, 300));
const one = await js(`window.ask("mm:set", { key: "orientation", value: "none", algorithm: "shaft" })`);
check("mm:set: one setting by key and value, and the scenario", one.type === "mm:state" && one.state.settings.orientation === "none" && one.state.settings.preset === "shaft", JSON.stringify(one.state ?? one).slice(0, 200));
const refused = await js(`window.ask("mm:set", { key: "no_such_setting", value: 1 })`);
check("mm:set: an unknown setting is refused with mm:error, and nothing changes", refused.type === "mm:error" && /no_such_setting/.test(refused.error)
  && (await js(`${driven}.silbot.settings.values.orientation`)) === "none", JSON.stringify(refused));
await js(`window.ask("mm:set", { settings: { detect_trapped: true, auto_complete: true } })`);
const called = await js(`window.ask("mm:call", { method: "play" })`);
check("mm:call: the same methods through one message type, answered with mm:result", called.type === "mm:result" && called.ok === true && called.result.settings.preset === "shaft", JSON.stringify(called).slice(0, 200));
const unknown = await js(`window.ask("mm:call", { method: "fly" })`);
check("mm:call: an unknown method is an error result", unknown.type === "mm:result" && unknown.ok === false && /fly/.test(unknown.error), JSON.stringify(unknown));
check("mm:state: the host hears the end of the run", await until(`window.heard.some((m) => m.type === "mm:state" && m.event === "end" && m.state.state === "ended")`, 30000),
  await js(`JSON.stringify(window.heard.slice(-2)).slice(0, 300)`));
await shot("embed-driven");
// origin=…: only that host is listened to and answered.
await openBlank(HOST(`scenario=dual&seed=1&origin=${encodeURIComponent(base)}`));
check("mm, origin= this host: it is heard and answered", (await until(`window.heard.some((m) => m.type === "mm:ready")`, 20000)) && (await js(`window.ask("mm:play")`)).state?.state === "running");
await openBlank(HOST("scenario=dual&seed=1&origin=https://example.org"));
await until(`${driven}?.silbot && ${driven}.silbot.state !== "loading"`, 20000);
await js(`${driven}.silbot.ready`);
const stranger = await js(`window.ask("mm:play")`);
check("mm, origin= another host: this page is neither told nor obeyed", stranger.type === "silence" && (await js(`window.heard.length`)) === 0 && (await stateOf(driven)) === "ready",
  JSON.stringify({ stranger, heard: await js("window.heard.length"), state: await stateOf(driven) }));

// ── boxes of different sizes ───────────────────────────────────────────────
// Tiny, short and wide, tall and narrow: the buttons fit, the full-page link never sits under them (it
// shrinks to its arrow, or goes), the caption fits, and the particles are in view.
await size(1400, 1000);
const SIZE_DEMOS = {
  "every button, a turn at a time": "controls=play,reset,step,speed&scenario=multi&scheduler=sequential&speed=turn:0.25",
  "the default buttons": "scenario=dual&seed=2",
};
for (const [name, query] of Object.entries(SIZE_DEMOS)) for (const [bw, bh] of [[240, 180], [320, 240], [500, 500], [900, 220], [280, 560]]) {
  await openBlank("<!doctype html><body style='margin:8px'></body>");
  await js(`document.body.innerHTML = '<iframe id="box" style="width:${bw}px;height:${bh}px" src="${base}/?embed&${query}"></iframe>'`);
  const win = frameOf("box");
  const going = await until(`${win}?.silbot?.state === "running"`, 20000);
  await until(`JSON.parse(${win}.silbot.app.stats_json()).active_agents >= 3`, 8000);
  await sleep(400);
  const problems = await js(`(() => {
    const w = ${win}, d = w.document, r = (id) => d.getElementById(id).getBoundingClientRect();
    const inside = (b) => b.left >= -0.5 && b.top >= -0.5 && b.right <= w.innerWidth + 0.5 && b.bottom <= w.innerHeight + 0.5;
    const hit = (a, b) => a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom;
    const t = r("toolbar"), o = r("embed_open"), c = r("turn_caption"), link = getComputedStyle(d.getElementById("embed_open")).visibility !== "hidden" && getComputedStyle(d.getElementById("embed_open")).display !== "none";
    let out = 0; const ids = [...w.silbot.app.agent_ids()];
    for (const id of ids) { const p = w.silbot.app.agent_screen(id); if (p.length < 2 || p[0] < 0 || p[1] < 0 || p[0] > w.innerWidth || p[1] > w.innerHeight) out++; }
    const problems = [];
    if (!inside(t)) problems.push("buttons cut off");
    if (link && (!inside(o) || hit(t, o))) problems.push("link under the buttons");
    if (!d.getElementById("turn_caption").hidden && (!inside(c) || hit(c, t))) problems.push("caption");
    if (d.documentElement.scrollWidth > w.innerWidth) problems.push("sideways scrolling");
    if (!ids.length) problems.push("no particle yet");
    if (out) problems.push(out + " of " + ids.length + " particles out of view");
    return problems; })()`);
  await shot(`embed-size-${name.split(" ")[0]}-${bw}x${bh}`);
  check(`embed, ${name}, in a ${bw}×${bh} box: everything fits and stays in view`, going && problems.length === 0, JSON.stringify(problems));
}

// ── on a phone ─────────────────────────────────────────────────────────────
await size(390, 844, true);
await openBlank(ARTICLE);
for (const [id, win] of [["demo_tunnel", tunnel], ["demo_turns", turns]]) {
  await js(`document.getElementById("${id}").scrollIntoView({ block: "center" })`);
  await until(`${win}?.silbot?.state === "running"`, 20000);
  await sleep(800);
  await shot(`embed-phone-${id}`);
  const fit = await js(`(() => { const w = ${win}, d = w.document, inside = (id) => { const r = d.getElementById(id).getBoundingClientRect(); return r.left >= 0 && r.top >= 0 && r.right <= w.innerWidth && r.bottom <= w.innerHeight; };
    const t = d.getElementById("toolbar").getBoundingClientRect(), o = d.getElementById("embed_open").getBoundingClientRect(), style = getComputedStyle(d.getElementById("embed_open")), link = style.display !== "none" && style.visibility !== "hidden";
    return { sideways: d.documentElement.scrollWidth > w.innerWidth, toolbar: inside("toolbar"), open: !link || inside("embed_open"), apart: !link || t.right <= o.left, width: w.innerWidth }; })()`);
  check(`embed on a phone (${id}): fits, with no sideways scrolling and nothing overlapping`, !fit.sideways && fit.toolbar && fit.open && fit.apart, JSON.stringify(fit));
}

check("no errors in the console", consoleErrors.length === 0, consoleErrors.join(" | "));
await finish();
