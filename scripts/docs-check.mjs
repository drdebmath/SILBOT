// End-to-end check of the flowchart page (web/docs.html) in headless Chrome:
// every chart and step, the detail panel and its code, the guided tour,
// links between steps, zoom, deep links, themes, plus screenshots.
//
//   node scripts/docs-check.mjs [screenshot-dir]
//
// Exits 1 if any check fails (see scripts/lib/browser.mjs for requirements).
import { tmpdir } from "node:os";
import { join } from "node:path";
import { openBrowser } from "./lib/browser.mjs";

const { base, send, js, sleep, shot, key, clickAt, until, check, finish, consoleErrors } =
  await openBrowser(process.argv[2] ?? join(tmpdir(), "silbot-docs"));

await send("Page.enable");
await send("Runtime.enable");
await send("Emulation.setDeviceMetricsOverride", { width: 1500, height: 940, deviceScaleFactor: 1, mobile: false });
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "light" }] });
await send("Page.navigate", { url: `${base}/web/docs.html` });
check("page loads", await until("!!window.docs", 10000));
await sleep(300);

const charts = await js("Object.keys(docs.DATA.charts)");
check("eight charts, the planar model's last", charts.length === 8 && ["tick", "particle", "push", "move", "solid", "rounds", "browser", "planar"].every((c, k) => charts[k] === c), charts.join(", "));
const simLinks = await js(`[...document.querySelectorAll('a[href="../"]')].filter((a) => a.offsetParent && /simulator/i.test(a.textContent)).map((a) => { const r = a.getBoundingClientRect(); return { x: Math.round(r.x), y: Math.round(r.y) }; })`);
check("one simulator button on a wide screen: the sidebar card (top left), none in the header's top right", simLinks.length === 1
  && simLinks[0].x < 60 && simLinks[0].y < 120, JSON.stringify(simLinks));
await shot("1-one-tick");

// Every step of every chart opens the panel with its own title; code steps show their code.
let steps = 0, withCode = 0;
const problems = [];
for (const id of charts) {
  await js(`docs.showChart(${JSON.stringify(id)})`);
  const order = await js(`docs.DATA.charts[${JSON.stringify(id)}].order`);
  for (const step of order) {
    const r = await js(`(() => { const g = document.querySelector('.chart[data-chart="${id}"] .node[data-id="${step}"]');
      g.dispatchEvent(new MouseEvent("click", { bubbles: true }));
      const n = docs.DATA.charts["${id}"].nodes["${step}"];
      const code = document.getElementById("d_code");
      return { title: document.getElementById("d_title").textContent === n.title, hasCode: !!n.code,
        codeShown: !code.hidden, lines: document.querySelectorAll("#d_src .line").length,
        highlighted: document.querySelectorAll("#d_src .kw, #d_src .fn").length,
        selected: g.classList.contains("selected"), desc: document.getElementById("d_desc").textContent.length }; })()`);
    steps++;
    if (r.hasCode) withCode++;
    if (!r.title || !r.selected || r.desc < 10 || r.hasCode !== r.codeShown || (r.hasCode && (r.lines < 3 || r.highlighted < 1))) {
      problems.push(`${id}/${step} ${JSON.stringify(r)}`);
    }
  }
}
check("every step opens its explanation; code steps show highlighted code", problems.length === 0,
  problems.length ? problems.join(" | ") : `${steps} steps, ${withCode} with code`);

// Tour.
await js("docs.showChart('particle')");
await js("document.querySelector('.chart[data-chart=\"particle\"] .tour-start').click()");
check("guided tour starts at step 1", (await js("document.getElementById('d_pos').textContent")) === "1 / 9");
await key("ArrowRight", "ArrowRight", 39);
await key("ArrowRight", "ArrowRight", 39);
check("→ moves the tour forward", (await js("docs.selected")) === "can" && (await js("document.getElementById('d_pos').textContent")) === "3 / 9");
await key("ArrowLeft", "ArrowLeft", 37);
check("← moves it back", (await js("docs.selected")) === "wait");
check("the URL links to the step", (await js("location.hash")) === "#particle/wait");
await sleep(250);
await shot("2-particle-step-selected");

// Links between steps.
await js("docs.showChart('tick')");
await js("docs.showDetail('comm')");
const links = await js("[...document.querySelectorAll('#d_links [data-go]')].map((b) => b.dataset.go)");
check("a question links to each of its answers", links.includes("round") && links.includes("sched"), links.join(", "));
await js("document.querySelector('#d_links [data-go=\"round\"]').click()");
check("following a link selects that step", (await js("docs.selected")) === "round");

// Hover focus.
const focus = await js(`(() => { const g = document.querySelector('.chart[data-chart="tick"] .node[data-id="comm"]');
  g.dispatchEvent(new MouseEvent("mouseenter")); const stage = g.closest(".stage");
  const n = docs.DATA.charts.tick.nodes.comm;
  return { focusing: stage.classList.contains("focusing"), hot: stage.querySelectorAll(".edge.hot").length, want: n.in.length + n.out.length }; })()`);
check("hovering a step highlights its connections", focus.focusing && focus.hot === focus.want, `${focus.hot} of ${focus.want} connections`);

// Zoom.
await js("docs.showChart('tick')");
const z0 = await js("document.querySelector('.chart[data-chart=\"tick\"] .zoom-level').textContent");
await js("document.querySelector('.chart[data-chart=\"tick\"] [data-zoom=\"in\"]').click()");
const z1 = await js("document.querySelector('.chart[data-chart=\"tick\"] .zoom-level').textContent");
await key("f", "KeyF", 70);
const z2 = await js("document.querySelector('.chart[data-chart=\"tick\"] .zoom-level').textContent");
check("zoom in and fit", parseInt(z1) > parseInt(z0) && parseInt(z2) <= parseInt(z0), `${z0} → ${z1} → ${z2}`);

// Keyboard chart switching and deep links.
await key("7", "Digit7", 55);
check("number keys switch charts", (await js("docs.chart")) === "browser");
await send("Page.navigate", { url: `${base}/web/docs.html#push/pick` });
await until("!!window.docs && docs.selected === 'pick'", 5000);
check("a deep link opens the chart at that step", (await js("docs.chart")) === "push" && (await js("docs.selected")) === "pick");
await sleep(250);
await shot("3-push-deeplink");
const lightBg = await js("getComputedStyle(document.body).backgroundColor");

// Dark mode.
await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: "dark" }] });
await send("Page.navigate", { url: `${base}/web/docs.html#browser/draw` });
await until("!!window.docs && docs.selected === 'draw'", 5000);
await sleep(300);
const darkBg = await js("getComputedStyle(document.body).backgroundColor");
const lum = (c) => c.match(/[\d.]+/g).slice(0, 3).reduce((a, v) => a + Number(v), 0);
check("follows the system dark theme", darkBg !== lightBg && lum(darkBg) < lum(lightBg) && lum(darkBg) < 150, `${lightBg} → ${darkBg}`);
await shot("4-browser-dark");
await send("Page.navigate", { url: `${base}/web/docs.html#rounds/look` });
await until("!!window.docs && docs.selected === 'look'", 5000);
await sleep(300);
await shot("5-rounds-dark-code");

await js("document.querySelector('.sim-card').click()");
check("the button opens the simulator at the site root", await until("location.pathname.endsWith('/') && !location.pathname.includes('/web') && !!window.silbot", 8000));
check("the simulator's toolbar links back to the charts", await js("document.getElementById('docs_link').getAttribute('href') === 'web/docs.html'"));
check("no errors in the console", consoleErrors.length === 0, consoleErrors.join(" / "));

await finish();
