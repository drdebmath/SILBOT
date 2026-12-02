#!/usr/bin/env node
/* Generate the flowcharts from one set of chart definitions:

  docs/flowcharts.md   Mermaid charts (GitHub renders them), each followed by
                       the source of every function the chart names
  web/docs.html        the same charts as themed SVG in an interactive page
                       (web/docs.css, web/docs.js): every step explains itself,
                       steps that stand for a function show its source

Function source is copied out of the code, so a function shown is the
function that runs. A chart naming a function that no longer exists is an
error. Re-run after changing any function a chart names:

    node scripts/gen-flowcharts.mjs           # write both files
    node scripts/gen-flowcharts.mjs --check   # fail if either is out of date
*/
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const REPO_URL = "https://github.com/drdebmath/SILBOT/blob/main";

const SIM = "crates/silbot-core/src/sim.rs";
const AGENT = "crates/silbot-core/src/agent.rs";
const ENGINE = "crates/silbot-wasm/src/app.rs";
const APP = "web/app.js";
const OVERLAY = "web/overlay.js";
const PSIM = "crates/silbot-core/src/planar/sim.rs";
const PRULES = "crates/silbot-core/src/planar/rules.rs";

// ------------------------------------------------------------- helpers ----

const len = (s) => [...s].length;

/** Escape for HTML text (quote=false) or text and attributes (default). */
function esc(s, quote = true) {
  s = s.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");
  return quote ? s.replaceAll('"', "&quot;").replaceAll("'", "&#x27;") : s;
}

/** x with d (0 or 1) decimals, rounding exact ties to even (printf-style;
 *  toFixed rounds them up). Only a multiple of 1/2 (d = 0) or 1/4 (d = 1) can
 *  be a tie in binary. */
function fmt(x, d = 1) {
  const k = d === 0 ? 2 : 4;
  if (Number.isInteger(x * k) && !Number.isInteger((x * k) / 2)) {
    const t = x * 10 ** d;
    const lo = Math.floor(t);
    return ((lo % 2 === 0 ? lo : lo + 1) / 10 ** d).toFixed(d);
  }
  return x.toFixed(d);
}

// ---------------------------------------------------------------- charts ----
// Nodes sit on a hand-placed grid (col, row) so a drawing stays stable when a
// node is added. Kinds: entry (where the chart starts), step, decision, end
// (a finish), out (another way this pass ends). `func` = (file, function) when
// the step stands for a function. Nodes are listed in reading order, which is
// also the order of the guided tour.
//
// Edge routes: "auto" (straight when aligned; otherwise out of the source's
// side, across, and into the target's top or bottom), "elbow" (down out of
// the source, then across into the target's side), ("around", col) (out of
// the source's side, along a vertical line at `col`, into the target's side).
//
// Lanes are background bands grouping rows ("rows") or columns ("cols").


const node = (id, title, col, row, kind = "step", func = null, sub = null, desc = "") =>
  ({ id, title, col, row, kind, func, sub, desc });

const edge = (from, to, label = null, route = "auto") => ({ from, to, label, route });

