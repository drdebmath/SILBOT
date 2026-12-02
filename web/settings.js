/* SILBOT: the settings, as one list (web/kit/settings-kit.js draws the panel from it).
 *
 * The keys are the fields of the core's `SimConfig` (docs/core-schema.md), so `readConfig()` is the
 * configuration `silbot-cli run` takes; the page adds only `preset` and `memory_bits`, which the engine
 * folds in (crates/silbot-wasm/src/app.rs `build_config`). Groups are the assumption axes of the Mobility
 * Matters survey, in the order every simulator shows them. */

const discrete = (v) => v.scheduler !== "continuous";
const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;

export const PRESETS = [
  ["default", "Empty block"],
  ["dual", "Two funnels"],
  ["multi", "Three funnels"],
  ["shaft", "Narrow shaft"],
  ["fill", "Fillable cavity (fills completely)"],
];
const SHAPES = {
  default_tunnel: "the undulating tunnel (no hole)",
  simply_connected_box: "a simply connected chamber (no hole)",
  hollow_ring: "a hollow ring around one pillar (1 hole)",
  multi_chamber_holes: "a chamber around two pillars (2 holes)",
};

export const TABS = [["setup", "Setup"], ["model", "Model"], ["timing", "Timing"]];

export const GROUPS = [
  { id: "start", label: "Start & seed", tab: "setup", slot: { id: "funnel_tools", className: "funnel-tools" },
    describe: (v) => (v.preset === "fill"
      ? "A one-cell-thick slab cut into the block, filled through one funnel on its top cell until no cavity cell is left (full common orientation)."
      : v.preset === "shaft"
      ? "A narrow shaft cut into the block, filled through one funnel."
      : `Particles enter through funnels on the top rim and fill ${SHAPES[v.shape] ?? "the cavity"}.`) },
  { id: "topology", label: "Space & topology", tab: "setup" },
  { id: "movement", label: "Movement", tab: "model" },
  { id: "frames", label: "Frames & orientation", tab: "model" },
  { id: "visibility", label: "Visibility & communication", tab: "model" },
  { id: "memory", label: "Memory & lights", tab: "model" },
  { id: "faults", label: "Faults", tab: "model", open: false },
  { id: "scheduler", label: "Scheduler", tab: "timing" },
];

