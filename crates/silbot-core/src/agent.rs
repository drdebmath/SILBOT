//! Active programmable-matter agent state machine and visual pose calculation.

use crate::config::{GridPos, CHANNEL_COLORS};
use crate::lattice::{ease_in_out_cubic, grid_to_world, LocalFrame, Vec3, HCP_NEIGHBOR_COUNT};

/// Lifecycle phase of an agent moving on the HCP lattice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum AgentState {
    #[cfg_attr(feature = "serde", serde(rename = "CONTRACTED"))]
    Contracted,
    #[cfg_attr(feature = "serde", serde(rename = "EXPANDING"))]
    Expanding,
    #[cfg_attr(feature = "serde", serde(rename = "CONTRACTING"))]
    Contracting,
    #[cfg_attr(feature = "serde", serde(rename = "SOLIDIFIED"))]
    Solidified,
}

impl AgentState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Contracted => "CONTRACTED",
            Self::Expanding => "EXPANDING",
            Self::Contracting => "CONTRACTING",
            Self::Solidified => "SOLIDIFIED",
        }
    }
}

/// Visual transform of an agent for GPU instanced rendering.
#[derive(Clone, Copy, Debug)]
pub struct AgentPose {
    pub position: [f32; 3],
    /// Unit quaternion `[x, y, z, w]` rotating local `+Z` onto the movement vector.
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
    pub color_hex: u32,
}

/// One programmable-matter particle stored in a dense vector.
#[derive(Clone, Copy, Debug)]
pub struct Agent {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// Previous grid position, preserved during `Contracting` for smooth inchworm animation.
    pub prev_x: i32,
    pub prev_y: i32,
    pub prev_z: i32,
    pub target_x: i32,
    pub target_y: i32,
    pub target_z: i32,
    pub state: AgentState,
    pub progress: f64,
    pub speed_multiplier: f64,
    pub pref_dir_z: i32,
    pub pref_dir_x: i32,
    pub last_pos: Option<GridPos>,
    pub color_idx: u8,
    /// Per-particle local HCP coordinate frame (S#27).
    pub frame: LocalFrame,
    /// Bounded constant-bit persistent memory state (S#30, masked to `MemoryModel::state_mask`).
    pub mem_state: u16,
    /// Incoming 1-byte messages across the 12 local HCP ports (S#29).
    pub inbox: [u8; HCP_NEIGHBOR_COUNT],
    /// Outgoing 1-byte messages across the 12 local HCP ports (S#29).
    pub outbox: [u8; HCP_NEIGHBOR_COUNT],
    /// Partition-set bitmask of beeps queued to fire on the next circuit round (S#29).
    pub pending_beeps: u32,
    /// Partition-set bitmask of beeps received on the most recent circuit round (S#29).
    pub received_beeps: u32,
    /// `PushOrder::Outward`: the node this particle expands toward once the particle
    /// behind it is fully expanded toward it. Set when a push chain is planned.
    pub planned: Option<GridPos>,
    /// Whether the planned move is a fall (sets its speed).
    pub planned_falling: bool,
    /// `PushOrder::Outward`: the particle whose node this one expands into
    /// (`u32::MAX` when none); an expanded particle holds until it has left.
    pub waits_for: u32,
}

impl Agent {
    #[must_use]
    pub const fn new(
        x: i32,
        y: i32,
        z: i32,
        color_idx: u8,
        pref_dir_z: i32,
        pref_dir_x: i32,
    ) -> Self {
        Self {
            x,
            y,
            z,
            prev_x: x,
            prev_y: y,
            prev_z: z,
            target_x: x,
            target_y: y,
            target_z: z,
            state: AgentState::Contracted,
            progress: 0.0,
            speed_multiplier: 1.0,
            pref_dir_z,
            pref_dir_x,
            last_pos: None,
            color_idx,
            frame: LocalFrame::identity(),
            mem_state: 0,
            inbox: [0; HCP_NEIGHBOR_COUNT],
            outbox: [0; HCP_NEIGHBOR_COUNT],
            pending_beeps: 0,
            received_beeps: 0,
            planned: None,
            planned_falling: false,
            waits_for: u32::MAX,
        }
    }

    /// Fully expanded and holding: `Expanding` with the phase complete, waiting for
    /// its target node to be vacated (only under `PushOrder::Outward`).
    #[inline]
    #[must_use]
    pub fn is_fully_expanded(&self) -> bool {
        self.state == AgentState::Expanding && self.progress >= 1.0
    }

    #[inline]
    #[must_use]
    pub const fn pos(&self) -> GridPos {
        GridPos::new(self.x, self.y, self.z)
    }

    #[inline]
    #[must_use]
    pub const fn target_pos(&self) -> GridPos {
        GridPos::new(self.target_x, self.target_y, self.target_z)
    }

