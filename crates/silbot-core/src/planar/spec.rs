//! Initial configurations: named presets, seeded random shapes, and a small
//! text format (ASCII art or a coordinate list).

use std::collections::BTreeSet;

use super::lattice::{distance, neighbor, neighbors, to_xy, Hex, DIRS};
use super::rng::Rng;

/// (name, description) of every preset, for `silbot presets` and the web UI.
pub const PRESETS: &[(&str, &str)] = &[
    (
        "ring6",
        "6 particles around one hole node (the hand-worked example)",
    ),
    (
        "hex2-hole1",
        "radius-2 hexagon with its centre removed (18 particles, 1 hole node)",
    ),
    (
        "hex3-hole7",
        "radius-3 hexagon minus a radius-1 hexagon (30 particles, 7 hole nodes)",
    ),
    (
        "annulus",
        "radius-4 hexagon minus a radius-2 hexagon (42 particles, 19 hole nodes)",
    ),
    (
        "two-holes",
        "7x5 parallelogram with two separate single-node holes",
    ),
    ("line5", "a straight line of 5 particles (simply connected)"),
    (
        "hex2",
        "solid radius-2 hexagon, 19 particles (simply connected)",
    ),
    (
        "triangle4",
        "triangle with side 4, 10 particles (simply connected)",
    ),
];

fn hexagon(radius: i32) -> Vec<Hex> {
    let mut v = Vec::new();
    for q in -radius..=radius {
        for r in -radius..=radius {
            if distance((0, 0), (q, r)) <= radius {
                v.push((q, r));
            }
        }
    }
    v
}

fn ring_of_hexagons(outer: i32, inner: i32) -> Vec<Hex> {
    hexagon(outer)
        .into_iter()
        .filter(|&h| distance((0, 0), h) > inner)
        .collect()
}

pub fn preset(name: &str) -> Option<Vec<Hex>> {
    let nodes = match name {
        "ring6" => ring_of_hexagons(1, 0),
        "hex2-hole1" => ring_of_hexagons(2, 0),
        "hex3-hole7" => ring_of_hexagons(3, 1),
        "annulus" => ring_of_hexagons(4, 2),
        "two-holes" => {
            let mut v = Vec::new();
            for q in 0..7 {
                for r in 0..5 {
                    if (q, r) != (2, 2) && (q, r) != (5, 2) {
                        v.push((q, r));
                    }
                }
            }
            v
        }
        "line5" => (0..5).map(|q| (q, 0)).collect(),
        "hex2" => hexagon(2),
        "triangle4" => {
            let mut v = Vec::new();
            for r in 0..4 {
                for q in 0..(4 - r) {
                    v.push((q, r));
                }
            }
            v
        }
        _ => return None,
    };
    Some(nodes)
}

/// `random:N,H,SEED` — grow a connected blob of N nodes from the origin by
/// random accretion, then remove up to H interior nodes (all 6 neighbours
/// present) to create holes. Removing such a node never disconnects the blob.
pub fn random_shape(n: usize, holes: usize, seed: u64) -> Vec<Hex> {
    let mut rng = Rng::new(seed.wrapping_mul(0x5851_F42D_4C95_7F2D) ^ 0xC0FFEE);
    let mut set: BTreeSet<Hex> = BTreeSet::from([(0, 0)]);
    let mut list = vec![(0, 0)];
    while list.len() < n.max(1) {
        let h = list[rng.below(list.len())];
        let nb = neighbor(h, rng.below(6) as u8);
        if set.insert(nb) {
            list.push(nb);
        }
    }
    let mut removed = 0;
    let mut order = list.clone();
    rng.shuffle(&mut order);
    for h in order {
        if removed == holes {
            break;
        }
        if neighbors(h).iter().all(|x| set.contains(x)) {
            set.remove(&h);
            removed += 1;
        }
    }
    list.retain(|h| set.contains(h));
    list
}