export const SETTINGS = [
  /* ---- start ---- */
  { key: "preset", group: "start", label: "Scenario", kind: "select", value: "default", options: PRESETS,
    hint: "A ready-made start: where the funnels stand, and for the shaft its own cavity." },
  { key: "seed", group: "start", label: "Random seed", kind: "number", min: 1, max: 999999, step: 1, value: 42, dice: "Random seed",
    hint: "The same seed gives the same run, in the browser and in the command-line tool." },
  { key: "detect_trapped", group: "start", label: "Solidify trapped particles", kind: "switch", value: false,
    hint: "A scan finds an idle particle that no push can ever free, and turns it into wall.",
    note: (v) => (v.detect_trapped ? "One trapped particle is solidified per scan, deepest first." : "A trapped particle waits forever.") },
  { key: "trapped_scan_interval", group: "start", parent: "detect_trapped", label: "Scan every (s)", kind: "range", min: 0.05, max: 2, step: 0.05, value: 0.35,
    enabledBy: (v) => v.detect_trapped },
  { key: "auto_complete", group: "start", label: "Finish by itself", kind: "switch", value: false,
    hint: "When the cavity is full, or every funnel is blocked and every particle trapped, the funnels are removed and the remaining particles solidify.",
    enabledBy: (v) => v.preset !== "fill",
    note: (v) => (v.preset === "fill" ? "This scenario always finishes by itself: the cavity fills, then the particles left at the funnel solidify."
      : v.auto_complete ? "The run ends on its own." : "The run ends when the cavity is full and no particle is left.") },
  { key: "solidify_queue_interval", group: "start", label: "Solidify one every (s)", kind: "range", min: 0.01, max: 0.5, step: 0.01, value: 0.08, more: true,
    hint: "How fast the remaining particles turn into wall, bottom-up, after Force solidify or at the end." },

  /* ---- topology ---- */
  { key: "shape", group: "topology", label: "Cavity shape", kind: "select", value: "default_tunnel",
    options: [["default_tunnel", "Tunnel"], ["simply_connected_box", "Chamber, no hole"], ["hollow_ring", "Ring, 1 hole"], ["multi_chamber_holes", "Two pillars, 2 holes"]],
    enabledBy: (v) => v.preset !== "shaft",
    hint: "The target shape the particles fill. A hole is a pillar of wall the cavity goes around.",
    note: (v) => (v.preset === "shaft" ? "The shaft scenario brings its own cavity." : "") },
  { key: "connectivity", group: "topology", label: "Connectivity", kind: "select", value: "unchecked",
    options: [["unchecked", "Not checked"], ["connected", "Must stay connected"], ["may_disconnect", "May disconnect"]],
    hint: "Whether the particles must form one connected body.",
    note: (v) => ({
      unchecked: "Moves are never tested against connectivity.",
      connected: "A move that would split the particle system is refused.",
      may_disconnect: "Splits are allowed, and counted.",
    })[v.connectivity] },

  /* ---- movement ---- */
  { key: "agent_speed", group: "movement", label: "Particle speed", kind: "range", min: 0.2, max: 5, step: 0.1, value: 1.2,
    enabledBy: (v) => !discrete(v),
    hint: "How fast a particle expands and contracts in continuous time. Changes at once, without a new run.",
    note: (v) => (discrete(v) ? "A discrete scheduler moves a particle one cell per activation." : "") },
  { key: "spawn_interval", group: "movement", label: "Inject every (s)", kind: "range", min: 0.05, max: 2, step: 0.05, value: 0.3,
    hint: "Auto-fill puts one particle into every funnel at this interval. Changes at once, without a new run." },
  { key: "fall_multiplier", group: "movement", label: "Falling speed-up", kind: "range", min: 1, max: 10, step: 0.1, value: 5, more: true,
    hint: "A fall goes this many times faster than the base speed." },
  { key: "move_multiplier", group: "movement", label: "Sideways speed-up", kind: "range", min: 0.2, max: 5, step: 0.1, value: 1.2, more: true,
    hint: "A sideways move goes this many times faster than the base speed." },
  { key: "push_order", group: "movement", label: "Push chain", kind: "select", value: "simultaneous",
    options: [["simultaneous", "All at once (original)"], ["outward", "Outward, one at a time"]],
    enabledBy: (v) => !discrete(v),
    hint: "How a chain of particles pushed by a funnel starts to move. Outward: the route is found first, then each particle expands only once the one behind it is expanded toward it (after sohilthakur11/SILBOT-xx).",
    note: (v) => (discrete(v) ? "A discrete scheduler has no push chains." : {
      simultaneous: "As the original: every particle with a free cell starts at once, even mid-chain.",
      outward: "Expansions run outward from the funnel, contractions back from the free end.",
    }[v.push_order]) },

  /* ---- frames ---- */
  { key: "orientation", group: "frames", label: "Orientation", kind: "select", value: "full",
    options: [["full", "Common direction and chirality"], ["direction", "Common direction only"], ["chirality", "Common chirality only"], ["none", "Nothing in common"]],
    hint: "What the particles agree on about their 12 ports. The gizmo on a particle shows its own frame.",
    note: (v) => ({
      full: "Every particle numbers its ports the same way.",
      direction: "Port 0 points the same way for all; each has its own handedness.",
      chirality: "All count their ports in the same sense, from a private start.",
      none: "Each particle has a private rotation, handedness and side.",
    })[v.orientation] },

  /* ---- visibility & communication ---- */
  { key: "communication", group: "visibility", label: "Communication", kind: "select", value: "implicit",
    options: [["implicit", "None: occupancy only"], ["local", "Messages to neighbours"], ["circuits", "Reconfigurable circuits"]],
    hint: "A particle always sees which of its 12 neighbour cells are taken. It may also talk.",
    note: (v) => ({
      implicit: "Particles do not talk.",
      local: "One byte per neighbour and round.",
      circuits: "Bonded particles join pins into circuits; a beep reaches the whole circuit at once.",
    })[v.communication] },
  { key: "circuit_pins_per_edge", group: "visibility", parent: "communication", label: "Pins per bond", kind: "range", min: 1, max: 4, step: 1, value: 2,
    showIf: (v) => v.communication === "circuits" },
  { key: "pin_policy", group: "visibility", parent: "communication", label: "Pin configuration", kind: "select", value: "global_and_planar",
    options: [["global_and_planar", "Global and planar"], ["all_connected", "All pins joined"], ["isolated", "Every pin alone"]],
    showIf: (v) => v.communication === "circuits",
    hint: "How a particle joins its own pins: this decides which circuits form." },

  /* ---- memory ---- */
  { key: "memory", group: "memory", label: "Memory", kind: "select", value: "standard",
    options: [["standard", "Standard"], ["oblivious", "Oblivious"], ["constant_bits", "Constant, in bits"]],
    hint: "What a particle keeps between activations.",
    note: (v) => ({
      standard: "It remembers its last cell and two preferred directions.",
      oblivious: "It remembers nothing: each move is chosen from what it sees now.",
      constant_bits: `It keeps ${plural(v.memory_bits, "bit")}.`,
    })[v.memory] },
  { key: "memory_bits", group: "memory", parent: "memory", label: "Bits", kind: "range", min: 1, max: 16, step: 1, value: 4,
    showIf: (v) => v.memory === "constant_bits" },
  { key: "algorithm", group: "memory", label: "Rule", kind: "select", value: "deterministic",
    options: [["deterministic", "Deterministic"], ["randomized", "Randomized"]],
    hint: "How a particle chooses among the cells its rule allows.",
    note: (v) => (v.algorithm === "randomized" ? "Ties are broken by a coin, drawn from the seed." : "Ties are broken in a fixed order.") },

  /* ---- faults ---- */
  { key: "faults", group: "faults", label: "Faults", kind: "fixed", value: "none", local: true, text: "Not modelled here",
    hint: "Fixed: every particle is correct. No crash, no Byzantine particle, no adversary." },

  /* ---- scheduler ---- */
  { key: "scheduler", group: "scheduler", label: "Scheduler", kind: "select", value: "continuous",
    options: [["continuous", "Continuous time"], ["sequential", "Sequential"], ["synchronous", "Synchronous rounds"], ["weak_async", "Weak asynchronous"], ["strong_async", "Strong asynchronous"]],
    hint: "Who acts when. With a discrete scheduler the speed menu offers a turn at a time, in four beats.",
    note: (v) => ({
      continuous: "Particles move in continuous time, pushed along by the injections.",
      sequential: "One particle is activated per round, in turn.",
      synchronous: "All particles look at the same snapshot and move together.",
      weak_async: "A random subset acts on a snapshot that may be stale.",
      strong_async: "A random subset acts, each look and move atomic.",
    })[v.scheduler] },
];

