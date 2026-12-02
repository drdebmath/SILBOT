// Checks the simulator and the flowchart page at phone, tablet and desktop sizes in headless Chrome:
// nothing scrolls sideways, the floating panels never overlap or leave the screen (fresh, with a
// selection, with a turn's caption, with every HUD row, with the view options and the log open), phones
// get the settings as a bottom sheet and finger-sized buttons, and the block stays in view.
//
//   node scripts/responsive-check.mjs [screenshot-dir]
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openBrowser } from "./lib/browser.mjs";

const OUT = process.argv[2] ?? join(tmpdir(), "silbot-responsive");
const { base, send, js, sleep, shot, until, check, finish, consoleErrors, openSim } = await openBrowser(OUT);
await send("Page.enable");
await send("Runtime.enable");
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "light" }] });

const SIZES = [
  ["phone", 375, 812, 2, true],
  ["phone-sideways", 812, 375, 2, true],
  ["tablet", 768, 1024, 2, true],
  ["laptop", 1280, 720, 1, false],
  ["laptop-short", 1100, 560, 1, false],
  ["laptop-tall", 1366, 820, 1, false],
  ["desktop", 1920, 1080, 1, false],
];
const PANELS = ["toolbar", "settings", "view_panel", "hud", "legend", "tools", "view_cube", "inspector", "turn_caption", "log_panel"];

const frames = (n = 3) => js(`new Promise((done) => { let n = ${n}; const f = () => (--n < 0 ? done(true) : requestAnimationFrame(f)); requestAnimationFrame(f); })`);
const layout = async () => {
  await frames(3);
  return js(`(() => {
  const shown = (e) => e && !e.hidden && getComputedStyle(e).display !== "none" && getComputedStyle(e).visibility !== "hidden";
  const rects = ${JSON.stringify(PANELS)}.map((id) => [id, document.getElementById(id)]).filter(([, e]) => shown(e)).map(([id, e]) => [id, e.getBoundingClientRect()]);
  const overlaps = [];
  for (let a = 0; a < rects.length; a++) for (let b = a + 1; b < rects.length; b++) {
    const [n1, r1] = rects[a], [n2, r2] = rects[b];
    if (r1.left < r2.right - 1 && r2.left < r1.right - 1 && r1.top < r2.bottom - 1 && r2.top < r1.bottom - 1) overlaps.push(n1 + "/" + n2);
  }
  const offscreen = rects.filter(([, r]) => r.left < -1 || r.right > innerWidth + 1 || r.top < -1 || r.bottom > innerHeight + 1).map(([id]) => id);
  return { sideways: document.documentElement.scrollWidth > innerWidth, overlaps, offscreen, shown: rects.map(([id]) => id).join(" ") };
})()`);
};
const fits = (l) => !l.sideways && l.overlaps.length === 0 && l.offscreen.length === 0;
const touchOn = (on) => send("Emulation.setTouchEmulationEnabled", { enabled: on });

