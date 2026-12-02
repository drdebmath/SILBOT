//! Plain-words explanations of what a particle does and why, read from the core's public state.
//!
//! The inspector's "Why" block and the turn caption show these sentences; the page writes none of
//! its own. Each is at most two sentences.

use silbot_core::{
    AgentState, CommunicationModel, GridPos, MemoryModel, OrientationModel, SchedulerMode,
    Simulator,
};

/// The rule that produced a move, told from where it leads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MoveKind {
    FallDown,
    FallDiagonal,
    Trench,
    Crawl,
    Other,
}

impl MoveKind {
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::FallDown => "fall",
            Self::FallDiagonal => "diagonal",
            Self::Trench => "trench",
            Self::Crawl => "crawl",
            Self::Other => "move",
        }
    }

    /// The rule, as the reason clause of a sentence.
    #[must_use]
    pub const fn rule(self) -> &'static str {
        match self {
            Self::FallDown => "the cell straight below is free, so it falls",
            Self::FallDiagonal => {
                "the cell below is taken but a diagonal cell one layer down is free, so it falls sideways"
            }
            Self::Trench => {
                "it is still on the top layer, so it crawls along the trench toward the shaft"
            }
            Self::Crawl => {
                "nothing below is free, so it crawls sideways into the cavity, in its preferred direction and never straight back"
            }
            Self::Other => "it moves to the free neighbour cell its rule picked",
        }
    }
}

/// Classifies a move by its offset; `block_height` tells the top-layer trench from the cavity.
#[must_use]
pub fn classify_move(from: GridPos, to: GridPos, block_height: i32) -> MoveKind {
    let (dx, dy, dz) = (to.x - from.x, to.y - from.y, to.z - from.z);
    if dy == -1 && dx == 0 && dz == 0 {
        MoveKind::FallDown
    } else if dy == -1 {
        MoveKind::FallDiagonal
    } else if dy == 0 && from.y >= block_height - 2 {
        MoveKind::Trench
    } else if dy == 0 {
        MoveKind::Crawl
    } else {
        MoveKind::Other
    }
}

#[must_use]
pub fn cell(p: GridPos) -> String {
    format!("({}, {}, {})", p.x, p.y, p.z)
}

/// Name of the scheduler, as the caption and the inspector write it.
#[must_use]
pub const fn scheduler_name(mode: SchedulerMode) -> &'static str {
    match mode {
        SchedulerMode::Continuous => "continuous time",
        SchedulerMode::Sequential => "sequential",
        SchedulerMode::Synchronous => "synchronous",
        SchedulerMode::WeakAsync => "weak asynchronous",
        SchedulerMode::StrongAsync => "strong asynchronous",
    }
}

/// What the inspector says about one particle.
pub struct Why {
    /// Small heading over the explanation.
    pub head: &'static str,
    /// One or two sentences.
    pub text: String,
    /// Key of the next move: `fall`, `diagonal`, `trench`, `crawl`, `move`, `arrive`, `wait`,
    /// `solidify`, `trapped` or `solid`.
    pub next: &'static str,
}

/// Explains particle `id` as it stands in `sim`.
#[must_use]
pub fn explain_agent(
    sim: &Simulator,
    id: u32,
    trapped: bool,
    pushed_by: Option<u32>,
    pushes: Option<u32>,
) -> Option<Why> {
    let info = sim.inspect_agent(id)?;
    let height = sim.block().height;
    let discrete = !matches!(sim.scheduler(), SchedulerMode::Continuous);
    let why = match info.state {
        AgentState::Solidified => Why {
            head: "What happened",
            text: format!(
                "It had no free cell left to move to, so it solidified at {} and is now part of the wall.",
                cell(info.pos)
            ),
            next: "solid",
        },
        AgentState::Expanding => {
            let kind = classify_move(info.pos, info.target, height);
            let mut text = format!("It expands toward {}: {}.", cell(info.target), kind.rule());
            match (pushed_by, pushes) {
                (Some(b), Some(f)) => {
                    text.push_str(&format!(" Particle {b} pushed it, and it pushes particle {f} ahead."));
                }
                (Some(b), None) => text.push_str(&format!(" Particle {b} pushed it.")),
                (None, Some(f)) => text.push_str(&format!(" It pushes particle {f} ahead.")),
                (None, None) => {}
            }
            Why { head: "The rule that fired", text, next: kind.key() }
        }
        AgentState::Contracting => Why {
            head: "The rule that fired",
            text: format!(
                "Its head has reached {}; it now pulls its tail in and will be idle there.",
                cell(info.pos)
            ),
            next: "arrive",
        },
        AgentState::Contracted if trapped => Why {
            head: "If it looked now",
            text: "Every cell it could move to is held by particles that cannot move either, so it is trapped. The stranded scan solidifies such a particle when it is switched on.".to_owned(),
            next: "trapped",
        },
        AgentState::Contracted if !info.can_move_further => Why {
            head: "If it looked now",
            text: "No cell below or beside it is free cavity, so at its next look it solidifies and becomes wall.".to_owned(),
            next: "solidify",
        },
        AgentState::Contracted => Why {
            head: "If it looked now",
            text: if discrete {
                format!(
                    "It has a free cell to move to and waits for the {} scheduler to activate it.",
                    scheduler_name(sim.scheduler())
                )
            } else {
                "It has a free cell to move to, and moves when the particle behind it pushes: a funnel injection starts the push chain.".to_owned()
            },
            next: "wait",
        },
    };
    Some(why)
}

/// One line on how much the particle remembers.
#[must_use]
pub fn memory_note(model: MemoryModel) -> String {
    match model {
        MemoryModel::Standard => "last cell and two preferred directions".to_owned(),
        MemoryModel::Oblivious => "none (oblivious)".to_owned(),
        MemoryModel::ConstantBits(_) => {
            let bits = model.bit_limit().unwrap_or(1);
            format!("{bits} bit{}", if bits == 1 { "" } else { "s" })
        }
    }
}

/// One line on what the particles agree on.
#[must_use]
pub const fn orientation_note(model: OrientationModel) -> &'static str {
    match model {
        OrientationModel::Full => "shared direction and chirality",
        OrientationModel::Direction => "shared direction, private chirality",
        OrientationModel::Chirality => "shared chirality, private direction",
        OrientationModel::None => "private direction and chirality",
    }
}

/// One line on how particles talk.
#[must_use]
pub const fn communication_note(model: CommunicationModel) -> &'static str {
    match model {
        CommunicationModel::Implicit => "sees occupancy only",
        CommunicationModel::Local => "one byte per neighbour and round",
        CommunicationModel::Circuits => "local messages and circuit beeps",
    }
}