export const schema = { TABS, GROUPS, SETTINGS };

/* The view: how the scene is drawn. Never part of the run, so never in the config or the link. */
export const VIEW_GROUPS = [
  { id: "structure", label: "Structure" },
  { id: "cutaway", label: "Cutaway" },
  { id: "marks", label: "Marks" },
];
export const VIEW_SETTINGS = [
  { key: "structure", group: "structure", label: "Block", kind: "select", value: "full",
    options: [["full", "Whole block"], ["shell", "Cavity walls only"], ["xray", "X-ray"], ["agents", "Particles only"]],
    hint: "How much of the block is drawn around the cavity (V cycles)." },
  { key: "cavity_markers", group: "structure", label: "Open cavity cells", kind: "switch", value: false,
    hint: "A small mark on every cavity cell not yet filled." },
  { key: "color_by", group: "structure", label: "Colour particles by", kind: "select", value: "state",
    options: [["state", "State"], ["channel", "Channel"], ["component", "Connected component"]],
    hint: "State: idle, moving, trapped. Channel: the colour a particle drew at birth. Component: the connected body it belongs to." },
  { key: "slice_x", group: "cutaway", label: "Across (X)", kind: "range", min: 0, max: 100, step: 1, value: 100,
    hint: "Cuts the block open: everything beyond this share of its width is hidden." },
  { key: "slice_y", group: "cutaway", label: "Height (Y)", kind: "range", min: 0, max: 100, step: 1, value: 100 },
  { key: "slice_z", group: "cutaway", label: "Depth (Z)", kind: "range", min: 0, max: 100, step: 1, value: 100 },
  { key: "labels", group: "marks", label: "Particle numbers", kind: "switch", value: true,
    hint: "Shown while there are at most 60 particles." },
  { key: "local_view", group: "marks", label: "Local view of the selection", kind: "switch", value: true,
    hint: "The 12 neighbour cells of the selected particle: free, held by a particle, or wall." },
  { key: "gizmos", group: "marks", label: "Orientation gizmos", kind: "switch", value: true,
    hint: "Three arms in the particle's own frame. A solid arm is shared by all particles, a dashed one is private." },
  { key: "circuits", group: "marks", label: "Circuits", kind: "switch", value: true,
    hint: "With reconfigurable circuits: a tube along each bond, coloured by circuit. A circuit that carried a beep glows." },
  { key: "holes", group: "marks", label: "Hole boundaries", kind: "switch", value: true,
    hint: "Cavity cells on the rim of a hole." },
  { key: "trapped", group: "marks", label: "Trapped particles", kind: "switch", value: true,
    hint: "A ring on every idle particle that no push can free." },
  { key: "conflicts", group: "marks", label: "Conflicts and pending looks", kind: "switch", value: true,
    hint: "A target cell that several particles wanted in the last tick: the cell is ringed, the winner's line is solid, the others' dashed. With the weak asynchronous scheduler, a ring on each particle that has looked and not yet acted." },
  { key: "bond_preview", group: "marks", label: "Bonds a move would break", kind: "switch", value: true,
    hint: "For the selected particle's pending move: a dashed red line to each neighbour that would no longer touch it." },
  { key: "pins", group: "marks", label: "Pin dots on the faces", kind: "switch", value: true,
    hint: "With reconfigurable circuits and a particle selected: a dot per pin on each of its 12 faces. Faint: free. Solid: bonded to a neighbour. Lit: its circuit carried a beep." },
  { key: "capsules", group: "marks", label: "Expanded particles as capsules", kind: "switch", value: true,
    hint: "A particle that has expanded spans two nodes: the capsule joins them, and a ghost marks the node it has reserved." },
];
export const viewSchema = { GROUPS: VIEW_GROUPS, SETTINGS: VIEW_SETTINGS };

/** Short names in links: `?funnels=2`-style keys stay readable. */
export const LINK_ALIASES = {
  scenario: "preset",
  inject: "spawn_interval",
  pins: "circuit_pins_per_edge",
  bits: "memory_bits",
};

/** Playback speeds: simulated seconds per second, and for the discrete schedulers seconds per turn. */
export const SPEEDS = [["0.25", "0.25×"], ["1", "1×"], ["3", "3×"], ["10", "10×"], ["25", "25×"], ["Infinity", "Max"]];
export const TURN_SPEEDS = [["turn:0.25", "0.25 s / turn"], ["turn:1", "1 s / turn"], ["turn:3", "3 s / turn"]];
export const DEFAULT_SPEED = "1";
