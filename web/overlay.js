/* SILBOT: everything drawn in 2D over or beside the WebGL2 scene.
 *
 *   drawOverlay    #overlay2d: rings, arrows and labels projected from 3D by the engine
 *   drawViewCube   the 48 px cube that shows where the camera looks from (click a face to look from there)
 *   drawLocalView  the inspector's inset: a particle's 12 neighbour cells in its own frame
 *
 * Text and thin lines stay crisp here at any zoom, which GL geometry would not. Colours come from the
 * design tokens (`readMarks` in web/theme.js); nothing here holds one. */

/** Sizes a canvas for the screen's pixel density and returns its context, scaled to CSS pixels. */
export function fitCanvas(canvas, width, height) {
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const w = Math.max(1, Math.round(width * dpr)), h = Math.max(1, Math.round(height * dpr));
  if (canvas.width !== w) canvas.width = w;
  if (canvas.height !== h) canvas.height = h;
  const ctx = canvas.getContext("2d");
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  return ctx;
}

/* ---------------------------------------------------------------- overlay */
export const MARK_FLOATS = 9;
const RING = 1, LINE = 2, LABEL = 3;
// Styles (crates/silbot-wasm/src/app.rs `overlay`): 0 selection, 1 hover, 2 acting, 3 caution, 4 danger,
// 5 neutral, 6 port number.
const styleOf = (style, c) => [
  { stroke: c.accent, width: 2.5 },
  { stroke: c.text2, width: 1.5 },
  { stroke: c.accent, width: 3.5, halo: true },
  { stroke: c.suspect, width: 2.5 },
  { stroke: c.danger, width: 2.5 },
  { stroke: c.text, width: 1.5 },
  { stroke: c.text2, width: 1 },
][style] ?? { stroke: c.text, width: 1.5 };

function arrowHead(ctx, x1, y1, x2, y2, size) {
  const a = Math.atan2(y2 - y1, x2 - x1);
  ctx.beginPath();
  ctx.moveTo(x2, y2);
  ctx.lineTo(x2 - size * Math.cos(a - 0.45), y2 - size * Math.sin(a - 0.45));
  ctx.lineTo(x2 - size * Math.cos(a + 0.45), y2 - size * Math.sin(a + 0.45));
  ctx.closePath();
  ctx.fill();
}

/** Draws the engine's marks (`SilbotApp.overlay()`: nine floats each) and returns how many it drew. */
export function drawOverlay(ctx, width, height, marks, colors) {
  ctx.clearRect(0, 0, width, height);
  ctx.lineCap = "round";
  ctx.lineJoin = "round";
  const n = Math.floor(marks.length / MARK_FLOATS);
  // Lines first, rings over them, labels on top.
  for (const pass of [LINE, RING, LABEL]) {
    for (let i = 0; i < n; i++) {
      const o = i * MARK_FLOATS;
      if (marks[o] !== pass) continue;
      const x = marks[o + 1], y = marks[o + 2], style = marks[o + 5];
      const s = styleOf(style, colors);
      ctx.strokeStyle = s.stroke;
      ctx.fillStyle = s.stroke;
      ctx.lineWidth = s.width;
      if (pass === RING) {
        const r = marks[o + 3];
        ctx.setLineDash(marks[o + 6] ? [5, 4] : []);
        if (s.halo) {
          ctx.save();
          ctx.globalAlpha = 0.22;
          ctx.lineWidth = s.width + 6;
          ctx.beginPath(); ctx.arc(x, y, r, 0, Math.PI * 2); ctx.stroke();
          ctx.restore();
        }
        ctx.beginPath(); ctx.arc(x, y, r, 0, Math.PI * 2); ctx.stroke();
      } else if (pass === LINE) {
        const x2 = marks[o + 3], y2 = marks[o + 4];
        ctx.setLineDash(marks[o + 6] ? [6, 5] : []);
        ctx.beginPath(); ctx.moveTo(x, y); ctx.lineTo(x2, y2); ctx.stroke();
        if (marks[o + 7]) { ctx.setLineDash([]); arrowHead(ctx, x, y, x2, y2, 9); }
      } else {
        const text = String(Math.round(marks[o + 6]));
        const small = style === 6;
        ctx.setLineDash([]);
        ctx.font = `${small ? 600 : 650} ${small ? 10 : 11}px system-ui, sans-serif`;
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        // A halo in the canvas colour keeps a number readable on any sphere.
        ctx.lineWidth = 3;
        ctx.strokeStyle = colors.canvas;
        ctx.strokeText(text, x, y);
        ctx.fillStyle = small ? colors.text2 : colors.text;
        ctx.fillText(text, x, y);
      }
    }
  }
  ctx.setLineDash([]);
  return n;
}