    #[inline]
    #[must_use]
    pub const fn is_idle(&self) -> bool {
        matches!(self.state, AgentState::Contracted)
    }

    #[inline]
    #[must_use]
    pub const fn color_hex(&self) -> u32 {
        CHANNEL_COLORS[(self.color_idx as usize) % CHANNEL_COLORS.len()]
    }

    /// Advances the movement phase by `dt`.
    /// Returns `Some(old_pos)` when transitioning from `Expanding` to `Contracting`,
    /// signaling the simulator to hand off cell occupancy.
    #[inline]
    pub fn advance_phase(&mut self, dt: f64, agent_speed: f64) -> Option<GridPos> {
        self.advance_phase_held(dt, agent_speed, false)
    }

    /// As [`Self::advance_phase`]; with `hold`, an `Expanding` agent whose phase completes
    /// stays fully expanded (`progress == 1.0`) instead of handing off, because its target
    /// node is still held by another particle (`PushOrder::Outward`).
    #[inline]
    pub fn advance_phase_held(&mut self, dt: f64, agent_speed: f64, hold: bool) -> Option<GridPos> {
        if matches!(self.state, AgentState::Contracted | AgentState::Solidified) {
            return None;
        }
        // Keep exact left-to-right f64 order from JS: deltaTime * AGENT_SPEED * speedMultiplier
        self.progress += (dt * agent_speed) * self.speed_multiplier;
        if self.progress < 1.0 {
            return None;
        }
        if hold && self.state == AgentState::Expanding {
            self.progress = 1.0;
            return None;
        }
        self.progress = 0.0;
        if self.state == AgentState::Expanding {
            let old = GridPos::new(self.x, self.y, self.z);
            self.prev_x = self.x;
            self.prev_y = self.y;
            self.prev_z = self.z;
            self.state = AgentState::Contracting;
            self.x = self.target_x;
            self.y = self.target_y;
            self.z = self.target_z;
            Some(old)
        } else {
            self.prev_x = self.x;
            self.prev_y = self.y;
            self.prev_z = self.z;
            self.state = AgentState::Contracted;
            None
        }
    }

    /// Computes the stretched/squeezed visual pose for GPU instancing.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn render_pose(&self) -> AgentPose {
        let color_hex = self.color_hex();
        match self.state {
            AgentState::Expanding => {
                let start = grid_to_world(self.x, self.y, self.z);
                let end = grid_to_world(self.target_x, self.target_y, self.target_z);
                let eased = ease_in_out_cubic(self.progress);
                stretch_pose(start, end, eased * 0.5, eased, color_hex)
            }
            AgentState::Contracting => {
                let start = grid_to_world(self.prev_x, self.prev_y, self.prev_z);
                let end = grid_to_world(self.target_x, self.target_y, self.target_z);
                let eased = ease_in_out_cubic(self.progress);
                stretch_pose(start, end, 0.5 + eased * 0.5, 1.0 - eased, color_hex)
            }
            AgentState::Contracted | AgentState::Solidified => AgentPose {
                position: grid_to_world(self.x, self.y, self.z).to_f32(),
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0, 1.0, 1.0],
                color_hex,
            },
        }
    }
}

#[inline]
#[allow(clippy::cast_possible_truncation)]
fn stretch_pose(start: Vec3, end: Vec3, lerp_t: f64, stretch_t: f64, color_hex: u32) -> AgentPose {
    let distance = start.distance_to(end);
    let pos = start.lerp(end, lerp_t);
    let rotation = if distance > 0.01 {
        let dir = Vec3::new(
            (end.x - start.x) / distance,
            (end.y - start.y) / distance,
            (end.z - start.z) / distance,
        );
        quat_from_z_axis(dir)
    } else {
        [0.0, 0.0, 0.0, 1.0]
    };
    let stretch_z = (1.0 + distance * stretch_t) as f32;
    let squeeze_xy = (1.0 - stretch_t * 0.15) as f32;
    AgentPose {
        position: pos.to_f32(),
        rotation,
        scale: [squeeze_xy, squeeze_xy, stretch_z],
        color_hex,
    }
}

/// Shortest-arc unit quaternion rotating `+Z = (0, 0, 1)` onto unit vector `dir`.
#[inline]
#[allow(clippy::cast_possible_truncation)]
fn quat_from_z_axis(dir: Vec3) -> [f32; 4] {
    // dot((0,0,1), dir) = dir.z; cross((0,0,1), dir) = (-dir.y, dir.x, 0)
    if dir.z < -0.999_999 {
        // 180° around Y axis
        return [0.0, 1.0, 0.0, 0.0];
    }
    let w = 1.0 + dir.z;
    let x = -dir.y;
    let y = dir.x;
    let inv_len = 1.0 / libm::sqrt(x * x + y * y + w * w);
    [
        (x * inv_len) as f32,
        (y * inv_len) as f32,
        0.0,
        (w * inv_len) as f32,
    ]
}