for (const [name, w, h, dpr, touch] of SIZES) {
  await touchOn(touch);
  if (!(await openSim("", { width: w, height: h, mobile: touch, scale: dpr }))) continue;
  const narrow = w <= 760 || h <= 520;
  let l = await layout();
  check(`${name}: a new page has no sideways scrolling, no overlapping or cut-off panel`, fits(l), JSON.stringify(l));
  check(`${name}: the settings start ${narrow ? "closed, so the block is visible" : "open"}`, (await js("document.getElementById('settings').hidden")) === narrow);
  await shot(`sim-${name}`);

  const stray = await js(`(() => { const out = []; for (const id of ["toolbar", "tools"]) { const t = document.getElementById(id).getBoundingClientRect();
    for (const b of document.querySelectorAll("#" + id + " > .btn, #" + id + " > select")) { if (getComputedStyle(b).display === "none") continue; const r = b.getBoundingClientRect();
      if (r.left < t.left - 0.5 || r.right > t.right + 0.5 || r.top < t.top - 0.5 || r.bottom > t.bottom + 0.5 || r.right > innerWidth || r.bottom > innerHeight) out.push(b.id); } } return out; })()`);
  check(`${name}: every toolbar and view-tool control fits inside its panel and on screen`, stray.length === 0, stray.join(", "));

  // The whole block is in the part of the view the panels leave free.
  const block = await js(`(() => { const p = [...silbot.app.find_clickable_top_node_screen()]; return { rim: p, w: innerWidth, h: innerHeight }; })()`);
  await js("silbot.view.set('structure', 'agents')");
  await js("silbot.play(true); silbot.play(false); silbot.app.advance(160, 0.05)");
  await frames(3);
  const spread = await js(`(() => { let out = 0; const ids = [...silbot.app.agent_ids()];
    for (const id of ids) { const p = silbot.app.agent_screen(id); if (p.length < 2 || p[0] < 0 || p[1] < 0 || p[0] > innerWidth || p[1] > innerHeight) out++; } return { n: ids.length, out }; })()`);
  check(`${name}: the particles of a running fill are on screen`, spread.n > 0 && spread.out === 0, JSON.stringify({ ...spread, rim: block.rim.map(Math.round) }));

  // A selection: the inspector takes its place among the panels.
  await js("silbot.select(1)");
  l = await layout();
  check(`${name}: with a particle selected, the inspector fits (no overlaps, nothing cut off)`, /inspector/.test(l.shown) && fits(l), JSON.stringify(l));
  await shot(`sim-${name}-inspector`);
  await js("silbot.select(-1)");
  await js("silbot.view.reset()");

  // Every optional HUD row at once, and the longer per-turn speeds in the toolbar.
  if (!(await openSim("?scenario=multi&shape=hollow_ring&communication=circuits&connectivity=may_disconnect&scheduler=synchronous", { width: w, height: h, mobile: touch, scale: dpr }))) continue;
  await js("silbot.play(true); silbot.play(false); silbot.app.advance(40, 0.05)");
  l = await layout();
  check(`${name}: with holes, circuits, components and rounds in the HUD, everything still fits`, fits(l), JSON.stringify(l));
  // Played a turn at a time, the caption appears: it must fit among the other panels too.
  await js("silbot.setPlayback('turn:3'); silbot.play(true)");
  await until("!document.getElementById('turn_caption').hidden", 3000);
  await sleep(300);
  l = await layout();
  check(`${name}: played a turn at a time, the caption is shown and fits`, /turn_caption/.test(l.shown) && fits(l), JSON.stringify(l));
  await shot(`sim-${name}-turn-caption`);
  await js("silbot.select(2)");
  l = await layout();
  check(`${name}: the caption and the inspector fit together`, /turn_caption/.test(l.shown) && /inspector/.test(l.shown) && fits(l), JSON.stringify(l));
  await shot(`sim-${name}-caption-inspector`);
  await js("silbot.select(-1); silbot.play(false)");

  if (!(await openSim("?scenario=dual", { width: w, height: h, mobile: touch, scale: dpr }))) continue;
  await js("silbot.play(true); silbot.play(false); silbot.app.advance(60, 0.05)");
  await js("document.getElementById('toggle_log').click()");
  l = await layout();
  check(`${name}: the event log fits`, /log_panel/.test(l.shown) && fits(l), JSON.stringify(l));
  await js("document.getElementById('toggle_log').click()");
  if (!narrow) {
    // Wide screens: the view options take the settings' place. (On a phone both are sheets over the view.)
    await js("document.getElementById('toggle_view').click()");
    l = await layout();
    check(`${name}: the view options fit in the settings' place`, /view_panel/.test(l.shown) && !/settings/.test(l.shown) && fits(l), JSON.stringify(l));
    await shot(`sim-${name}-view-options`);
    await js("document.getElementById('toggle_view').click()");
  }
  await js("document.getElementById('export').click()");
  await frames(2);
  const menu = await js(`(() => { const r = document.getElementById("export_menu").getBoundingClientRect(); return { l: Math.round(r.left), r: Math.round(r.right), t: Math.round(r.top), b: Math.round(r.bottom), w: innerWidth, h: innerHeight }; })()`);
  check(`${name}: the export menu opens fully on screen`, menu.r > menu.l && menu.l >= 0 && menu.r <= menu.w && menu.t >= 0 && menu.b <= menu.h, JSON.stringify(menu));
  await js("document.getElementById('export').click()");
}

// Phone specifics.
await touchOn(true);
if (await openSim("", { width: 375, height: 812, mobile: true, scale: 2 })) {
  check("phone: toolbar and view-tool buttons are finger-sized (40 px)", await js(`[...document.querySelectorAll("#toolbar .btn, #tools .btn")].filter((b) => b.offsetParent).every((b) => b.getBoundingClientRect().height >= 39)`));
  for (const [button, sheetId, close] of [["toggle_settings", "settings", "close_settings"], ["toggle_view", "view_panel", "close_view"]]) {
    await js(`document.getElementById("${button}").click()`);
    await frames(3);
    const sheet = await js(`(() => { const r = document.getElementById("${sheetId}").getBoundingClientRect(); return { left: r.left, right: r.right, top: Math.round(r.top), bottom: r.bottom, w: innerWidth, h: innerHeight }; })()`);
    check(`phone: ${sheetId === "settings" ? "the settings" : "the view options"} open as a full-width sheet from the bottom`, Math.abs(sheet.left) < 1 && Math.abs(sheet.right - sheet.w) < 1 && Math.abs(sheet.bottom - sheet.h) < 1 && sheet.top > sheet.h * 0.2, JSON.stringify(sheet));
    await shot(`sim-phone-${sheetId}`);
    await js(`document.getElementById("${close}").click()`);
    check(`phone: the sheet's close button closes it`, await js(`document.getElementById("${sheetId}").hidden`));
  }
  check("phone: the view cube steps aside (the camera button and a drag do its work)", await js("getComputedStyle(document.getElementById('view_cube')).display === 'none'"));
}

