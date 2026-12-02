//! Algorithm 1 (LESC) and Algorithm 2 (CHLE) of D'Angelo, D'Emidio, Das,
//! Navarra, Prencipe, "Leader Election and Compaction for Asynchronous Silent
//! Programmable Matter", AAMAS 2020. Line numbers below refer to the printed
//! pseudocode. Every decision is a pure function of the particle's 2-hop
//! [`View`] in its local frame.

use super::lattice::{distance, Hex, DIRS};
use super::view::{offsets, Cell, View};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algo {
    /// Algorithm 1: leader election, simply connected start.
    Lesc,
    /// Algorithm 2: compaction of holes + leader election (exterior awareness).
    Chle,
}

impl Algo {
    pub fn parse(s: &str) -> Option<Algo> {
        match s.to_ascii_lowercase().as_str() {
            "lesc" => Some(Algo::Lesc),
            "chle" => Some(Algo::Chle),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Algo::Lesc => "lesc",
            Algo::Chle => "chle",
        }
    }
}

/// When may an expanded particle contract? (Open interpretation point.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContractRule {
    /// Paper, Section 2: "constrained to move to node u, if u is empty".
    AnyEmpty,
    /// Only into an `in` (hole) node; a particle pointing at an exterior node
    /// stays expanded. Only meaningful for CHLE.
    InOnly,
}

impl ContractRule {
    pub fn parse(s: &str) -> Option<ContractRule> {
        match s.to_ascii_lowercase().as_str() {
            "any-empty" | "any" => Some(ContractRule::AnyEmpty),
            "in-only" | "in" => Some(ContractRule::InOnly),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            ContractRule::AnyEmpty => "any-empty",
            ContractRule::InOnly => "in-only",
        }
    }
}

/// Which line of the pseudocode produced a decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    LescL3,
    LescL7,
    ChleL3,
    ChleL5,
    ChleL6,
    ChleL10,
    ChleL11,
    /// Movement model (Section 2): an expanded particle contracts into its
    /// target when the target is empty.
    Contract,
}