const CHARTS = [
  {
    id: "tick",
    title: "One tick",
    short: "What the core does each time it advances",
    blurb:
      "Simulator::update(dt) is the whole run loop: the page (or the command-line tool) calls it again and " +
      "again. Each call moves the clock by dt, injects particles when the fill is due, moves the particles " +
      "under the chosen scheduler, and then runs the optional checks. Nothing else changes the simulation.",
    notes: [
      "With the default settings only the middle column is live: no communication, no trapped scan, no queue, no completion check. That path is the one recorded in fixtures/ and checked bit for bit.",
      "The order of the steps is part of the behaviour: injection comes before movement, and a particle that just arrived can solidify in the same tick.",
      "The page calls update with dt at most 0.05 s, several times per frame at high speeds, so timers stay accurate.",
    ],
    lanes: ["rows", [["Clock and injection", 0, 2], ["Move the particles", 3, 7], ["After the moves", 8, 12]]],
    nodes: [
      node("upd", "Advance one tick", 1, 0, "entry", [SIM, "update"], "update(dt)",
        "The only entry point of a run. It adds dt to the simulated time and then does everything below, in this order."),
      node("fill", "Auto-fill due?", 1, 1, "decision", null, "spawn_timer ≥ spawn_interval",
        "While auto-fill is on and there is a funnel, a timer counts up. When it reaches the injection interval it is reset and every funnel injects once."),
      node("inj", "Inject at every funnel", 2, 1, "step", [SIM, "inject_particle"], "inject_particle(funnel)",
        "A new particle appears in the funnel's mouth. If the mouth is taken, the particle there is pushed first (chart 3)."),
      node("comm", "Do particles talk?", 1, 2, "decision", null, "communication ≠ implicit",
        "With local messages or circuits, one communication round runs per tick, before anyone moves."),
      node("round", "Run a communication round", 0, 2, "step", [SIM, "run_auto_communication_round"], null,
        "Each particle sends one byte to each neighbour. With circuits, the pins are joined into circuits and a beep reaches every particle of its circuit."),
      node("sched", "Continuous time?", 1, 3, "decision", null, "scheduler",
        "The continuous scheduler animates every moving particle a little each tick. The discrete schedulers move whole cells, one round per tick."),
      node("disc", "Run one scheduler round", 2, 3, "step", [SIM, "step_discrete"], "step_discrete()",
        "Sequential, synchronous, weak or strong asynchronous: who is activated, and how conflicts are settled (chart 6)."),
      node("adv", "Advance every moving particle", 1, 4, "step", [AGENT, "advance_phase"], "advance_phase(dt, speed)",
        "Each particle that is expanding or contracting moves its phase forward; idle and solidified ones are left alone (chart 2)."),
      node("hand", "Hand the cell over", 1, 5, "step", null, "old cell → target cell",
        "When a particle finishes expanding, the lattice forgets it at its old cell and records it at the cell it moved to."),
      node("idle", "Idle with nowhere to go?", 1, 6, "decision", [SIM, "can_move_further_for_agent"], "is_idle && !can_move_further",
        "Asked of every particle that is idle after this tick: is any cell its rule could ever take still cavity?"),
      node("mk", "Solidify it", 0, 6, "step", [SIM, "make_solid"], "make_solid(id)",
        "The particle becomes wall where it stands and leaves the active list (chart 5)."),
      node("after", "The moves of this tick are done", 1, 7, "step", null, null,
        "Whatever the scheduler, the particles now stand where this tick leaves them. The optional checks follow."),
      node("trap", "Trapped scan due?", 1, 8, "decision", null, "detect_trapped",
        "Optional. Every scan interval, look for an idle particle that no push can ever free."),
      node("scan", "Solidify one stranded particle", 2, 8, "step", [SIM, "scan_for_stranded_agent"], null,
        "At most one per scan, the deepest first, so a blocked region freezes from the bottom up."),
      node("queue", "Solidify queue waiting?", 1, 9, "decision", null, "after Force solidify",
        "Force solidify (or the end of the run) queues every remaining particle, bottom-up."),
      node("drain", "Solidify the next in the queue", 0, 9, "step", [SIM, "process_solidify_queue"], null,
        "One particle per queue interval turns into wall, so the end of a run can be watched."),
      node("auto", "Finish by itself?", 1, 10, "decision", null, "auto_complete",
        "Optional. Is the cavity full, or is every funnel blocked and every particle trapped?"),
      node("chk", "Check whether the run is complete", 2, 10, "step", [SIM, "check_simulation_complete"], null,
        "If so: remove the funnels, queue the remaining particles, and mark the run complete once the queue is empty."),
      node("conn", "Connectivity checked?", 1, 11, "decision", null, "connectivity ≠ unchecked",
        "With a connectivity policy, the connected components of the particle system are counted after every tick."),
      node("cnt", "Count the components", 0, 11, "step", [SIM, "refresh_connectivity_telemetry"], null,
        "A split of the particle system is recorded as a disconnection event."),
      node("end", "Tick done", 1, 12, "end", null, "the caller draws, or calls again",
        "The page draws a frame; the command-line tool calls update again until its step count is reached."),
    ],
    edges: [
      edge("upd", "fill"), edge("fill", "inj", "yes"), edge("fill", "comm", "no"), edge("inj", "comm", null, "elbow"),
      edge("comm", "round", "yes"), edge("comm", "sched", "no"), edge("round", "sched", null, "elbow"),
      edge("sched", "disc", "no"), edge("sched", "adv", "yes"), edge("adv", "hand"), edge("hand", "idle"),
      edge("idle", "mk", "yes"), edge("idle", "after", "no"), edge("mk", "after", null, "elbow"), edge("disc", "after", null, "elbow"),
      edge("after", "trap"), edge("trap", "scan", "yes"), edge("trap", "queue", "no"), edge("scan", "queue", null, "elbow"),
      edge("queue", "drain", "yes"), edge("queue", "auto", "no"), edge("drain", "auto", null, "elbow"),
      edge("auto", "chk", "yes"), edge("auto", "conn", "no"), edge("chk", "conn", null, "elbow"),
      edge("conn", "cnt", "yes"), edge("conn", "end", "no"), edge("cnt", "end", null, "elbow"),
    ],
  },
  {
    id: "particle",
    title: "A particle's cycle",
    short: "Idle, expanding, contracting, and the end as wall",
    blurb:
      "A particle is an amoebot: it occupies one cell while idle and two while it moves. A move is an expansion " +
      "into the target cell followed by a contraction out of the old one. A particle with no move left " +
      "solidifies and becomes part of the wall.",
    notes: [
      "The page draws the expansion as a stretch from the old cell to the target and the contraction as a squeeze into the target: this is render_pose.",
      "A fall runs five times faster than the base speed, a sideways move 1.2 times (both can be changed under Movement).",
      "Under a discrete scheduler a move is committed in one step: the particle is never caught half-way.",
    ],
    lanes: ["rows", [["Idle", 0, 1], ["Moving", 2, 5], ["The end", 6, 6]]],
    nodes: [
      node("born", "Injected at a funnel", 1, 0, "entry", [SIM, "create_agent_at"], "create_agent_at(x, y, z)",
        "A new particle draws its channel and its two preferred directions from the seeded generator, then waits, contracted."),
      node("wait", "Idle: contracted in one cell", 1, 1, "step", null, "state = Contracted",
        "It holds one cell. In continuous time it moves only when the particle behind pushes it; under a discrete scheduler, when it is activated."),
      node("can", "Any move left?", 2, 1, "decision", [SIM, "can_move_further_for_agent"], null,
        "Checked for every idle particle each tick: is a cell below, beside or along the trench still cavity?"),
      node("exp", "Begin to expand", 1, 2, "step", [SIM, "begin_expansion"], "state = Expanding",
        "The target cell is reserved for it at once, so no other particle can take it. Its memory records the move."),
      node("phase", "Advance the phase", 1, 3, "step", [AGENT, "advance_phase"], "progress += dt · speed · multiplier",
        "Each tick adds to its progress. Nothing else happens until the progress reaches 1."),
      node("half", "Expansion complete?", 1, 4, "decision", null, "progress ≥ 1",
        "At 1 the particle's position becomes the target cell and the old cell is released."),
      node("con", "Contract into the target", 1, 5, "step", null, "state = Contracting",
        "The tail is pulled in. When this second half is complete the particle is idle again, one cell further."),
      node("pose", "Drawn stretched", 0, 3, "out", [AGENT, "render_pose"], "render_pose()",
        "For the picture only: a sphere stretched between the two cells while expanding, squeezed into the target while contracting."),
      node("solid", "Solidified: part of the wall", 2, 6, "end", [SIM, "make_solid"], "state = Solidified",
        "Its cell stops being cavity and becomes wall. The particle never moves again."),
    ],
    edges: [
      edge("born", "wait"), edge("wait", "can"), edge("can", "solid", "no"), edge("wait", "exp", "pushed or activated"),
      edge("exp", "phase"), edge("phase", "half"), edge("phase", "pose"), edge("half", "phase", "no", ["around", 1.72]),
      edge("half", "con", "yes"), edge("con", "wait", "idle again", ["around", -0.72]),
    ],
  },
  {
    id: "push",
    title: "The push chain",
    short: "How one injection moves a whole line of particles",
    blurb:
      "In continuous time nobody moves on its own. A funnel injection finds its mouth taken and pushes the " +
      "particle there; that particle chooses its move and, if the cell is taken, pushes the particle in it " +
      "first. The chain runs until someone finds a free cell, or until it meets a particle that cannot move.",
    notes: [
      "The chain is depth-first: the last particle of the chain starts to move first, and each one behind it follows into the cell that has just been reserved free.",
      "Every cell is visited at most once per injection (a generation stamp on the lattice), so a ring of particles cannot push itself forever.",
      "A particle found with no move left solidifies on the spot. This is how the fill grows from the bottom of the cavity.",
      "The page draws the chain of the selected particle as a dashed line through the particles it pushes.",
      "With the push order set to outward (push_order: outward, adapted from sohilthakur11/SILBOT-xx), the chain is planned first and only the pushed particle expands; each particle ahead starts once the one behind it is fully expanded toward it, and contractions run back from the free end.",
    ],
    lanes: ["rows", [["At the funnel", 0, 2], ["One link of the chain", 3, 8], ["Result", 9, 9]]],
    nodes: [
      node("inj", "Inject one particle", 1, 0, "entry", [SIM, "inject_particle"], "inject_particle(funnel)",
        "Called for every funnel when auto-fill is due, or once by the Inject button."),
      node("mouth", "Mouth of the funnel free?", 1, 1, "decision", null, "the cell above the rim node",
        "The mouth is the cell directly above the rim node the funnel stands on."),
      node("new1", "Create the particle there", 2, 1, "end", [SIM, "create_agent_at"], null,
        "The simple case: the particle appears in the mouth, idle. Nothing is pushed."),
      node("start", "Push the particle in the mouth", 1, 2, "step", [SIM, "trigger_push"], "trigger_push(blocking)",
        "Starts a new chain: a fresh visit stamp, then the first link."),
      node("link", "Idle, and not visited yet?", 1, 3, "decision", [SIM, "trigger_push_inner"], "trigger_push_inner(id)",
        "A particle that is already moving cannot be pushed, and a particle met twice in one chain would be a cycle."),
      node("fail", "The push fails", 0, 3, "out", null, "returns false",
        "Nothing moves at this link, and so nothing behind it either."),
      node("pick", "Choose its move", 1, 4, "step", [SIM, "find_move_target"], "find_move_target(agent)",
        "Fall, fall diagonally, crawl along the trench, or crawl sideways (chart 4)."),
      node("none", "A move exists?", 1, 5, "decision", null, null,
        "No move now may still mean a move later, when a neighbour has left."),
      node("stuck", "Solidify if it can never move", 0, 5, "out", [SIM, "make_solid"], "make_solid(id)",
        "If no cell its rule could take is cavity any more, the particle becomes wall. Either way the push fails here."),
      node("occ", "Target held by a particle?", 1, 6, "decision", null, "occupant(target)",
        "The chosen cell may be taken by another idle particle."),
      node("rec", "Push that particle first", 2, 6, "step", [SIM, "trigger_push_inner"], "the next link",
        "The same steps, one particle further along. When it returns, the cell is free only if that particle started to move."),
      node("free", "Is the target free now?", 1, 7, "decision", null, null,
        "If the particle ahead could not move, this one cannot either."),
      node("go", "Begin to expand into it", 1, 8, "step", [SIM, "begin_expansion"], "begin_expansion(…)",
        "The cell is reserved and the particle starts its move (chart 2). The push succeeded at this link."),
      node("new2", "Create the new particle above the mouth", 1, 9, "end", [SIM, "create_agent_at"], "and let it expand into the mouth",
        "Back at the funnel: the mouth is being vacated, so the new particle is created one cell above it and expands down into it."),
    ],
    edges: [
      edge("inj", "mouth"), edge("mouth", "new1", "yes"), edge("mouth", "start", "no"), edge("start", "link"),
      edge("link", "fail", "no"), edge("link", "pick", "yes"), edge("pick", "none"), edge("none", "stuck", "no"),
      edge("none", "occ", "yes"), edge("occ", "rec", "yes"), edge("occ", "go", "no", ["around", 0.3]), edge("rec", "free", null, "elbow"),
      edge("free", "go", "yes"), edge("free", "fail", "no", ["around", -0.72]), edge("go", "new2"),
    ],
  },
  {
    id: "move",
    title: "Choosing a move",
    short: "The rule every particle follows",
    blurb:
      "A particle sees only its neighbour cells. Its rule is a fixed order of preference: fall straight down; " +
      "else fall diagonally; else, on the top layers, crawl along the trench; else crawl sideways through the " +
      "cavity in its preferred direction, never straight back to the cell it came from.",
    notes: [
      "This is the rule of the original simulator, kept bit for bit under the default settings (find_move_target).",
      "With another orientation, memory, rule or connectivity setting, select_move_target applies the same order in the particle's own frame, with the memory it is allowed, and breaks ties by a coin when the rule is randomized.",
      "The two preferred directions are drawn once, at birth, from the seed.",
    ],
    lanes: ["rows", [["Fall", 0, 2], ["On the top layers", 3, 5], ["In the cavity", 6, 8]]],
    nodes: [
      node("in", "Choose a move", 1, 0, "entry", [SIM, "find_move_target"], "find_move_target(agent)",
        "Asked when the particle is pushed (continuous time) or activated (a discrete scheduler)."),
      node("down", "Cell straight below is cavity?", 1, 1, "decision", null, "(0, −1, 0)",
        "Gravity first: the cell directly under the particle."),
      node("fall", "Fall", 2, 1, "end", null, "fast: × fall multiplier",
        "It moves down one cell, at the falling speed."),
      node("diag", "A diagonal cell below is cavity?", 1, 2, "decision", null, "(0,−1,±1), (±1,−1,0)",
        "Four cells one layer down, tried in a fixed order."),
      node("dfall", "Fall diagonally", 2, 2, "end", null, "the first one that is cavity",
        "It moves down and sideways in one step."),
      node("top", "On the top two layers?", 1, 3, "decision", null, "y ≥ height − 2",
        "Up here the particle is on the rim, on its way from the funnel to the cavity's opening."),
      node("mid", "Off the middle line?", 0, 4, "decision", null, "x ≠ width / 2",
        "The trench runs along the middle of the block."),
      node("tx", "Step toward the middle", 0, 5, "end", null, "one cell in x, unless wall",
        "It moves one cell toward the trench line."),
      node("tz", "Step along the trench", 1, 5, "end", null, "one cell in +z, unless wall",
        "On the middle line it follows the trench to the cavity."),
      node("pref", "Try its preferred directions", 2, 6, "step", null, "±z first, then ±x",
        "Four sideways cells: its preferred z direction, the opposite one, its preferred x direction, the opposite one."),
      node("back", "Cavity, and not the cell it came from?", 2, 7, "decision", null, "≠ last_pos",
        "Never straight back: without this, a particle would shuttle between two cells."),
      node("crawl", "Crawl sideways", 1, 8, "end", null, "the first cell that qualifies",
        "It moves one cell sideways, at the sideways speed."),
      node("no", "No move", 2, 8, "out", null, "returns None",
        "The particle stays. If no cell of the rule is cavity at all, it will solidify (chart 5)."),
    ],
    edges: [
      edge("in", "down"), edge("down", "fall", "yes"), edge("down", "diag", "no"), edge("diag", "dfall", "yes"),
      edge("diag", "top", "no"), edge("top", "mid", "yes"), edge("top", "pref", "no"), edge("mid", "tx", "yes"),
      edge("mid", "tz", "no"), edge("pref", "back"), edge("back", "crawl", "yes"), edge("back", "no", "no"),
    ],
  },
  {
    id: "solid",
    title: "Solidification",
    short: "How a particle becomes wall, and how a run ends",
    blurb:
      "The cavity is filled by particles turning into wall. The usual way is local: an idle particle with no " +
      "possible move solidifies. Three optional mechanisms deal with particles that are stuck for other " +
      "reasons, and with the end of the run.",
    notes: [
      "A solidified particle changes the lattice: its cell is no longer cavity, so the rule of its neighbours changes too. This is why the fill proceeds layer by layer.",
      "A trapped particle still has cavity next to it, but every such cell is held by particles that cannot move either. Only the trapped scan finds it.",
      "Remove funnels and Force solidify are also buttons in the settings panel, under Start & seed.",
    ],
    lanes: ["rows", [["Each tick: nowhere to go", 0, 2], ["Optional: trapped", 3, 5], ["Optional: the end of the run", 6, 9]]],
    nodes: [
      node("idle", "An idle particle", 1, 0, "entry", [SIM, "update"], "in update(dt)",
        "Every idle particle is asked the same question each tick."),
      node("can", "Can it move further?", 1, 1, "decision", [SIM, "can_move_further_for_agent"], null,
        "Is any cell its rule could take still cavity: below, diagonally below, along the trench, or sideways?"),
      node("mk", "Make it solid", 1, 2, "step", [SIM, "make_solid"], "make_solid(id)",
        "Its cell stops being cavity and becomes wall; it leaves the active list; every tenth one is logged as a milestone."),
      node("stay", "It stays a particle", 2, 1, "out", null, null,
        "It waits for a push, or for its next activation."),
      node("scan", "Trapped scan", 1, 3, "entry", [SIM, "scan_for_stranded_agent"], "every trapped_scan_interval",
        "Runs only with Solidify trapped particles on."),
      node("trap", "Is it trapped?", 1, 4, "decision", [SIM, "check_trapped"], "check_trapped(id)",
        "A search over the push closure: from this particle, through the particles in the cells it could move to. Trapped if it reaches no free cell and no moving particle."),
      node("deep", "Solidify the deepest trapped one", 1, 5, "step", null, "one per scan",
        "The lowest trapped particle becomes wall, which may free or settle the ones above it at the next scan."),
      node("done", "Completion check", 1, 6, "entry", [SIM, "check_simulation_complete"], "with auto_complete",
        "Runs every tick with Finish by itself on."),
      node("full", "Cavity full, or all blocked and trapped?", 1, 7, "decision", null, null,
        "Either no cavity cell is left, or every funnel's mouth is blocked and every active particle is trapped."),
      node("rm", "Remove the funnels", 1, 8, "step", [SIM, "remove_funnels"], "remove_funnels()",
        "The funnels go and auto-fill stops."),
      node("force", "Queue every remaining particle", 2, 8, "step", [SIM, "force_solidify_all"], "force_solidify_all()",
        "All active particles are queued, the lowest first."),
      node("drain", "Solidify them one by one", 2, 9, "step", [SIM, "process_solidify_queue"], "every solidify_queue_interval",
        "One particle per interval, so the end of the run is visible."),
      node("end", "Run complete", 1, 9, "end", null, "simulation_complete",
        "Set once the queue is empty. The page shows Run ended."),
    ],
    edges: [
      edge("idle", "can"), edge("can", "mk", "no"), edge("can", "stay", "yes"), edge("scan", "trap"),
      edge("trap", "deep", "yes"), edge("done", "full"), edge("full", "rm", "yes"), edge("rm", "force"),
      edge("force", "drain"), edge("drain", "end"),
    ],
  },
  {
    id: "rounds",
    title: "Discrete schedulers",
    short: "Who acts in a round, and who wins a contested cell",
    blurb:
      "Under a discrete scheduler a tick is a round. A particle that is activated looks at its neighbour " +
      "cells, chooses a move by its rule and steps there in one go. The four schedulers differ in who is " +
      "activated together, and in whether they act on the same snapshot.",
    notes: [
      "The page plays a round as four beats when the speed is set per turn: who, look, decide, move.",
      "Sequential with the deterministic rule goes round the particles in creation order; with the randomized rule it draws the particle from the seed.",
      "Both asynchronous schedulers are fair: every particle is activated once before any is activated a second time.",
      "A funnel injects only into a free mouth here: a discrete round has no push chain.",
    ],
    lanes: ["rows", [["The round", 0, 1], ["Who acts, on what snapshot", 2, 3], ["One activation", 4, 8]]],
    nodes: [
      node("in", "Run one round", 1, 0, "entry", [SIM, "step_discrete"], "step_discrete()",
        "Called once per tick by update when the scheduler is not continuous."),
      node("which", "Which scheduler?", 1, 1, "decision", null, "scheduler",
        "Chosen under Scheduler in the settings."),
      node("seq", "Sequential: the next particle", 0, 2, "step", null, "one particle",
        "One particle per round, in turn. Everything it sees is current."),
      node("syn", "Synchronous: all, one snapshot", 1, 2, "step", null, "every particle",
        "All particles choose on the same frozen snapshot; then the moves are settled together."),
      node("asy", "Asynchronous: a fair subset", 2, 2, "step", [SIM, "select_fair_async_subset"], "about half, shuffled",
        "Strong: each particle looks and moves atomically, one after another. Weak: all of them look first, then move in a shuffled order."),
      node("con", "Two want the same cell?", 1, 3, "decision", null, "one snapshot, several movers",
        "The first contender wins, or a coin decides with the randomized rule. Under the weak asynchronous scheduler the same happens at move time: the one that moves later finds the cell taken."),
      node("lose", "The loser stays", 0, 3, "out", null, "conflict_aborts += 1",
        "It keeps its cell this round. The count is shown in the caption."),
      node("look", "Look and choose", 1, 4, "step", [SIM, "select_move_target"], "select_move_target(id)",
        "The rule of chart 4, in the particle's own frame and with the memory it is allowed; the target must be free."),
      node("has", "A move?", 1, 5, "decision", null, null,
        "No free target means the particle does not move this round."),
      node("split", "Would it split the system?", 1, 6, "decision", null, "connectivity = connected",
        "Checked only when the particles must stay connected."),
      node("rej", "The move is refused", 0, 6, "out", null, "connectivity_rejections += 1",
        "The particle stays where it is."),
      node("step", "Step to the target", 1, 7, "step", [SIM, "commit_discrete_move"], "commit_discrete_move(id, target)",
        "One whole cell at once: no expansion in progress is ever left between rounds."),
      node("sol", "Nowhere to go at all?", 2, 5, "decision", [SIM, "should_solidify_discrete"], null,
        "The same question as in continuous time."),
      node("mk", "Solidify", 2, 6, "step", [SIM, "make_solid"], "make_solid(id)",
        "The particle becomes wall (chart 5)."),
      node("end", "Round counted", 1, 8, "end", null, "scheduler_rounds += 1",
        "The round and its activations are added to the telemetry the status panel shows."),
    ],
    edges: [
      edge("in", "which"), edge("which", "seq", "sequential"), edge("which", "syn", "synchronous"), edge("which", "asy", "asynchronous"),
      edge("syn", "con"), edge("con", "lose", "yes"), edge("con", "look", "no"),
      edge("seq", "look", null, ["around", -0.72]), edge("asy", "look", "each in turn", ["around", 2.72]),
      edge("look", "has"), edge("has", "split", "yes"), edge("has", "sol", "no"),
      edge("split", "rej", "yes"), edge("split", "step", "no"), edge("sol", "mk", "yes"), edge("step", "end"),
      edge("mk", "end", null, "elbow"),
    ],
  },
  {
    id: "browser",
    title: "In the browser",
    short: "From the page to the core and back to the screen",
    blurb:
      "The page is plain HTML and JavaScript on the shared visual kit; the simulation, the 3D scene, the " +
      "camera and the picking are Rust compiled to WebAssembly. One animation loop joins them: the page asks " +
      "the engine for a frame, and the engine says what changed.",
    notes: [
      "The engine holds no colour: every sphere names a slot of a palette, and the page fills the palette from the design tokens at the start and after every theme change.",
      "Rings, arrows and numbers are not 3D geometry. The engine projects them to screen pixels and the page draws them on a 2D canvas over the scene, so they stay crisp at any zoom.",
      "The same core runs in the command-line tool; scripts/check-wasm-parity.mjs compares the two bit for bit.",
    ],
    lanes: ["rows", [["Start", 0, 2], ["Every frame", 3, 8], ["When something changed", 9, 9]]],
    nodes: [
      node("start", "Load the page", 1, 0, "entry", [APP, "start"], "web/app.js",
        "Reads the link, builds the settings panel from its schema, loads the WebAssembly package and starts the engine on the canvas."),
      node("mount", "Start the engine", 1, 1, "step", [ENGINE, "mount_app"], "start_app(canvas, seed)",
        "Builds the simulator, the WebGL2 renderer and the camera, and listens to the canvas: drag orbits, right-drag pans, the wheel zooms, a click picks."),
      node("pal", "Fill the scene's palette", 2, 1, "step", [APP, "applyPalette"], "tokens → set_palette",
        "The page reads the colour tokens and hands them to the shader. A theme change does this again, and the scene fades over a quarter of a second."),
      node("apply", "Apply the settings", 1, 2, "step", [ENGINE, "build_config"], "apply_settings(json)",
        "The settings panel's values become the core's SimConfig; a new run is built from it."),
      node("frame", "Animation frame", 1, 3, "entry", [APP, "frame"], "frame(ts)",
        "Called by the browser about 60 times a second."),
      node("tick", "Advance by the time passed", 1, 4, "step", [ENGINE, "tick"], "app.frame(ts)",
        "Wall-clock time since the last frame, times the playback speed, is how much simulated time to run."),
      node("turns", "A turn at a time?", 1, 5, "decision", null, "discrete scheduler, speed per turn",
        "The speed menu offers seconds per turn when the scheduler is discrete."),
      node("beat", "Run one round, replay it as beats", 2, 5, "step", [ENGINE, "begin_turn"], "who · look · decide · move",
        "The round is run at once; the engine keeps the state before it and shows the four beats over the turn's duration."),
      node("upd", "Call the core", 1, 6, "step", [ENGINE, "sim_update"], "Simulator::update(dt)",
        "In steps of at most 0.05 s, several per frame at high speeds (chart 1)."),
      node("draw", "Draw the 3D scene", 1, 7, "step", [ENGINE, "render_frame"], "instanced WebGL2",
        "Structure, solidified particles, funnels, particles, bonds and marks: a handful of instanced draw calls."),
      node("over", "Draw the 2D marks", 1, 8, "step", [OVERLAY, "drawOverlay"], "#overlay2d",
        "Selection ring, acting ring, arrows, orientation gizmos and particle numbers, projected by the engine."),
      node("sync", "Update the page", 1, 9, "end", [APP, "syncRun"], "status, legend, inspector, caption",
        "Only when the engine reported a change: the run state, the selection, the caption or the log."),
    ],
    edges: [
      edge("start", "mount"), edge("mount", "pal"), edge("mount", "apply"), edge("apply", "frame"), edge("frame", "tick"),
      edge("tick", "turns"), edge("turns", "beat", "yes"), edge("turns", "upd", "no"), edge("beat", "draw", null, "elbow"),
      edge("upd", "draw"), edge("draw", "over"), edge("over", "sync"), edge("sync", "frame", "next frame", ["around", -0.72]),
    ],
  },
  {
    id: "planar",
    title: "The planar model",
    short: "One scheduler event of LESC or CHLE (web/planar.html)",
    blurb:
      "The paper model of D'Angelo et al. (AAMAS 2020) on the triangular lattice, a separate mode from the 3D " +
      "demo (adapted from sohilthakur11/SILBOT-xx). A fair adversary activates every particle once per pass, in " +
      "a seeded random order. A particle looks at the 19 nodes within two hops, in its own frame, and its " +
      "algorithm's rules decide one expansion or contraction. Asynchronously the Act comes at a later turn, " +
      "on what may by then be a stale view.",
    notes: [
      "Exterior awareness is given by the simulator: a flood fill from outside the configuration labels every empty node a hole node (in) or exterior (out). A particle reads only the labels inside its view.",
      "A round ends when every particle has had its turn: a Look that decides nothing, or an Act. The page reports each round in words.",
      "The connectivity check is Theorem 5.1's invariant, tested after every move; a break is counted, not prevented. No tested run has broken it (docs/chle.md, section 5).",
      "Every run is reproducible from its seed: the command-line tool (silbot run SPEC) and this page give the same final status (scripts/check-wasm-parity.mjs).",
    ],
    lanes: ["rows", [["Scheduler", 0, 3], ["Look", 4, 7], ["Act", 8, 10]]],
    nodes: [
      node("event", "One scheduler event", 1, 0, "entry", [PSIM, "step"], "step()",
        "Each call is one Look or one Act of one particle; the replay bar counts these events."),
      node("pass", "Has every particle had a turn?", 1, 1, "decision", null, "end of the pass",
        "A pass is one fair activation of every particle, in a shuffled order."),
      node("quiet", "Would no particle act?", 2, 1, "decision", [PSIM, "is_quiescent"], "is_quiescent()",
        "No action is pending and no rule fires for anyone: nothing will ever change again. The round limit is checked here too."),
      node("end", "The run ends", 3, 1, "end", null, "then checked against Theorem 5.1",
        "The verdict: are the holes compacted, and do the contracted particles form a team of one to three mutually adjacent leaders?"),
      node("order", "A fresh fair order", 2, 2, "step", null, "rng.shuffle(order)",
        "The seeded generator (SplitMix64) shuffles the particles for the next pass."),
      node("pick", "The next particle in the order", 1, 3, "step", null, "order[order_pos]",
        "The adversary's choice: which particle is activated now."),
      node("pending", "Holding a committed action?", 1, 4, "decision", null, "asynchronous only",
        "Asynchronously a Look and its Act are two events; the particle carries the decision between them."),
      node("delay", "Does the adversary delay it?", 2, 4, "decision", null, "Act delay k",
        "With an act delay k, each Act is deferred with probability k/(k+1), so views get staler."),
      node("later", "Keep it for a later turn", 3, 4, "out", null, null,
        "The particle stays committed; another particle may move meanwhile."),
      node("look", "Look: its 2-hop view", 1, 5, "step", [PSIM, "view_of"], "19 nodes, in its own frame",
        "Each node as contracted, expanded, hole node or exterior, rotated and mirrored into the particle's own frame."),
      node("rule", "Apply LESC or CHLE", 1, 6, "step", [PRULES, "analyse"], "analyse(view, algo, contract)",
        "An expanded particle contracts if its target is empty; a contracted one follows Algorithm 1 (LESC) or 2 (CHLE)."),
      node("fires", "Does a rule fire?", 1, 7, "decision", null, null,
        "The inspector on the page shows the rule that fired, or why none did."),
      node("idle", "Done for this round", 0, 7, "out", [PSIM, "mark_done"], "mark_done(i)",
        "Nothing to do now. Once every particle is done, the round closes and is recorded."),
      node("seq", "Sequential scheduler?", 1, 8, "decision", null, "Look + Act atomic",
        "Sequentially the particle acts at once, on the view it just took."),
      node("commit", "Commit; act at its next turn", 0, 8, "out", null, "pending = action",
        "Asynchronously the decision waits for the particle's next activation."),
      node("act", "Act on the configuration as it is now", 2, 8, "step", [PSIM, "act"], "act(i, pending)",
        "An expansion is blocked if the edge is already taken from the other side; a contraction if its target is now occupied. Either way the particle stays as it was."),
      node("check", "Still connected?", 2, 9, "step", [PSIM, "check_invariants"], "check_invariants()",
        "Theorem 5.1: occupied and semi-occupied nodes stay connected. A break is counted, with the first event that caused it."),
      node("done", "Done for this round", 2, 10, "end", [PSIM, "mark_done"], "mark_done(i)",
        "The particle has had its turn; when all have, the round is recorded with its moves in words."),
    ],
    edges: [
      edge("event", "pass"), edge("pass", "quiet", "yes"), edge("pass", "pick", "no"),
      edge("quiet", "end", "yes"), edge("quiet", "order", "no"), edge("order", "pick"),
      edge("pick", "pending"), edge("pending", "delay", "yes"), edge("pending", "look", "no"),
      edge("delay", "later", "yes"), edge("delay", "act", "no"),
      edge("look", "rule"), edge("rule", "fires"), edge("fires", "idle", "no"), edge("fires", "seq", "yes"),
      edge("seq", "act", "yes"), edge("seq", "commit", "no"),
      edge("act", "check"), edge("check", "done"),
    ],
  },
];