// The planar paper-model page (web/planar.html), fresh and with a particle inspected.
const PLANAR = ["toolbar", "settings", "model_notes", "hud", "legend", "tools", "timeline", "inspector"];
const planarLayout = async () => {
  await frames(3);
  return js(`(() => {
  const shown = (e) => e && !e.hidden && getComputedStyle(e).display !== "none" && getComputedStyle(e).visibility !== "hidden";
  const rects = ${JSON.stringify(PLANAR)}.map((id) => [id, document.getElementById(id)]).filter(([, e]) => shown(e)).map(([id, e]) => [id, e.getBoundingClientRect()]);
  const overlaps = [];
  for (let a = 0; a < rects.length; a++) for (let b = a + 1; b < rects.length; b++) {
    const [n1, r1] = rects[a], [n2, r2] = rects[b];
    if (r1.left < r2.right - 1 && r2.left < r1.right - 1 && r1.top < r2.bottom - 1 && r2.top < r1.bottom - 1) overlaps.push(n1 + "/" + n2);
  }
  const offscreen = rects.filter(([, r]) => r.left < -1 || r.right > innerWidth + 1 || r.top < -1 || r.bottom > innerHeight + 1).map(([id]) => id);
  const stray = [];
  for (const id of ["toolbar", "tools", "timeline"]) { const t = document.getElementById(id).getBoundingClientRect();
    for (const b of document.querySelectorAll("#" + id + " > .btn, #" + id + " > select, #" + id + " > input")) { if (getComputedStyle(b).display === "none") continue; const r = b.getBoundingClientRect();
      if (r.width < 1 || r.left < t.left - 0.5 || r.right > t.right + 0.5 || r.top < t.top - 0.5 || r.bottom > t.bottom + 0.5 || r.right > innerWidth) stray.push(b.id || b.tagName); } }
  return { sideways: document.documentElement.scrollWidth > innerWidth, overlaps, offscreen, stray, shown: rects.map(([id]) => id).join(" ") };
})()`);
};
for (const [name, w, h, dpr, touch] of SIZES) {
  await touchOn(touch);
  if (!(await openSim("web/planar.html", { width: w, height: h, mobile: touch, scale: dpr }))) continue;
  let l = await planarLayout();
  check(`planar, ${name}: no sideways scrolling, no overlapping or cut-off panel, every control fits`, fits(l) && l.stray.length === 0, JSON.stringify(l));
  await shot(`planar-${name}`);
  if (w > 760 && h > 520) {
    await js("silbot.select(3)");
    l = await planarLayout();
    check(`planar, ${name}: the inspector fits beside the other panels`, fits(l) && l.shown.includes("inspector"), JSON.stringify(l));
    await shot(`planar-${name}-inspector`);
  }
}

// Flowchart page.
for (const [name, w, h, dpr, touch] of SIZES) {
  await touchOn(touch);
  await send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: dpr, mobile: touch });
  await send("Page.navigate", { url: `${base}/web/docs.html` });
  await until("!!window.docs", 10000);
  await sleep(300);
  check(`flowcharts, ${name}: no sideways scrolling`, !(await js("document.documentElement.scrollWidth > innerWidth")));
}
await touchOn(true);
await send("Emulation.setDeviceMetricsOverride", { width: 375, height: 812, deviceScaleFactor: 2, mobile: true });
await send("Page.navigate", { url: `${base}/web/docs.html#particle` });
await until("!!window.docs && docs.chart === 'particle'", 10000);
await sleep(300);
const zoom = parseInt(await js("document.querySelector('.chart:not([hidden]) .zoom-level').textContent"), 10);
check("phone: a chart opens at a readable zoom (60 % or more)", zoom >= 60, `${zoom}%`);
check("phone: only one 'Open the simulator' button", await js("[...document.querySelectorAll('a')].filter((a) => a.offsetParent && /Open the simulator/.test(a.textContent)).length === 1"));
await js("document.querySelector('.chart:not([hidden]) .tour-start').click()");
await sleep(300);
const detail = await js(`(() => { const r = document.getElementById("detail").getBoundingClientRect(); return { top: r.top, bottom: r.bottom, h: innerHeight }; })()`);
check("phone: a step's details open as a sheet in view", detail.top > 0 && detail.top < detail.h * 0.6 && Math.abs(detail.bottom - detail.h) < 2, JSON.stringify(detail));
await shot("docs-phone-detail");

check("no errors in the console", consoleErrors.length === 0, consoleErrors.join(" / "));
await finish();