impl Rule {
    pub fn label(self) -> &'static str {
        match self {
            Rule::LescL3 => "LESC line 3",
            Rule::LescL7 => "LESC line 7",
            Rule::ChleL3 => "CHLE line 3",
            Rule::ChleL5 => "CHLE line 5",
            Rule::ChleL6 => "CHLE line 6",
            Rule::ChleL10 => "CHLE line 10",
            Rule::ChleL11 => "CHLE line 11",
            Rule::Contract => "contract",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LocalAction {
    /// Expand along the edge in this LOCAL direction.
    Expand(u8),
    Contract,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalDecision {
    pub action: LocalAction,
    pub rule: Rule,
}

/// Everything the rule evaluation looked at (shown by the inspector).
#[derive(Clone, Debug)]
pub struct Analysis {
    /// Local directions of the neighbours that count (N1(p,ic) for CHLE, N1(p) for LESC).
    pub considered: Vec<u8>,
    /// G(considered) connected?
    pub connected: bool,
    /// Line 1's Π test: the visible contracted set is already a leader team.
    pub in_pi: bool,
    pub decision: Option<LocalDecision>,
    /// Human-readable reason for the outcome.
    pub reason: String,
    /// Line 9 assumes a single `in` node among {r,q,s}; true if we saw more.
    pub line9_assumption_broken: bool,
}

fn mask_of(dirs: &[u8]) -> [bool; 6] {
    let mut m = [false; 6];
    for &d in dirs {
        m[d as usize] = true;
    }
    m
}

/// Is the induced subgraph on these neighbours of p connected? The 6
/// neighbours of a node form a cycle, so this means "one contiguous arc".
pub fn ring_connected(dirs: &[u8]) -> bool {
    let m = mask_of(dirs);
    let n = dirs.len();
    if n == 0 || n == 6 {
        return n == 6;
    }
    (0..6).filter(|&i| m[i] && !m[(i + 5) % 6]).count() == 1
}

/// For a contiguous arc, its first element (the one whose predecessor is absent).
fn arc_start(dirs: &[u8]) -> u8 {
    let m = mask_of(dirs);
    (0..6u8)
        .find(|&i| m[i as usize] && !m[((i + 5) % 6) as usize])
        .expect("arc")
}

/// Line 1's test G(N1(p,c) ∪ N2(p) ∪ {p}) ∈ Π: at most three visible
/// contracted particles (p included), all mutually adjacent.
pub fn visible_team_in_pi(view: &View) -> bool {
    let conts: Vec<Hex> = offsets()
        .into_iter()
        .filter(|&o| view.get(o) == Cell::Cont)
        .collect();
    if conts.is_empty() || conts.len() > 3 {
        return false;
    }
    for i in 0..conts.len() {
        for j in (i + 1)..conts.len() {
            if distance(conts[i], conts[j]) != 1 {
                return false;
            }
        }
    }
    true
}

/// Evaluate the algorithm for the observing particle.
pub fn analyse(view: &View, algo: Algo, contract: ContractRule) -> Analysis {
    if let Some(t) = view.expanded_toward {
        return analyse_expanded(view, t, algo, contract);
    }
    match algo {
        Algo::Lesc => lesc(view),
        Algo::Chle => chle(view),
    }
}

fn analyse_expanded(view: &View, t: u8, algo: Algo, contract: ContractRule) -> Analysis {
    let target = view.nb(t);
    let may = matches!(
        (target, algo, contract),
        (Cell::In, _, _)
            | (Cell::Out, Algo::Lesc, _)
            | (Cell::Out, Algo::Chle, ContractRule::AnyEmpty)
    );
    let reason = match (target, may) {
        (_, true) => format!(
            "expanded; target is empty ({:?}) -> contract into it",
            target
        ),
        (Cell::Out, false) => {
            "expanded; target is an exterior node and contract rule is in-only -> stay".into()
        }
        _ => format!(
            "expanded; target is occupied ({:?}) -> stay expanded",
            target
        ),
    };
    Analysis {
        considered: vec![t],
        connected: true,
        in_pi: false,
        decision: may.then_some(LocalDecision {
            action: LocalAction::Contract,
            rule: Rule::Contract,
        }),
        reason,
        line9_assumption_broken: false,
    }
}

fn base(considered: Vec<u8>, view: &View) -> Analysis {
    let connected = ring_connected(&considered);
    Analysis {
        in_pi: visible_team_in_pi(view),
        considered,
        connected,
        decision: None,
        reason: String::new(),
        line9_assumption_broken: false,
    }
}

fn line1_blocks(a: &mut Analysis) -> bool {
    if a.considered.is_empty() {
        a.reason = "line 1: no qualifying neighbours".into();
        return true;
    }
    if !a.connected {
        a.reason = "line 1: neighbourhood is not connected".into();
        return true;
    }
    if a.in_pi {
        a.reason = "line 1: visible contracted particles already form a team in Π (leader)".into();
        return true;
    }
    false
}

fn expand(a: &mut Analysis, dir: u8, rule: Rule, why: &str) {
    a.decision = Some(LocalDecision {
        action: LocalAction::Expand(dir),
        rule,
    });
    a.reason = format!("{}: {}", rule.label(), why);
}

/// Algorithm 1 (LESC).
fn lesc(view: &View) -> Analysis {
    let n1: Vec<u8> = (0..6).filter(|&d| view.nb(d) == Cell::Cont).collect();
    let mut a = base(n1.clone(), view);
    if line1_blocks(&mut a) {
        return a;
    }
    match n1.len() {
        // Lines 2–3: N1(p) = {q} or {q, r} -> expand along (p, q).
        1 | 2 => expand(
            &mut a,
            n1[0],
            Rule::LescL3,
            "one or two contracted neighbours",
        ),
        // Lines 4–7.
        3 => {
            let r = arc_start(&n1);
            let (q, s) = ((r + 1) % 6, (r + 2) % 6);
            let dr = view.cont_degree(DIRS[r as usize]);
            let dq = view.cont_degree(DIRS[q as usize]);
            let ds = view.cont_degree(DIRS[s as usize]);
            if dr > 2 && dq > 3 && ds > 2 {
                expand(
                    &mut a,
                    q,
                    Rule::LescL7,
                    "three neighbours, degree test passed",
                );
            } else {
                a.reason = format!("line 6 fails: |N1(r)|={dr}, |N1(q)|={dq}, |N1(s)|={ds}");
            }
        }
        k => a.reason = format!("{k} contracted neighbours: no rule applies"),
    }
    a
}

/// Algorithm 2 (CHLE).
fn chle(view: &View) -> Analysis {
    let ic: Vec<u8> = (0..6)
        .filter(|&d| matches!(view.nb(d), Cell::Cont | Cell::In))
        .collect();
    let is_in = |d: u8| view.nb(d) == Cell::In;
    let mut a = base(ic.clone(), view);
    if line1_blocks(&mut a) {
        return a;
    }
    match ic.len() {
        // Lines 2–3: N1(p,ic) = {q} -> expand along (p, q).
        1 => expand(&mut a, ic[0], Rule::ChleL3, "single cont/in neighbour"),
        // Lines 4–6.
        2 => match ic.iter().copied().find(|&d| is_in(d)) {
            Some(q) => expand(
                &mut a,
                q,
                Rule::ChleL5,
                "two neighbours, one is a hole node",
            ),
            None => expand(&mut a, ic[0], Rule::ChleL6, "two contracted neighbours"),
        },
        // Lines 7–11.
        3 => {
            let r = arc_start(&ic);
            let (q, s) = ((r + 1) % 6, (r + 2) % 6);
            let ins: Vec<u8> = [r, q, s].into_iter().filter(|&d| is_in(d)).collect();
            if let Some(&x) = ins.first() {
                a.line9_assumption_broken = ins.len() > 1;
                expand(
                    &mut a,
                    x,
                    Rule::ChleL10,
                    "three neighbours, one is a hole node",
                );
            } else {
                let dr = view.cont_degree(DIRS[r as usize]);
                let dq = view.cont_degree(DIRS[q as usize]);
                let ds = view.cont_degree(DIRS[s as usize]);
                if dr > 2 && dq > 3 && ds > 2 {
                    expand(
                        &mut a,
                        q,
                        Rule::ChleL11,
                        "three contracted neighbours, degree test passed",
                    );
                } else {
                    a.reason =
                        format!("line 11 fails: |N1(r,c)|={dr}, |N1(q,c)|={dq}, |N1(s,c)|={ds}");
                }
            }
        }
        k => a.reason = format!("|N1(p,ic)| = {k}: no rule applies"),
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::planar::lattice::add;
    use std::collections::BTreeMap;

    /// Build a view from a small map of global nodes (observer at origin, identity frame).
    fn view_of(cells: &[(Hex, Cell)]) -> View {
        let m: BTreeMap<Hex, Cell> = cells.iter().copied().collect();
        View::build(None, |o| *m.get(&o).unwrap_or(&Cell::Out))
    }

    #[test]
    fn ring_connectivity() {
        assert!(ring_connected(&[0]));
        assert!(ring_connected(&[5, 0, 1]));
        assert!(!ring_connected(&[0, 2]));
        assert!(ring_connected(&[0, 1, 2, 3, 4, 5]));
        assert!(!ring_connected(&[]));
        assert_eq!(arc_start(&[0, 1, 5]), 5);
    }

    #[test]
    fn ring6_particle_expands_into_the_hole() {
        // Observer at (0,0) is the ring particle on the DIRS[3] side of the hole at (1,0)... use
        // hole centre h = DIRS[0] from the observer.
        let h = DIRS[0];
        let ring: Vec<Hex> = DIRS
            .iter()
            .map(|&d| add(h, d))
            .filter(|&x| x != (0, 0))
            .collect();
        let mut cells: Vec<(Hex, Cell)> = ring.iter().map(|&x| (x, Cell::Cont)).collect();
        cells.push(((0, 0), Cell::Cont));
        cells.push((h, Cell::In));
        let a = analyse(&view_of(&cells), Algo::Chle, ContractRule::AnyEmpty);
        assert_eq!(a.considered.len(), 3);
        assert!(a.connected && !a.in_pi);
        assert_eq!(
            a.decision,
            Some(LocalDecision {
                action: LocalAction::Expand(0),
                rule: Rule::ChleL10
            })
        );
    }

    #[test]
    fn leader_team_does_not_move() {
        let cells = [
            ((0, 0), Cell::Cont),
            (DIRS[0], Cell::Cont),
            (DIRS[1], Cell::Cont),
        ];
        let a = analyse(&view_of(&cells), Algo::Chle, ContractRule::AnyEmpty);
        assert!(a.in_pi);
        assert_eq!(a.decision, None);
    }

    #[test]
    fn line_endpoint_expands_inward() {
        let cells = [
            ((0, 0), Cell::Cont),
            (DIRS[0], Cell::Cont),
            ((2, 0), Cell::Cont),
            ((3, 0), Cell::Cont),
        ];
        for algo in [Algo::Lesc, Algo::Chle] {
            let a = analyse(&view_of(&cells), algo, ContractRule::AnyEmpty);
            assert_eq!(a.decision.map(|d| d.action), Some(LocalAction::Expand(0)));
        }
    }

    #[test]
    fn disconnected_neighbourhood_blocks() {
        let cells = [
            ((0, 0), Cell::Cont),
            (DIRS[0], Cell::Cont),
            (DIRS[3], Cell::Cont),
        ];
        let a = analyse(&view_of(&cells), Algo::Lesc, ContractRule::AnyEmpty);
        assert!(!a.connected);
        assert_eq!(a.decision, None);
    }

    #[test]
    fn expanded_particle_contract_rules() {
        let v = View::build(
            Some(0),
            |o| if o == DIRS[0] { Cell::Out } else { Cell::Cont },
        );
        assert!(analyse(&v, Algo::Chle, ContractRule::AnyEmpty)
            .decision
            .is_some());
        assert!(analyse(&v, Algo::Chle, ContractRule::InOnly)
            .decision
            .is_none());
        let v = View::build(
            Some(0),
            |o| if o == DIRS[0] { Cell::Exp } else { Cell::Cont },
        );
        assert!(analyse(&v, Algo::Chle, ContractRule::AnyEmpty)
            .decision
            .is_none());
    }
}
