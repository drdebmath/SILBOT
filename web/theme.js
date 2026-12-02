/* SILBOT: the 3D scene's colours, read from the design tokens (web/kit/tokens.css).
 *
 * The WebGL2 shader holds a palette of 32 slots (crates/silbot-wasm/src/scene.rs `Slot`); every sphere
 * names a slot, never a colour. This file fills the slots from the tokens, in the same order, at the
 * start and after every theme change, so the scene follows light and dark like the rest of the page. */
import { readTokens } from "./kit/shell.js";

/** One entry per palette slot, in slot order: [name, token]. */
export const PALETTE = [
  ["canvas", "--canvas"],          // 0: clear colour and fog
  ["structure", "--x-structure"],  // 1: the block
  ["wall", "--x-wall"],            // 2: cavity wall
  ["rim", "--x-rim"],              // 3: top rim (a funnel can be placed there)
  ["cut", "--x-cut"],              // 4: cut edge
  ["cavity", "--x-cavity"],        // 5: unfilled cavity cell
  ["solid", "--x-solid"],          // 6: solidified particle
  ["idle", "--s-idle"],            // 7: particle, idle
  ["moving", "--s-moving"],        // 8: particle, moving
  ["held", "--s-held"],            // 9: particle, trapped
  ["done", "--s-done"],            // 10: neighbour cell held by a particle
  ["accent", "--accent"],          // 11: selection, free neighbour cell
  ["home", "--n-home"],            // 12: funnel
  ["safe", "--e-safe"],            // 13: a funnel can go here
  ["danger", "--e-danger"],        // 14: a funnel would be removed
  ["suspect", "--e-suspect"],      // 15: hole boundary
  ["light1", "--light-1"], ["light2", "--light-2"], ["light3", "--light-3"], ["light4", "--light-4"],
  ["light5", "--light-5"], ["light6", "--light-6"], ["light7", "--light-7"], ["light8", "--light-8"],
  ["text", "--text"],              // 24
];
export const PALETTE_SLOTS = 32;

let probe = null;
/** Any CSS colour as `[r, g, b]` in 0..1 (the browser parses it, so no colour syntax is assumed here). */
export function toRgb(value) {
  probe ??= document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  probe.canvas.width = probe.canvas.height = 1;
  probe.clearRect(0, 0, 1, 1);
  probe.fillStyle = value;
  probe.fillRect(0, 0, 1, 1);
  const [r, g, b] = probe.getImageData(0, 0, 1, 1).data;
  return [r / 255, g / 255, b / 255];
}

/** The tokens of the palette as they compute now: `{ name: value }`. */
export const readPalette = () => readTokens(Object.fromEntries(PALETTE));

/** The palette as the flat `rgb` array the scene takes (`SilbotApp.set_palette`). */
export function paletteFloats(tokens = readPalette()) {
  const out = new Float32Array(PALETTE_SLOTS * 3).fill(0.5);
  PALETTE.forEach(([name], slot) => out.set(toRgb(tokens[name]), slot * 3));
  return out;
}

/** The tokens the 2D overlay, the view cube and the inspector's local view draw with. */
export const readMarks = () => readTokens({
  canvas: "--canvas", surface: "--surface-solid", surface2: "--surface-2", border: "--border-strong",
  text: "--text", text2: "--text-2", text3: "--text-3", accent: "--accent", accentWeak: "--accent-weak",
  accentText: "--accent-text", idle: "--s-idle", moving: "--s-moving", held: "--s-held", done: "--s-done",
  wall: "--x-wall", solid: "--x-solid", suspect: "--e-suspect", danger: "--e-danger", home: "--n-home",
});