/* -------------------------------------------------------------- view cube */
const FACES = [
  { n: [1, 0, 0], label: "X", name: "right" }, { n: [-1, 0, 0], label: "", name: "left" },
  { n: [0, 1, 0], label: "Y", name: "top" }, { n: [0, -1, 0], label: "", name: "bottom" },
  { n: [0, 0, 1], label: "Z", name: "back" }, { n: [0, 0, -1], label: "", name: "front" },
];
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const unit = (a) => { const l = Math.hypot(...a) || 1; return a.map((v) => v / l); };

/** The cube's faces as seen from the camera (`theta`, `phi` of `SilbotApp.camera()`), nearest last:
 *  `[{ face, points: [[x, y] × 4], center: [x, y] }]` in the canvas's CSS pixels. */
export function cubeFaces(theta, phi, size) {
  const d = [Math.sin(phi) * Math.sin(theta), Math.cos(phi), Math.sin(phi) * Math.cos(theta)]; // towards the eye
  const right = unit(cross([-d[0], -d[1], -d[2]], [0, 1, 0]));
  const up = cross(right, [-d[0], -d[1], -d[2]]);
  const half = size * 0.27, mid = size / 2;
  const project = (p) => [mid + dot(p, right) * half, mid - dot(p, up) * half];
  const out = [];
  for (const face of FACES) {
    const facing = dot(face.n, d);
    if (facing <= 0.02) continue;
    // The two axes that span the face.
    const axes = [0, 1, 2].filter((i) => face.n[i] === 0);
    const corner = (a, b) => { const p = [...face.n]; p[axes[0]] = a; p[axes[1]] = b; return p; };
    out.push({ face, facing, points: [corner(-1, -1), corner(1, -1), corner(1, 1), corner(-1, 1)].map(project), center: project(face.n) });
  }
  return out.sort((a, b) => a.facing - b.facing);
}

export function drawViewCube(canvas, theta, phi, colors, hover = null) {
  const size = canvas.clientWidth || 48;
  const ctx = fitCanvas(canvas, size, size);
  ctx.clearRect(0, 0, size, size);
  ctx.lineJoin = "round";
  for (const { face, facing, points, center } of cubeFaces(theta, phi, size)) {
    ctx.beginPath();
    points.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
    ctx.closePath();
    ctx.fillStyle = hover === face.name ? colors.accentWeak : colors.surface2;
    ctx.globalAlpha = 1;
    ctx.fill();
    ctx.strokeStyle = colors.border;
    ctx.lineWidth = 1;
    ctx.stroke();
    if (face.label && facing > 0.3) {
      ctx.fillStyle = colors.text2;
      ctx.font = "600 9px system-ui, sans-serif";
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.fillText(face.label, center[0], center[1]);
    }
  }
}

/** The face of the cube under a point of its canvas, or null. */
export function cubeFaceAt(canvas, theta, phi, x, y) {
  const faces = cubeFaces(theta, phi, canvas.clientWidth || 48).reverse();
  const inside = (pts) => {
    let sign = 0;
    for (let i = 0; i < pts.length; i++) {
      const [x1, y1] = pts[i], [x2, y2] = pts[(i + 1) % pts.length];
      const c = (x2 - x1) * (y - y1) - (y2 - y1) * (x - x1);
      if (c !== 0) { if (sign && Math.sign(c) !== sign) return false; sign = Math.sign(c); }
    }
    return true;
  };
  return faces.find((f) => inside(f.points))?.face ?? null;
}

