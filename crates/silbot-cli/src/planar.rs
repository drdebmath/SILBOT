//! Planar paper-model commands (D'Angelo et al., AAMAS 2020: LESC and CHLE).
//! Adapted from sohilthakur11/SILBOT-xx (commits dcc1d13 and 113bd3a).
//!
//!   silbot presets
//!   silbot show  SPEC [options]          every particle's view and eligible move
//!   silbot run   SPEC [options] [--json] [--trace FILE] [--rounds FILE] [--progress] [--final]
//!   silbot sweep SPEC --seeds A..B [options] [--json]
//!
//! SPEC: a preset name, `random:N,H,SEED`, `file:PATH` (ASCII art or q,r list),
//! or inline `q,r` coordinates. Each command is also available as
//! `silbot planar <command> ...`.

// Column headers are printed as literals so the table code reads like its output.
#![allow(clippy::print_literal)]

use std::collections::BTreeMap;
use std::process::ExitCode;

use silbot_core::planar::lattice::DIRS;
use silbot_core::planar::sim::{Options, PlanarSim, RoundStat, Status};
use silbot_core::planar::spec;
use silbot_core::planar::view::Cell;
use silbot_core::planar::{Algo, ContractRule, Sched, Walls};

pub const USAGE: &str = "\
usage:
  silbot presets
  silbot show  SPEC [options]
  silbot run   SPEC [options] [--json] [--trace FILE] [--rounds FILE] [--progress] [--final]
  silbot sweep SPEC --seeds A..B [options] [--json]
  (each also as `silbot planar <command> ...`)

SPEC     preset name | random:N,H,SEED | file:PATH | \"q,r q,r ...\"
         (file:PATH only as a command-line argument, never in a JSON request)