/// Parse a configuration:
/// * a preset name (see [`PRESETS`]);
/// * `random:N,H,SEED`;
/// * ASCII art: rows of `o` (particle) / `.` (empty), cells two characters
///   apart, each row shifted by one character relative to the previous one.
///   Example: `" o o\no . o\n o o"` is ring6.
/// * a coordinate list: `q,r` pairs separated by spaces, semicolons or newlines.
pub fn parse(spec: &str) -> Result<Vec<Hex>, String> {
    let s = spec.trim();
    if let Some(nodes) = preset(s) {
        return Ok(nodes);
    }
    if let Some(args) = s.strip_prefix("random:") {
        let parts: Vec<&str> = args.split(',').map(str::trim).collect();
        let num = |i: usize, d: u64| -> Result<u64, String> {
            parts.get(i).map_or(Ok(d), |p| {
                p.parse::<u64>().map_err(|_| {
                    format!("random:N,H,SEED: argument {} is not a whole number", i + 1)
                })
            })
        };
        let n = num(0, 60)? as usize;
        if !(1..=5000).contains(&n) {
            return Err("random: N must be between 1 and 5000".into());
        }
        return Ok(random_shape(n, num(1, 3)? as usize, num(2, 1)?));
    }
    let nodes = if s.chars().any(|c| c == 'o' || c == '#') {
        parse_art(spec)?
    } else {
        parse_coords(s)?
    };
    if nodes.is_empty() {
        return Err(format!(
            "no particles found (unknown preset? try one of: {})",
            preset_names()
        ));
    }
    Ok(nodes)
}

pub fn preset_names() -> String {
    PRESETS.iter().map(|p| p.0).collect::<Vec<_>>().join(", ")
}

fn parse_art(text: &str) -> Result<Vec<Hex>, String> {
    let mut out = Vec::new();
    // Parity of (column - row) is fixed by the first cell, so any consistent
    // indentation works. Row = physical line index (blank lines count).
    let mut parity: Option<i32> = None;
    for (row, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        for (col, ch) in line.chars().enumerate() {
            match ch {
                'o' | 'O' | '#' => {
                    let (c, r) = (col as i32, row as i32);
                    let par = *parity.get_or_insert((c - r).rem_euclid(2));
                    if (c - r - par).rem_euclid(2) != 0 {
                        return Err(format!(
                            "row {} col {}: cells must sit on alternating columns, each row shifted by one",
                            row + 1,
                            col + 1
                        ));
                    }
                    out.push(((c - r - par).div_euclid(2), r));
                }
                '.' | ' ' | '\t' => {}
                _ => {
                    return Err(format!(
                        "row {} col {}: unexpected character in ASCII art (use o for a particle, . or a space for an empty node)",
                        row + 1,
                        col + 1
                    ))
                }
            }
        }
    }
    Ok(out)
}

fn parse_coords(s: &str) -> Result<Vec<Hex>, String> {
    let mut out = Vec::new();
    // Errors give the item's position, not its text (a `file:` spec must not
    // echo the file back).
    for (k, tok) in s
        .split(|c: char| c.is_whitespace() || c == ';')
        .filter(|t| !t.is_empty())
        .enumerate()
    {
        let item = k + 1;
        let (a, b) = tok
            .split_once(',')
            .ok_or_else(|| format!("item {item}: expected a q,r pair"))?;
        let q = a
            .trim()
            .parse::<i32>()
            .map_err(|_| format!("item {item}: q is not an integer"))?;
        let r = b
            .trim()
            .parse::<i32>()
            .map_err(|_| format!("item {item}: r is not an integer"))?;
        out.push((q, r));
    }
    Ok(out)
}

/// Largest |q| and |r| of a node. Keeps all lattice arithmetic (neighbours,
/// drawing, the flood fill's margin) far from i32 overflow.
pub const MAX_COORD: i32 = 1 << 20;

/// Largest bounding box (in nodes, with the flood fill's one-node margin) the
/// exterior oracle may scan.
pub const MAX_BOX_NODES: i64 = 1 << 22;

