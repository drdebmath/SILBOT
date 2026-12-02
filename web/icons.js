/* SILBOT: the kit's icons, with SILBOT's own glyphs added (its logo of three packed spheres, a funnel,
 * a drop for one injection, a cube for the structure view). Pages import the icons from here. */
import { registerIcons } from "./kit/icons.js";

registerIcons({
  logo: '<circle cx="8" cy="8.5" r="3.6"/><circle cx="16" cy="8.5" r="3.6"/><circle cx="12" cy="15.5" r="3.6"/>',
  funnel: '<path d="M4 5h16l-6 7.5V19l-4-2v-4.5z"/>',
  drop: '<path d="M12 3.5c3 4 5.5 6.8 5.5 10a5.5 5.5 0 0 1-11 0c0-3.2 2.5-6 5.5-10z"/>',
  cube: '<path d="m12 3 8 4.5v9L12 21l-8-4.5v-9z"/><path d="M4 7.5 12 12l8-4.5M12 12v9"/>',
});

export { icon, renderIcons } from "./kit/icons.js";