// -------------------------------------------------------- source extraction --

const reEscape = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const lstrip = (s) => s.replace(/^\s+/, "");

/** Return [first line number, source] of function `name` in `file`, with the
 *  doc comments above it. Relies on the formatter putting a function's closing
 *  brace at the indentation of its first line. */
function extract(file, name) {
  const lines = fs.readFileSync(path.join(ROOT, file), "utf-8").split(/\r?\n/); // CRLF on a Windows checkout
  const start = file.endsWith(".rs")
    ? new RegExp(`^\\s*(pub(\\([a-z]+\\))? )?(const )?fn ${reEscape(name)}\\b`)
    : new RegExp(`^\\s*(export )?(async )?(function )?${reEscape(name)}\\s*\\(.*\\)\\s*\\{\\s*$`);
  for (let i = 0; i < lines.length; i++) {
    if (!start.test(lines[i])) continue;
    const indent = lines[i].slice(0, lines[i].length - lstrip(lines[i]).length);
    let first = i;
    while (first > 0 && /^\s*(\/\/\/|#\[)/.test(lines[first - 1])) first--;
    for (let j = i; j < lines.length; j++) {
      if (lines[j] === indent + "}") {
        const body = lines.slice(first, j + 1).map((l) => (l.startsWith(indent) ? l.slice(indent.length) : l));
        return [first + 1, body.join("\n")];
      }
    }
    break;
  }
  console.error(`gen-flowcharts: function \`${name}\` not found in ${file}`);
  process.exit(1);
}

// ------------------------------------------------------ syntax highlighting --

const KEYWORDS = {
  rust: new Set(("as break const continue crate dyn else enum fn for if impl in let loop match mod move mut pub " +
    "ref return self Self static struct super trait type unsafe use where while true false").split(" ")),
  js: new Set(("async await break case catch class const continue default delete do else export extends false " +
    "finally for from function if import in instanceof let new null of return static super switch " +
    "this throw true try typeof undefined var void while").split(" ")),
};
const TOKEN = new RegExp([
  String.raw`(?<comment>//[^\n]*|/\*[\s\S]*?\*/)`,
  String.raw`(?<string>"(?:\\.|[^"\\])*"|\`(?:\\.|[^\`\\])*\`|'(?:\\.|[^'\\\n])'|(?<=[\s(,=:])'(?:\\.|[^'\\\n])*')`,
  String.raw`(?<attr>#\[[^\]\n]*\])`,
  String.raw`(?<number>\b\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?(?:f64|f32|u8|u16|u32|u64|usize|i32|i64)?\b)`,
  String.raw`(?<macro>\b[a-z_][a-z0-9_]*!)`,
  String.raw`(?<ident>\b[A-Za-z_][A-Za-z0-9_]*\b)`,
].join("|"), "g");
const TOKEN_CLASS = { comment: "com", string: "str", attr: "attr", number: "num", macro: "fn" };

/** Source as HTML lines with token classes (kw, ty, fn, str, num, com, attr). */
function highlight(src, lang) {
  const tokens = [];
  let pos = 0;
  for (const m of src.matchAll(TOKEN)) {
    if (m.index > pos) tokens.push([null, src.slice(pos, m.index)]);
    const text = m[0];
    const kind = Object.keys(m.groups).find((k) => m.groups[k] !== undefined);
    let cls = TOKEN_CLASS[kind] ?? null;
    const end = m.index + text.length;
    if (kind === "ident") {
      if (KEYWORDS[lang].has(text) || (lang === "rust" && ["Some", "None", "Ok", "Err"].includes(text))) {
        cls = "kw";
      } else if (/[A-Z]/.test(text[0])) {
        cls = "ty";
      } else if (src.slice(end, end + 1) === "(") {
        cls = "fn";
      }
    }
    tokens.push([cls, text]);
    pos = end;
  }
  tokens.push([null, src.slice(pos)]);
  const lines = [];
  let current = [];
  for (const [cls, text] of tokens) {
    text.split("\n").forEach((part, k) => {
      if (k) {
        lines.push(current.join(""));
        current = [];
      }
      if (part) {
        const e = esc(part, false);
        current.push(cls ? `<span class="${cls}">${e}</span>` : e);
      }
    });
  }
  lines.push(current.join(""));
  return lines;
}

// ---------------------------------------------------------------- layout ----

const COL = 280, ROW = 94;
const CARD_MIN = 176, CARD_MAX = 252;
let LEFT_PAD = 0.78;   // columns of room left of column 0; set per chart by place()
const TOP_PAD = 30;    // room above row 0 for column-lane labels
const CHAR = 6.9;      // average px per character of a 13 px semibold title
const SUB_CHAR = 6.6;  // 11.5 px monospace

function wrap(text, limit) {
  const words = text.split(/\s+/).filter(Boolean);
  const lines = [];
  let cur = "";
  for (const w of words) {
    if (cur && len(cur) + 1 + len(w) > limit) {
      lines.push(cur);
      cur = w;
    } else {
      cur = `${cur} ${w}`.trim();
    }
  }
  if (cur) lines.push(cur);
  return lines;
}

const xcol = (col) => 40 + (col + LEFT_PAD) * COL;
const yrow = (row, top) => top + row * ROW + ROW / 2;
const isBus = (e) => Array.isArray(e.route);

/** Room left of column 0: enough for a route bus there, else a margin. */
function leftPad(chart) {
  const buses = chart.edges.filter((e) => isBus(e) && e.route[1] < 0).map((e) => e.route[1]);
  return buses.length ? -Math.min(...buses) + 0.5 : 0.56;
}

function place(chart) {
  LEFT_PAD = leftPad(chart);
  const top = chart.lanes[0] === "cols" ? TOP_PAD : 12;
  const placed = {};
  for (const n of chart.nodes) {
    const title = wrap(n.title, 26);
    const sub = n.sub !== null ? n.sub : n.func ? `${n.func[1]}()` : null;
    const textW = Math.max(...title.map((t) => len(t) * CHAR), ...(sub ? [len(sub) * SUB_CHAR] : []));
    // 40 px icon column + 18 px right padding, and room for the </> badge.
    const w = Math.min(CARD_MAX + (n.func ? 28 : 0), Math.max(CARD_MIN, textW + 58 + (n.func ? 30 : 0)));
    const h = 22 + 17 * title.length + (sub ? 17 : 0);
    placed[n.id] = { ...n, sub, lines: title, cx: xcol(n.col), cy: yrow(n.row, top), hw: w / 2, hh: Math.max(26, h / 2) };
  }
  return [placed, top];
}

/** SVG path through `points` with rounded corners. */
function rounded(points, r = 10) {
  const f = (x, y) => `${fmt(x)},${fmt(y)}`;
  if (points.length < 3) return "M" + points.map(([x, y]) => f(x, y)).join(" L");
  const d = [`M${f(...points[0])}`];
  for (let i = 0; i + 2 < points.length; i++) {
    const [x0, y0] = points[i], [x1, y1] = points[i + 1], [x2, y2] = points[i + 2];
    const l1 = Math.max(1e-6, Math.abs(x1 - x0) + Math.abs(y1 - y0));
    const l2 = Math.max(1e-6, Math.abs(x2 - x1) + Math.abs(y2 - y1));
    const rr = Math.min(r, l1 / 2, l2 / 2);
    const ax = x1 - (x1 - x0) / l1 * rr, ay = y1 - (y1 - y0) / l1 * rr;
    const bx = x1 + (x2 - x1) / l2 * rr, by = y1 + (y2 - y1) / l2 * rr;
    d.push(`L${f(ax, ay)} Q${f(x1, y1)} ${f(bx, by)}`);
  }
  d.push(`L${f(...points[points.length - 1])}`);
  return d.join(" ");
}

/** Polyline from card a to card b, and where its label goes. */
function route(a, b, how) {
  if (how === "elbow") {
    const x1 = a.cx, y1 = a.cy + a.hh;
    const x2 = b.cx + (a.cx > b.cx ? b.hw : -b.hw);
    return [[[x1, y1], [x1, b.cy], [x2, b.cy]], [x1, (y1 + b.cy) / 2]];
  }
  if (Array.isArray(how)) {
    const bx = xcol(how[1]);
    const s = bx > a.cx ? 1 : -1;
    const pts = [[a.cx + s * a.hw, a.cy], [bx, a.cy], [bx, b.cy], [b.cx + s * b.hw, b.cy]];
    return [pts, [bx, (a.cy + b.cy) / 2]];
  }
  if (Math.abs(a.cx - b.cx) < 1) {            // same column
    const s = b.cy > a.cy ? 1 : -1;
    const y1 = a.cy + s * a.hh, y2 = b.cy - s * b.hh;
    return [[[a.cx, y1], [b.cx, y2]], [a.cx, (y1 + y2) / 2]];
  }
  if (Math.abs(a.cy - b.cy) < 1) {            // same row
    const s = b.cx > a.cx ? 1 : -1;
    const x1 = a.cx + s * a.hw, x2 = b.cx - s * b.hw;
    return [[[x1, a.cy], [x2, b.cy]], [(x1 + x2) / 2, a.cy]];
  }
  const s = b.cx > a.cx ? 1 : -1;             // out of the side, across, into top/bottom
  const v = b.cy > a.cy ? 1 : -1;
  const x1 = a.cx + s * a.hw;
  const y2 = b.cy - v * b.hh;
  return [[[x1, a.cy], [b.cx, a.cy], [b.cx, y2]], [(x1 + b.cx) / 2, a.cy]];
}

function tone(label) {
  if (!label) return "plain";
  const head = label.split(/\s+/).filter(Boolean)[0].toLowerCase();
  return head === "yes" ? "yes" : head === "no" ? "no" : "plain";
}

// Each kind's icon is a small copy of its classic flowchart shape (the same
// shapes the Mermaid version uses): oval = start or finish, rectangle = step,
// diamond = question, slanted box = another way this pass ends.
const OVAL = '<rect x="-7.5" y="-4.5" width="15" height="9" rx="4.5" class="ic-bg"/>';
const ICONS = {
  entry: OVAL,
  step: '<rect x="-7" y="-4.8" width="14" height="9.6" rx="1" class="ic-bg"/>',
  decision: '<path d="M0,-7.2 L7.2,0 L0,7.2 L-7.2,0 Z" class="ic-bg"/>',
  end: OVAL,
  out: '<path d="M-4.3,-4.8 H8 L4.3,4.8 H-8 Z" class="ic-bg"/>',
};

function svgChart(chart) {
  const [P, top] = place(chart);
  const maxCol = Math.max(...chart.nodes.map((n) => n.col));
  const maxRow = Math.max(...chart.nodes.map((n) => n.row));
  const rightBus = Math.max(...chart.edges.filter(isBus).map((e) => e.route[1]), maxCol);
  const width = Math.trunc(xcol(Math.max(maxCol, rightBus) + 0.5) + 40);
  const height = Math.trunc(top + (maxRow + 1) * ROW + 24);
  const out = [`<svg viewBox="0 0 ${width} ${height}" data-width="${width}" data-height="${height}" ` +
    `role="img" aria-label="${esc(chart.title)} flowchart">`];
  out.push("<defs>" + ["plain", "yes", "no", "hot"].map((t) =>
    `<marker id="ah-${chart.id}-${t}" viewBox="0 0 10 10" refX="8.5" refY="5" markerWidth="6.5" ` +
    `markerHeight="6.5" orient="auto-start-reverse"><path d="M1,1 L9,5 L1,9 Z" class="ah ah-${t}"/></marker>`).join("") + "</defs>");

  const [axis, bands] = chart.lanes;
  out.push('<g class="lanes">');
  bands.forEach(([label, a, b], k) => {
    const alt = k % 2 ? " alt" : "";
    if (axis === "rows") {
      const y0 = top + a * ROW + 4, y1 = top + (b + 1) * ROW - 4;
      out.push(`<rect class="lane${alt}" x="12" y="${y0}" width="${width - 24}" height="${y1 - y0}" rx="14"/>`);
      out.push(`<text class="lane-label" x="28" y="${y0 + 20}">${esc(label.toUpperCase())}</text>`);
    } else {
      const x0 = xcol(a) - COL / 2 + 8, x1 = xcol(b) + COL / 2 - 8;
      out.push(`<rect class="lane${alt}" x="${fmt(x0, 0)}" y="8" width="${fmt(x1 - x0, 0)}" height="${height - 16}" rx="14"/>`);
      out.push(`<text class="lane-label" x="${fmt(x0 + 16, 0)}" y="28">${esc(label.toUpperCase())}</text>`);
    }
  });
  out.push("</g>");

  out.push('<g class="edges">');
  const chips = [];
  for (const e of chart.edges) {
    const a = P[e.from], b = P[e.to];
    const [pts, [lx, ly]] = route(a, b, e.route);
    const t = tone(e.label);
    out.push(`<path class="edge e-${t}" data-from="${e.from}" data-to="${e.to}" d="${rounded(pts)}" ` +
      `marker-end="url(#ah-${chart.id}-${t})" data-tone="${t}"/>`);
    if (e.label) {
      const w = 7 * len(e.label) + 16;
      chips.push(`<g class="chip c-${t}" data-from="${e.from}" data-to="${e.to}">` +
        `<rect x="${fmt(lx - w / 2)}" y="${fmt(ly - 10)}" width="${w}" height="20" rx="10"/>` +
        `<text x="${fmt(lx)}" y="${fmt(ly + 0.5)}" dominant-baseline="middle">${esc(e.label)}</text></g>`);
    }
  }
  out.push("</g>");

  out.push('<g class="nodes">');
  chart.nodes.forEach((node0, i) => {
    const step = i + 1;
    const p = P[node0.id];
    const { cx: x, cy: y, hw, hh } = p;
    const label = p.lines.join(" ");
    out.push(`<g class="node k-${p.kind}${p.func ? " has-code" : ""}" data-id="${p.id}" ` +
      `tabindex="0" role="button" aria-label="Step ${step}: ${esc(label)}">`);
    out.push(`<rect class="card" x="${fmt(x - hw)}" y="${fmt(y - hh)}" width="${fmt(2 * hw)}" height="${fmt(2 * hh)}" rx="12"/>`);
    out.push(`<rect class="bar" x="${fmt(x - hw)}" y="${fmt(y - hh + 10)}" width="4" height="${fmt(2 * hh - 20)}" rx="2"/>`);
    out.push(`<g class="icon" transform="translate(${fmt(x - hw + 22)},${fmt(y)})">${ICONS[p.kind]}</g>`);
    const tx = x - hw + 40;
    const lines = p.lines.length + (p.sub ? 1 : 0);
    const ty = y - (lines - 1) * 8.5;
    p.lines.forEach((line, k) => {
      out.push(`<text class="title" x="${fmt(tx)}" y="${fmt(ty + 17 * k)}" dominant-baseline="middle">${esc(line)}</text>`);
    });
    if (p.sub) {
      out.push(`<text class="sub" x="${fmt(tx)}" y="${fmt(ty + 17 * p.lines.length)}" dominant-baseline="middle">${esc(p.sub)}</text>`);
    }
    if (p.func) {
      out.push(`<g class="code-tag" transform="translate(${fmt(x + hw - 18)},${fmt(y - hh + 13)})"><rect x="-12" y="-8" width="24" height="16" rx="5"/>` +
        `<text x="0" y="0.5" dominant-baseline="middle">&lt;/&gt;</text></g>`);
    }
    out.push("</g>");
  });
  out.push("</g>");
  out.push('<g class="chips">' + chips.join("") + "</g>");
  out.push("</svg>");
  return out.join("\n");
}

// ---------------------------------------------------------------- outputs ---

function functionsOf(chart) {
  const seen = new Set(), out = [];
  for (const n of chart.nodes) {
    if (n.func && !seen.has(n.func.join("\0"))) {
      seen.add(n.func.join("\0"));
      out.push(n.func);
    }
  }
  return out;
}

const mermaidText = (text) => text.replaceAll('"', "#quot;").replaceAll("<", "&lt;").replaceAll(">", "&gt;");

function mermaid(chart) {
  const [P] = place(chart);
  const shapes = { entry: ["([", "])"], end: ["([", "])"], out: ["[/", "/]"], step: ["[", "]"], decision: ["{", "}"] };
  const out = ["```mermaid", "flowchart TD",
    "    classDef k_entry fill:#e8eefd,stroke:#2f5bea,color:#111,stroke-width:1.5px",
    "    classDef k_step fill:#ffffff,stroke:#9aa1ad,color:#111",
    "    classDef k_decision fill:#fff4dc,stroke:#d18b00,color:#111",
    "    classDef k_end fill:#e3f6e8,stroke:#1f9d55,color:#111,stroke-width:1.5px",
    "    classDef k_out fill:#f1f2f5,stroke:#9aa1ad,color:#333"];
  const [axis, bands] = chart.lanes;
  bands.forEach(([label, a, b], k) => {
    const members = chart.nodes.filter((n) => {
      const v = axis === "rows" ? n.row : n.col;
      return a <= v && v <= b;
    });
    if (!members.length) return;
    out.push(`    subgraph lane${k}["${mermaidText(label)}"]`);
    for (const n of members) {
      const [s, e] = shapes[n.kind];
      const sub = P[n.id].sub;
      const text = mermaidText(n.title) + (sub ? `<br/><small>${mermaidText(sub)}</small>` : "");
      out.push(`        ${n.id}${s}"${text}"${e}`);
    }
    out.push("    end");
  });
  for (const n of chart.nodes) out.push(`    class ${n.id} k_${n.kind}`);
  for (const e of chart.edges) {
    const arrow = e.label ? ` -- "${mermaidText(e.label)}" --> ` : " --> ";
    out.push(`    ${e.from}${arrow}${e.to}`);
  }
  out.push("```");
  return out.join("\n");
}

function markdown() {
  const out = [
    "# Flowcharts",
    "",
    "How the SILBOT simulator runs, as flowcharts, each followed by the source of every function",
    "it names. The interactive version is [`web/docs.html`](../web/docs.html): every step",
    "explains itself, steps marked `</>` open their code, and a guided tour walks through each chart.",
    "",
    "> Generated by [`scripts/gen-flowcharts.mjs`](../scripts/gen-flowcharts.mjs). The code blocks",
    "> are copied from the source files, so edits made here are overwritten. Re-run the script",
    "> after changing any function a chart names.",
    "",
    "## Contents",
    "",
  ];
  CHARTS.forEach((c, i) => {
    const anchor = `${i + 1}. ${c.title}`.toLowerCase().replace(/[^a-z0-9 -]/g, "").replaceAll(" ", "-");
    out.push(`${i + 1}. [${c.title}](#${anchor}) — ${c.short}`);
  });
  CHARTS.forEach((c, i) => {
    out.push("", "---", "", `## ${i + 1}. ${c.title}`, "", c.blurb, "", mermaid(c), "");
    out.push(...c.notes.map((note) => `- ${note}`));
    const described = c.nodes.filter((n) => n.desc);
    if (described.length) {
      out.push("", "| Step | What happens |", "| --- | --- |");
      out.push(...described.map((n) => `| ${n.title} | ${n.desc} |`));
    }
    for (const [file, name] of functionsOf(c)) {
      const [line, src] = extract(file, name);
      const lang = file.endsWith(".rs") ? "rust" : "js";
      out.push("", `\`${name}\` — [\`${file}:${line}\`](../${file}#L${line})`, "", "```" + lang, src, "```");
    }
  });
  return out.join("\n") + "\n";
}

const PAGE = `<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8">
  <meta name="viewport" content="width=device-width, initial-scale=1.0">
  <title>How it works · SILBOT Simulator</title>
  <meta name="description" content="Interactive flowcharts of the SILBOT simulator's Rust core, with the source of every step.">
  <!-- Generated by scripts/gen-flowcharts.mjs; edits here are overwritten. -->
  <script>
    (() => {
      let t = "system";
      try { t = localStorage.getItem("silbot-theme") || "system"; } catch {}
      if (t !== "system") document.documentElement.dataset.theme = t;
    })();
  </script>
  <link rel="stylesheet" href="kit/tokens.css">
  <link rel="stylesheet" href="kit/chrome.css">
  <link rel="stylesheet" href="styles.css">
  <link rel="stylesheet" href="docs.css">
</head>
<body class="docs">
  <header class="docs-bar">
    <a class="btn" href="../" title="Back to the simulator"><span data-icon="logo" data-size="20"></span><span class="brand-name">SILBOT</span></a>
    <span class="crumb">How it works</span>
    <span class="spacer"></span>
    <button id="theme" class="btn" title="Theme" aria-label="Theme"><span data-icon="moon"></span></button>
    <a class="btn outline open-sim" href="../"><span data-icon="play" data-size="14"></span>Open the simulator</a>
  </header>
  <div class="docs-main">
    <nav class="docs-nav" aria-label="Charts">
      <a class="sim-card" href="../">
        <span class="sim-card-icon" data-icon="play" data-size="16"></span>
        <span><span class="sim-card-title">Open the simulator</span><span class="sim-card-sub">Run the particles these charts describe</span></span>
      </a>
      <div class="nav-title">Flowcharts</div>
      __NAV__
      <div class="nav-title">Legend</div>
      <ul class="legend-list">
        <li><svg width="18" height="18" viewBox="-9 -9 18 18" class="k-entry">__IC_ENTRY__</svg>Oval: where the chart starts</li>
        <li><svg width="18" height="18" viewBox="-9 -9 18 18" class="k-step">__IC_STEP__</svg>Rectangle: a step</li>
        <li><svg width="18" height="18" viewBox="-9 -9 18 18" class="k-decision">__IC_DECISION__</svg>Diamond: a question with branches</li>
        <li><svg width="18" height="18" viewBox="-9 -9 18 18" class="k-end">__IC_END__</svg>Oval: the run or cycle finishes</li>
        <li><svg width="18" height="18" viewBox="-9 -9 18 18" class="k-out">__IC_OUT__</svg>Slanted box: another way this pass ends</li>
        <li><span class="tag">&lt;/&gt;</span>Opens the function's code</li>
      </ul>
      <p class="nav-foot">Generated from the source: the code shown is the code that runs.</p>
    </nav>
    <main class="docs-content">
__CHARTS__
    </main>
    <aside id="detail" class="docs-detail" aria-live="polite">
      <div class="detail-empty">
        <div class="detail-empty-title">Click any step</div>
        <p>to see what it does and, for steps marked <span class="tag">&lt;/&gt;</span>, the code behind it. Or take the guided tour.</p>
      </div>
      <div class="detail-body" hidden>
        <div class="detail-head">
          <span id="d_kind" class="kind-chip"></span>
          <span class="spacer"></span>
          <div class="tour-ctl">
            <button id="d_prev" class="btn small" title="Previous step (←)" aria-label="Previous step"><span data-icon="chevron" data-size="14" class="flip"></span></button>
            <span id="d_pos" class="num"></span>
            <button id="d_next" class="btn small" title="Next step (→)" aria-label="Next step"><span data-icon="chevron" data-size="14"></span></button>
          </div>
          <button id="d_close" class="btn small" title="Close (Esc)" aria-label="Close"><span data-icon="close" data-size="14"></span></button>
        </div>
        <h2 id="d_title"></h2>
        <div id="d_sub" class="detail-sub"></div>
        <p id="d_desc"></p>
        <div id="d_links" class="detail-links"></div>
        <section id="d_code" hidden>
          <div class="code-head"><span id="d_file"></span><span class="spacer"></span>
            <button id="d_copy" class="btn small outline">Copy</button>
            <a id="d_github" class="btn small outline" target="_blank" rel="noopener">GitHub</a></div>
          <pre class="code"><code id="d_src"></code></pre>
        </section>
      </div>
    </aside>
  </div>
  <script id="doc-data" type="application/json">__DATA__</script>
  <script type="module" src="docs.js"></script>
</body>
</html>
`;

function page() {
  const nav = [], sections = [], data = { repo: REPO_URL, charts: {} };
  CHARTS.forEach((c, i) => {
    const k = i + 1;
    nav.push(`<a class="nav-item" href="#${c.id}" data-chart="${c.id}"><span class="nav-num">${k}</span>` +
      `<span><span class="nav-name">${esc(c.title)}</span><span class="nav-short">${esc(c.short)}</span></span></a>`);
    const notes = c.notes.map((n) => `<li>${esc(n)}</li>`).join("");
    sections.push(
      `<section class="chart" data-chart="${c.id}" hidden>` +
      `<div class="chart-head"><div><div class="eyebrow">Chart ${k} of ${CHARTS.length}</div><h1>${esc(c.title)}</h1>` +
      `<p class="blurb">${esc(c.blurb)}</p></div></div>` +
      `<div class="stage-wrap"><div class="stage" tabindex="0" aria-label="Chart canvas: drag or scroll to move, Ctrl + scroll to zoom">${svgChart(c)}</div>` +
      `<div class="stage-tools">` +
      `<button class="btn primary small tour-start"><span data-icon="play" data-size="13"></span>Guided tour</button>` +
      `<span class="stage-hint">Click a step for details · drag or scroll to move · Ctrl + scroll to zoom</span>` +
      `<button class="btn small" data-zoom="out" title="Zoom out (−)" aria-label="Zoom out"><span data-icon="minus" data-size="15"></span></button>` +
      `<span class="zoom-level num">100%</span>` +
      `<button class="btn small" data-zoom="in" title="Zoom in (+)" aria-label="Zoom in"><span data-icon="plus" data-size="15"></span></button>` +
      `<button class="btn small" data-zoom="fit" title="Fit (F)" aria-label="Fit"><span data-icon="fit" data-size="15"></span></button>` +
      `</div></div>` +
      `<details class="notes" open><summary>Notes</summary><ul>${notes}</ul></details></section>`
    );
    const [P] = place(c);
    const chart = { title: c.title, order: c.nodes.map((n) => n.id), nodes: {} };
    for (const n of c.nodes) {
      const labels = {};
      for (const e of c.edges) if (e.from === n.id && e.label) labels[e.to] = e.label;
      const entry = {
        title: n.title, sub: P[n.id].sub, kind: n.kind, desc: n.desc,
        out: c.edges.filter((e) => e.from === n.id).map((e) => e.to),
        in: c.edges.filter((e) => e.to === n.id).map((e) => e.from),
        labels,
      };
      if (n.func) {
        const [file, name] = n.func;
        const [line, src] = extract(file, name);
        entry.code = { name, path: file, line, source: src, html: highlight(src, file.endsWith(".rs") ? "rust" : "js") };
      }
      chart.nodes[n.id] = entry;
    }
    data.charts[c.id] = chart;
  });
  let text = PAGE;
  for (const k of Object.keys(ICONS)) text = text.replaceAll(`__IC_${k.toUpperCase()}__`, () => ICONS[k]);
  const json = JSON.stringify(data).replaceAll("</", "<\\/");
  return text.replace("__NAV__", () => nav.join("\n      ")).replace("__CHARTS__", () => sections.join("\n"))
    .replace("__DATA__", () => json);
}

function main() {
  const outputs = { "docs/flowcharts.md": markdown(), "web/docs.html": page() };
  const check = process.argv.includes("--check");
  const stale = [];
  for (const [file, text] of Object.entries(outputs)) {
    const full = path.join(ROOT, file);
    const current = fs.existsSync(full) ? fs.readFileSync(full, "utf-8").replace(/\r\n/g, "\n") : null; // CRLF on a Windows checkout
    if (check) {
      if (current !== text) stale.push(file);
    } else {
      fs.writeFileSync(full, text);
      console.log(`wrote ${file}`);
    }
  }
  if (stale.length) {
    console.log("out of date: " + stale.join(", ") + " (run node scripts/gen-flowcharts.mjs)");
    process.exit(1);
  }
  if (check) console.log("flowcharts are up to date");
}

main();