/// Basic validity: coordinates in range and a bounding box the exterior oracle
/// can scan, no duplicates, and connected (the paper's precondition).
pub fn validate(nodes: &[Hex]) -> Result<(), String> {
    if nodes.is_empty() {
        return Err("configuration is empty".into());
    }
    if let Some(h) = nodes
        .iter()
        .find(|h| h.0.unsigned_abs() > MAX_COORD as u32 || h.1.unsigned_abs() > MAX_COORD as u32)
    {
        return Err(format!(
            "coordinate out of range: {h:?} (|q| and |r| must be at most {MAX_COORD})"
        ));
    }
    let (q0, q1, r0, r1) = nodes.iter().fold(
        (i64::MAX, i64::MIN, i64::MAX, i64::MIN),
        |(q0, q1, r0, r1), h| {
            let (q, r) = (i64::from(h.0), i64::from(h.1));
            (q0.min(q), q1.max(q), r0.min(r), r1.max(r))
        },
    );
    let box_nodes = (q1 - q0 + 3) * (r1 - r0 + 3);
    if box_nodes > MAX_BOX_NODES {
        return Err(format!(
            "configuration too spread out: its bounding box has {box_nodes} nodes (at most {MAX_BOX_NODES})"
        ));
    }
    let set: BTreeSet<Hex> = nodes.iter().copied().collect();
    if set.len() != nodes.len() {
        return Err("configuration lists the same node twice".into());
    }
    let mut seen = BTreeSet::from([nodes[0]]);
    let mut stack = vec![nodes[0]];
    while let Some(h) = stack.pop() {
        for d in DIRS {
            let n = (h.0 + d.0, h.1 + d.1);
            if set.contains(&n) && seen.insert(n) {
                stack.push(n);
            }
        }
    }
    if seen.len() != set.len() {
        return Err("initial configuration must be connected (paper precondition)".into());
    }
    Ok(())
}

/// Render nodes as ASCII art (the same format `parse` accepts). `mark` picks
/// the character for each node; `None` means "not drawn".
pub fn render_art(
    nodes: impl Iterator<Item = Hex> + Clone,
    mark: impl Fn(Hex) -> Option<char>,
) -> String {
    let pts: Vec<Hex> = nodes.collect();
    if pts.is_empty() {
        return String::new();
    }
    let r0 = pts.iter().map(|h| h.1).min().unwrap() - 1;
    let r1 = pts.iter().map(|h| h.1).max().unwrap() + 1;
    // x = 2q + r in half-cell units
    let x0 = pts.iter().map(|h| 2 * h.0 + h.1).min().unwrap() - 2;
    let x1 = pts.iter().map(|h| 2 * h.0 + h.1).max().unwrap() + 2;
    let mut s = String::new();
    for r in r0..=r1 {
        let mut line = String::new();
        for x in x0..=x1 {
            if (x - r).rem_euclid(2) != 0 {
                line.push(' ');
                continue;
            }
            let h = ((x - r).div_euclid(2), r);
            line.push(mark(h).unwrap_or(' '));
        }
        s.push_str(line.trim_end());
        s.push('\n');
    }
    let _ = to_xy; // (kept for API symmetry with the web view)
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_valid() {
        for (name, _) in PRESETS {
            let n = preset(name).unwrap();
            validate(&n).unwrap_or_else(|e| panic!("{name}: {e}"));
        }
        assert_eq!(preset("ring6").unwrap().len(), 6);
        assert_eq!(preset("hex3-hole7").unwrap().len(), 30);
        assert_eq!(preset("annulus").unwrap().len(), 42);
    }

    #[test]
    fn art_round_trip() {
        let ring = parse(" o o\no . o\n o o").unwrap();
        assert_eq!(ring.len(), 6);
        validate(&ring).unwrap();
        let back = render_art(ring.iter().copied(), |h| ring.contains(&h).then_some('o'));
        let again = parse(&back).unwrap();
        // same shape up to translation
        let norm = |v: &Vec<Hex>| {
            let m = *v.iter().min().unwrap();
            let mut w: Vec<Hex> = v.iter().map(|h| (h.0 - m.0, h.1 - m.1)).collect();
            w.sort();
            w
        };
        assert_eq!(norm(&ring), norm(&again));
    }

    #[test]
    fn coords_and_random() {
        assert_eq!(parse("0,0 1,0;2,0").unwrap().len(), 3);
        let r = parse("random:80,5,3").unwrap();
        validate(&r).unwrap();
        assert!(r.len() <= 80 && r.len() >= 75);
        assert_eq!(
            parse("random:80,5,3").unwrap(),
            r,
            "seeded random must be reproducible"
        );
    }
}