/* ------------------------------------------------------------- local view */
/** The 12 neighbour cells of a particle, in its own frame: ports 9–11 (behind, −Z) on the left, the
 *  hexagon of ports 0–5 around it in the middle, ports 6–8 (ahead, +Z) on the right. A free cell is an
 *  accent ring, a cell held by a particle a filled disc, wall a square; the cell it moves to is ringed. */
export function drawLocalView(canvas, info, colors) {
  const width = canvas.clientWidth || 220, height = canvas.clientHeight || 92;
  const ctx = fitCanvas(canvas, width, height);
  ctx.clearRect(0, 0, width, height);
  if (!info) return;
  const byPort = new Map(info.neighbors.map((n) => [n.local, n]));
  const r = Math.min(9, height / 9);
  const cell = (port, x, y) => {
    const n = byPort.get(port);
    if (!n) return;
    ctx.setLineDash([]);
    ctx.lineWidth = 1.5;
    if (n.kind === "wall") {
      ctx.fillStyle = colors.wall;
      ctx.fillRect(x - r * 0.85, y - r * 0.85, r * 1.7, r * 1.7);
    } else if (n.kind === "particle") {
      ctx.fillStyle = colors.done;
      ctx.beginPath(); ctx.arc(x, y, r, 0, Math.PI * 2); ctx.fill();
    } else if (n.kind === "free") {
      ctx.fillStyle = colors.accentWeak;
      ctx.strokeStyle = colors.accent;
      ctx.beginPath(); ctx.arc(x, y, r, 0, Math.PI * 2); ctx.fill(); ctx.stroke();
    } else {
      ctx.strokeStyle = colors.text3;
      ctx.setLineDash([2, 2]);
      ctx.beginPath(); ctx.arc(x, y, r, 0, Math.PI * 2); ctx.stroke();
      ctx.setLineDash([]);
    }
    if (n.hole) {
      ctx.strokeStyle = colors.suspect;
      ctx.lineWidth = 1.5;
      ctx.beginPath(); ctx.arc(x, y, r + 2.5, 0, Math.PI * 2); ctx.stroke();
    }
    if (info.target_port === port) {
      ctx.strokeStyle = colors.accent;
      ctx.lineWidth = 2.5;
      ctx.beginPath(); ctx.arc(x, y, r + 3.5, 0, Math.PI * 2); ctx.stroke();
    }
    ctx.fillStyle = n.kind === "free" || n.kind === "outside" ? colors.text2 : colors.surface;
    ctx.font = "600 8.5px system-ui, sans-serif";
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillText(String(port), x, y + 0.5);
  };
  const cy = height / 2 - 4;
  const ring = r * 2.5;
  // In its plane: six ports around the particle, counted the way its chirality counts them.
  const cx = width / 2;
  ctx.fillStyle = colors[info.state_key] ?? colors.idle;
  ctx.beginPath(); ctx.arc(cx, cy, r * 0.8, 0, Math.PI * 2); ctx.fill();
  for (let p = 0; p < 6; p++) {
    const a = (p * Math.PI) / 3;
    cell(p, cx + ring * Math.cos(a), cy - ring * Math.sin(a));
  }
  // Out of its plane: three cells on each side.
  const side = (ports, x) => ports.forEach((p, i) => {
    const a = (i * 2 * Math.PI) / 3 + Math.PI / 2;
    cell(p, x + r * 1.5 * Math.cos(a), cy - r * 1.5 * Math.sin(a));
  });
  const offset = Math.min(width / 2 - r * 3.2, ring + r * 5);
  side([9, 10, 11], cx - offset);
  side([6, 7, 8], cx + offset);
  ctx.fillStyle = colors.text3;
  ctx.font = "9.5px system-ui, sans-serif";
  ctx.textAlign = "center";
  ctx.textBaseline = "alphabetic";
  ctx.fillText("behind", cx - offset, height - 3);
  ctx.fillText("its plane", cx, height - 3);
  ctx.fillText("ahead", cx + offset, height - 3);
}