options  --algo chle|lesc            (default chle)
         --sched async|seq           (default async; both count Look and Act as separate
                                     events, and seq runs a particle's Act right after its Look)
         --seed N                    (default 1; orientations + schedule)
         --walls occupied|contracted (default occupied: what bounds a hole)
         --contract any-empty|in-only (default any-empty: when an expanded particle contracts)
         --delay K                   (async only, 0..=1000, default 0: defer each Act with prob. K/(K+1))
         --max-rounds N              (default 4n^2+100)
         --max-steps N               (default none: stop after exactly N scheduler events, each Look
                                     and each Act one event; in seq a run may stop between the two)
run      --trace FILE                every event, per-round status and final status as JSON
         --rounds FILE               per-round compaction status as CSV
         --progress                  print the per-round compaction status
         --final                     draw the final configuration
         --json                      print the final status as JSON";

struct Args {
    pos: Vec<String>,
    flags: BTreeMap<String, String>,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut pos = Vec::new();
    let mut flags = BTreeMap::new();
    let mut it = args.iter().cloned();
    while let Some(a) = it.next() {
        if let Some(name) = a.strip_prefix("--") {
            let boolean = matches!(name, "json" | "final" | "help" | "progress");
            let v = if boolean {
                "true".to_string()
            } else {
                it.next().ok_or(format!("--{name} needs a value"))?
            };
            flags.insert(name.to_string(), v);
        } else {
            pos.push(a);
        }
    }
    Ok(Args { pos, flags })
}

/// Load a SPEC. `file:PATH` is read only when `allow_files` is set, which only
/// command-line arguments do: a JSON request (the hub's runner) gets inline
/// specs only. Errors name the place in the text, never its contents.
fn load_spec(s: &str, allow_files: bool) -> Result<(Vec<(i32, i32)>, String), String> {
    if let Some(path) = s.trim_start().strip_prefix("file:") {
        if !allow_files {
            return Err("file: specs are accepted only as a command-line argument; \
                 send a preset, random:N,H,SEED, or inline q,r / ASCII text"
                .into());
        }
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let nodes = spec::parse(&text).map_err(|e| format!("{path}: {e}"))?;
        return Ok((nodes, s.to_string()));
    }
    Ok((spec::parse(s)?, s.to_string()))
}

fn options(a: &Args) -> Result<Options, String> {
    let get = |k: &str| a.flags.get(k).map(String::as_str);
    let algo = match get("algo") {
        None => Algo::Chle,
        Some(v) => Algo::parse(v).ok_or(format!("unknown --algo {v}"))?,
    };
    let mut o = Options::new(algo);
    if let Some(v) = get("sched") {
        o.sched = Sched::parse(v).ok_or(format!("unknown --sched {v}"))?;
    }
    if let Some(v) = get("seed") {
        o.seed = v.parse().map_err(|_| format!("bad --seed {v}"))?;
    }
    if let Some(v) = get("walls") {
        o.walls = Walls::parse(v).ok_or(format!("unknown --walls {v}"))?;
    }
    if let Some(v) = get("contract") {
        o.contract = ContractRule::parse(v).ok_or(format!("unknown --contract {v}"))?;
    }
    if let Some(v) = get("delay") {
        o.delay = v.parse().map_err(|_| format!("bad --delay {v}"))?;
    }
    if let Some(v) = get("max-rounds") {
        o.max_rounds = v.parse().map_err(|_| format!("bad --max-rounds {v}"))?;
    }
    if let Some(v) = get("max-steps") {
        o.max_steps = v.parse().map_err(|_| format!("bad --max-steps {v}"))?;
    }
    Ok(o)
}

fn draw(sim: &mut PlanarSim) -> String {
    let holes = sim.hole_set().clone();
    let semi = sim.semi_occupied();
    let parts = sim.particles().to_vec();
    let mut nodes: Vec<(i32, i32)> = parts.iter().map(|p| p.node).collect();
    nodes.extend(holes.iter().copied());
    let lookup = |h: (i32, i32)| {
        if let Some(p) = parts.iter().find(|p| p.node == h) {
            return Some(if p.exp.is_some() { 'e' } else { 'o' });
        }
        if holes.contains(&h) {
            return Some('*');
        }
        if semi.contains(&h) {
            return Some('+');
        }
        Some('.')
    };
    spec::render_art(nodes.into_iter(), lookup)
}

fn print_status(st: &Status) {
    println!("result       : {}", st.verdict());
    println!(
        "finished     : {:?} after {} events, {} rounds",
        st.finish, st.events, st.rounds
    );
    println!("particles    : {} ({} expanded)", st.particles, st.expanded);
    if st.contracted.len() <= 6 {
        println!(
            "leaders      : {:?} (in Π: {})",
            st.contracted, st.leaders_in_pi
        );
    } else {
        println!(
            "leaders      : {} contracted particles left (in Π: {})",
            st.contracted.len(),
            st.leaders_in_pi
        );
    }
    println!(
        "hole nodes   : {} (compacted: {})",
        st.in_nodes, st.compacted
    );
    println!(
        "connectivity : {} violation(s){}",
        st.violations,
        st.first_violation
            .as_ref()
            .map(|v| format!(", first at event {}: {}", v.event, v.what))
            .unwrap_or_default()
    );
    println!("moves        : {} expansions, {} contractions, {} blocked expansions, {} blocked contractions",
        st.expansions, st.contractions, st.blocked_expansions, st.blocked_contractions);
    if st.line9_anomalies > 0 {
        println!(
            "note         : line 9 saw >1 hole node {} time(s)",
            st.line9_anomalies
        );
    }
}

/// Per-round compaction status: moves in the round, then the configuration
/// when it ended.
fn print_rounds(rounds: &[RoundStat]) {
    println!(
        "\n{:>6} {:>7} | {:>6} {:>8} {:>7} | {:>10} {:>8} {:>10}",
        "round", "events", "expand", "contract", "blocked", "contracted", "expanded", "hole nodes"
    );
    for r in rounds {
        println!(
            "{:>6} {:>7} | {:>6} {:>8} {:>7} | {:>10} {:>8} {:>10}{}",
            r.round,
            r.events,
            r.expansions,
            r.contractions,
            r.blocked_expansions + r.blocked_contractions,
            r.contracted,
            r.expanded,
            r.in_nodes,
            if r.complete {
                ""
            } else {
                "  (stopped mid-round)"
            }
        );
    }
}

fn cmd_show(a: &Args) -> Result<(), String> {
    let spec_s = a.pos.get(1).ok_or("show needs SPEC")?;
    let (nodes, _) = load_spec(spec_s, true)?;
    let mut sim = PlanarSim::new(nodes, options(a)?)?;
    println!("legend: o contracted, e expanded, * hole (in), + semi-occupied, . exterior (out)");
    println!(
        "directions (global, axial q,r): {}",
        DIRS.iter()
            .enumerate()
            .map(|(i, d)| format!("{i}={d:?}"))
            .collect::<Vec<_>>()
            .join(" ")
    );
    println!("{}", draw(&mut sim));
    println!(
        "{:>3} {:>9}  {:<26} {:<5} {:<4} {}",
        "p", "node", "neighbours d0..d5 (global)", "conn", "inΠ", "decision"
    );
    for i in 0..sim.particles().len() {
        let p = sim.particles()[i].clone();
        let an = sim.analyse(i);
        // neighbour labels in GLOBAL order for readability
        let v = sim.view_of(i);
        let labels: String = (0..6u8)
            .map(|g| v.nb(p.orient.to_local_dir(g)).letter())
            .map(|c| c.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        let dec = match an.decision {
            None => format!("stay — {}", an.reason),
            Some(d) => match d.action {
                silbot_core::planar::rules::LocalAction::Expand(l) => {
                    format!("expand d{} — {}", p.orient.to_global_dir(l), an.reason)
                }
                silbot_core::planar::rules::LocalAction::Contract => {
                    format!("contract — {}", an.reason)
                }
            },
        };
        println!(
            "{:>3} {:>9}  {:<26} {:<5} {:<4} {}",
            i,
            format!("{:?}", p.node),
            labels,
            an.connected,
            an.in_pi,
            dec
        );
        let _ = Cell::Cont;
    }
    Ok(())
}

fn cmd_run(a: &Args) -> Result<bool, String> {
    let spec_s = a.pos.get(1).ok_or("run needs SPEC")?;
    let (nodes, label) = load_spec(spec_s, true)?;
    let mut o = options(a)?;
    let trace = a.flags.get("trace").cloned();
    let rounds_csv = a.flags.get("rounds").cloned();
    let progress = a.flags.contains_key("progress");
    o.record = trace.is_some();
    o.record_rounds = trace.is_some() || rounds_csv.is_some() || progress;
    let mut sim = PlanarSim::new(nodes, o)?;
    let st = sim.run(None);
    if let Some(path) = trace {
        std::fs::write(&path, sim.trace_json(&label)).map_err(|e| format!("{path}: {e}"))?;
        eprintln!(
            "trace written to {path} ({} events, {} rounds)",
            st.events,
            sim.round_log().len()
        );
    }
    if let Some(path) = rounds_csv {
        let mut csv = String::from(RoundStat::CSV_HEADER);
        csv.push('\n');
        for r in sim.round_log() {
            csv.push_str(&r.to_csv());
            csv.push('\n');
        }
        std::fs::write(&path, csv).map_err(|e| format!("{path}: {e}"))?;
        eprintln!(
            "per-round status written to {path} ({} rounds)",
            sim.round_log().len()
        );
    }
    if a.flags.contains_key("json") {
        println!("{}", st.to_json());
    } else {
        let o = &sim.opts;
        println!(
            "SILBOT planar · {} · {} scheduler · seed {} · walls={} · contract={}",
            o.algo.name().to_uppercase(),
            o.sched.name(),
            o.seed,
            o.walls.name(),
            o.contract.name()
        );
        print_status(&st);
        if progress {
            print_rounds(sim.round_log());
        }
        if a.flags.contains_key("final") {
            println!("\n{}", draw(&mut sim));
        }
    }
    Ok(st.success())
}

fn cmd_sweep(a: &Args) -> Result<bool, String> {
    let spec_s = a.pos.get(1).ok_or("sweep needs SPEC")?;
    let seeds = a.flags.get("seeds").map(String::as_str).unwrap_or("1..20");
    let (s0, s1) = seeds
        .split_once("..")
        .ok_or("--seeds must look like A..B")?;
    let (s0, s1): (u64, u64) = (
        s0.parse().map_err(|_| "bad seed")?,
        s1.parse().map_err(|_| "bad seed")?,
    );
    let (nodes, _) = load_spec(spec_s, true)?;
    let mut ok = 0;
    let mut verdicts: BTreeMap<String, Vec<u64>> = BTreeMap::new();
    let (mut ev, mut rd) = (Vec::new(), Vec::new());
    for seed in s0..=s1 {
        let mut o = options(a)?;
        o.seed = seed;
        let mut sim = PlanarSim::new(nodes.clone(), o)?;
        let st = sim.run(None);
        if a.flags.contains_key("json") {
            println!("{{\"seed\":{seed},\"status\":{}}}", st.to_json());
        }
        if st.success() {
            ok += 1;
        }
        ev.push(st.events);
        rd.push(st.rounds);
        verdicts.entry(st.verdict()).or_default().push(seed);
    }
    let total = s1 - s0 + 1;
    if !a.flags.contains_key("json") {
        let o = options(a)?;
        println!(
            "{spec_s} · {} · {} · walls={} · contract={} · {} particles",
            o.algo.name().to_uppercase(),
            o.sched.name(),
            o.walls.name(),
            o.contract.name(),
            nodes.len()
        );
        println!(
            "success {ok}/{total}   events min/max {}/{}   rounds min/max {}/{}",
            ev.iter().min().unwrap(),
            ev.iter().max().unwrap(),
            rd.iter().min().unwrap(),
            rd.iter().max().unwrap()
        );
        for (v, s) in &verdicts {
            let shown: Vec<String> = s.iter().take(10).map(|x| x.to_string()).collect();
            println!(
                "  {:<40} {:>4}  seeds {}{}",
                v,
                s.len(),
                shown.join(","),
                if s.len() > 10 { ",…" } else { "" }
            );
        }
    }
    Ok(ok == total)
}

/// The JSON form of `run`, for `silbot run` with `{"planar": {...}}` on stdin
/// (the hub's runner). Keys: `spec` (required), `algo`, `sched`, `seed`,
/// `walls`, `contract`, `delay`, `max_rounds`, `max_steps` (as the flags), and
/// `rounds: true` to include the per-round compaction status. `spec` must be
/// inline (a preset, `random:N,H,SEED`, `q,r` pairs or ASCII art): `file:` is
/// refused here, so a request cannot read local files. Prints
/// `{"model":"planar","spec":..,"status":{..},"rounds":[..]}`.
pub fn run_json(req: &serde_json::Value) -> Result<String, String> {
    let obj = req
        .as_object()
        .ok_or("planar: expected an object like {\"spec\": \"ring6\"}")?;
    let spec_s = obj
        .get("spec")
        .and_then(serde_json::Value::as_str)
        .ok_or("planar: \"spec\" (a preset, random:N,H,SEED or q,r list) is required")?;
    let mut flags = BTreeMap::new();
    for key in [
        "algo",
        "sched",
        "seed",
        "walls",
        "contract",
        "delay",
        "max_rounds",
        "max_steps",
    ] {
        if let Some(v) = obj.get(key) {
            let text = match v {
                serde_json::Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            flags.insert(key.replace('_', "-"), text);
        }
    }
    let a = Args {
        pos: Vec::new(),
        flags,
    };
    let mut o = options(&a)?;
    let want_rounds = obj
        .get("rounds")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    o.record_rounds = want_rounds;
    let (nodes, label) = load_spec(spec_s, false)?;
    let mut sim = PlanarSim::new(nodes, o)?;
    let st = sim.run(None);
    let rounds = if want_rounds {
        let rows: Vec<String> = sim.round_log().iter().map(RoundStat::to_json).collect();
        format!(",\"rounds\":[{}]", rows.join(","))
    } else {
        String::new()
    };
    Ok(format!(
        "{{\"model\":\"planar\",\"spec\":{},\"status\":{}{}}}",
        silbot_core::planar::json::esc(&label),
        st.to_json(),
        rounds
    ))
}

/// Run a planar command. `args` starts with the command name
/// (`presets`, `show`, `run` or `sweep`). Exit code 0 on success, 1 when a
/// run or sweep did not succeed, 2 on a usage error.
pub fn main(args: &[String]) -> ExitCode {
    let a = match parse_args(args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("error: {e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let res = match a.pos.first().map(String::as_str) {
        Some("presets") => {
            for (n, d) in spec::PRESETS {
                println!("{n:<12} {d}");
            }
            println!(
                "{:<12} N-node random blob, up to H interior nodes removed, seed S",
                "random:N,H,S"
            );
            Ok(true)
        }
        Some("show") => cmd_show(&a).map(|()| true),
        Some("run") => cmd_run(&a),
        Some("sweep") => cmd_sweep(&a),
        _ => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
    };
    match res {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::from(1),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file whose contents must never come back in an error message.
    fn secret_file(name: &str, contents: &str) -> std::path::PathBuf {
        let path =
            std::env::temp_dir().join(format!("silbot-planar-{name}-{}.txt", std::process::id()));
        std::fs::write(&path, contents).unwrap();
        path
    }

    /// Finding 1 (review of adapt-fork-chle): the JSON request on stdin is what
    /// the hub's runner sends, so it must not read local files at all.
    #[test]
    fn json_request_refuses_file_specs_without_reading_them() {
        let path = secret_file("json", "TOP-SECRET-LINE\n");
        for spec in [
            format!("file:{}", path.display()),
            format!("  file:{}", path.display()),
        ] {
            let req = serde_json::json!({ "spec": spec });
            let err = run_json(&req).expect_err("file: must be refused in JSON mode");
            assert!(!err.contains("TOP-SECRET"), "leaked file contents: {err}");
            assert!(err.contains("file:"), "unclear refusal: {err}");
        }
        // A file that would parse is refused just the same.
        let ok = secret_file("json-ok", "0,0 1,0\n");
        let req = serde_json::json!({ "spec": format!("file:{}", ok.display()) });
        assert!(run_json(&req).is_err());
        // Inline specs still work.
        assert!(run_json(&serde_json::json!({ "spec": "ring6" })).is_ok());
        assert!(run_json(&serde_json::json!({ "spec": "0,0 1,0 2,0" })).is_ok());
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(ok);
    }

    /// Second review, finding 2: `--max-steps N` with `--delay` stops after exactly
    /// N events (CLI flags and the JSON request share `options`).
    #[test]
    fn max_steps_with_delay_gives_exactly_n_events() {
        for n in [1u64, 7, 40] {
            let mut flags = BTreeMap::new();
            for (k, v) in [("sched", "async"), ("seed", "1"), ("delay", "20")] {
                flags.insert(k.to_string(), v.to_string());
            }
            flags.insert("max-steps".to_string(), n.to_string());
            let o = options(&Args {
                pos: Vec::new(),
                flags,
            })
            .unwrap();
            let (nodes, _) = load_spec("ring6", false).unwrap();
            let st = PlanarSim::new(nodes, o).unwrap().run(None);
            assert_eq!(st.events, n, "--max-steps {n}");
            let req = serde_json::json!({
                "spec": "ring6", "sched": "async", "seed": 1, "delay": 20, "max_steps": n
            });
            let out: serde_json::Value = serde_json::from_str(&run_json(&req).unwrap()).unwrap();
            assert_eq!(out["status"]["events"], n, "JSON max_steps {n}");
        }
    }

    /// The CLI may read `file:PATH`, but a parse error names the place, not the text.
    #[test]
    fn file_spec_errors_do_not_echo_contents() {
        for (name, text) in [
            ("art", "o SECRETWORD o\n"),
            ("coords", "0,0 SECRETWORD\n"),
            ("words", "SECRETWORD\n"),
            ("bad-q", "SECRETWORD,0\n"),
        ] {
            let path = secret_file(name, text);
            let err = load_spec(&format!("file:{}", path.display()), true)
                .expect_err("not a configuration");
            assert!(
                !err.contains("SECRET"),
                "{name}: leaked file contents: {err}"
            );
            let _ = std::fs::remove_file(path);
        }
    }
}
