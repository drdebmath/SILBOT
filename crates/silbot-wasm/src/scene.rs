//! Scene colours and instance packing for the WebGL2 renderer.
//!
//! Nothing here holds a colour: every instance names a palette slot, and the palette is filled by
//! the page from its design tokens (`web/kit/tokens.css`) through `SilbotApp::set_palette`.
//! The colour constants in `silbot-core::config` remain the fixture defaults only.

use silbot_core::{
    config::SPHERE_RADIUS, Agent, AgentState, SolidNode, SolidRole, SPHERE_INSTANCE_FLOATS,
};

/// A slot of the shader's `u_palette`. The page fills them in this order (`web/theme.js`).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
#[allow(dead_code)] // `Canvas` and `Text` are read by index: the clear colour and the page's labels.
pub enum Slot {
    Canvas = 0,
    Structure = 1,
    Wall = 2,
    Rim = 3,
    Cut = 4,
    Cavity = 5,
    Solid = 6,
    Idle = 7,
    Moving = 8,
    Held = 9,
    Done = 10,
    Accent = 11,
    Home = 12,
    Safe = 13,
    Danger = 14,
    Suspect = 15,
    Light1 = 16,
    // Light2..Light8 follow (17..=23).
    Text = 24,
}

impl Slot {
    /// One of the eight `--light-n` slots, by zero-based index (wraps).
    #[must_use]
    pub const fn light(index: usize) -> u8 {
        Slot::Light1 as u8 + (index % 8) as u8
    }
}

/// `--light-n` slot for each of the core's five particle channels (red, blue, emerald, amber,
/// violet in `silbot_core::config::CHANNEL_COLORS`), matched by hue.
pub const CHANNEL_LIGHT: [usize; 5] = [1, 0, 2, 3, 4];

/// Instance colour naming palette `slot`, with a brightness factor and an emissive boost.
#[must_use]
#[inline]
pub fn tint(slot: u8, brightness: f32, emissive: f32) -> [f32; 3] {
    [-(f32::from(slot) + 1.0), brightness, emissive]
}

/// Instance colour naming palette `slot` as it is.
#[must_use]
#[inline]
pub fn pal(slot: Slot) -> [f32; 3] {
    tint(slot as u8, 1.0, 0.0)
}

/// Appends one sphere instance (identity rotation, uniform scale).
#[inline]
pub fn push_sphere(
    out: &mut Vec<f32>,
    p: [f32; 3],
    scale: f32,
    color: [f32; 3],
    rough: f32,
    metal: f32,
) {
    out.extend_from_slice(&[
        p[0], p[1], p[2], 0.0, 0.0, 0.0, 1.0, scale, scale, scale, color[0], color[1], color[2],
        rough, metal,
    ]);
}

/// Shortest-arc unit quaternion `[x, y, z, w]` rotating `+Z` onto unit vector `d`.
#[must_use]
pub fn quat_from_z(d: [f32; 3]) -> [f32; 4] {
    if d[2] < -0.999_999 {
        return [0.0, 1.0, 0.0, 0.0];
    }
    let w = 1.0 + d[2];
    let x = -d[1];
    let y = d[0];
    let inv = 1.0 / (x * x + y * y + w * w).sqrt();
    [x * inv, y * inv, 0.0, w * inv]
}

/// Appends a thin tube from `a` to `b` (a sphere stretched along the bond), `radius` in world units.
pub fn push_tube(out: &mut Vec<f32>, a: [f32; 3], b: [f32; 3], radius: f32, color: [f32; 3]) {
    let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let len = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if len < 1e-4 {
        return;
    }
    let q = quat_from_z([d[0] / len, d[1] / len, d[2] / len]);
    let thin = radius / SPHERE_RADIUS;
    out.extend_from_slice(&[
        (a[0] + b[0]) * 0.5,
        (a[1] + b[1]) * 0.5,
        (a[2] + b[2]) * 0.5,
        q[0],
        q[1],
        q[2],
        q[3],
        thin,
        thin,
        (len * 0.5) / SPHERE_RADIUS,
        color[0],
        color[1],
        color[2],
        0.5,
        0.1,
    ]);
}

/// Palette slot of a solid structure node, by its role.
#[must_use]
pub const fn role_slot(role: SolidRole) -> Slot {
    match role {
        SolidRole::Structure => Slot::Structure,
        SolidRole::Wall => Slot::Wall,
        SolidRole::Top => Slot::Rim,
        SolidRole::CutEdge => Slot::Cut,
    }
}

/// Packs the static structure into `(outer_shell, inner_rim)` instance arrays.
#[must_use]
pub fn pack_structure(nodes: &[SolidNode]) -> (Vec<f32>, Vec<f32>) {
    let mut outer = Vec::with_capacity(nodes.len() * SPHERE_INSTANCE_FLOATS);
    let mut inner = Vec::with_capacity(nodes.len() * SPHERE_INSTANCE_FLOATS / 2);
    for n in nodes {
        let target = if n.is_outer_shell() {
            &mut outer
        } else {
            &mut inner
        };
        push_sphere(target, n.world, 1.0, pal(role_slot(n.role)), 0.9, 0.1);
    }
    (outer, inner)
}

/// Packs solidified particles (`--x-solid`).
pub fn pack_solidified(positions: &[[f32; 3]], out: &mut Vec<f32>) {
    out.clear();
    out.reserve(positions.len() * SPHERE_INSTANCE_FLOATS);
    for &p in positions {
        push_sphere(out, p, 1.0, pal(Slot::Solid), 0.9, 0.1);
    }
}

/// Packs the markers of unfilled cavity cells (`--x-cavity`).
pub fn pack_cavity(positions: &[[f32; 3]], out: &mut Vec<f32>) {
    out.clear();
    out.reserve(positions.len() * SPHERE_INSTANCE_FLOATS);
    for &p in positions {
        push_sphere(out, p, 0.34, pal(Slot::Cavity), 0.4, 0.1);
    }
}

/// How active particles are coloured.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ColorBy {
    /// Activity state: idle `--s-idle`, moving `--s-moving`, trapped `--s-held`.
    State,
    /// The particle's channel, as a `--light-n`.
    Channel,
    /// The connected component it belongs to, as a `--light-n`.
    Component,
}

impl ColorBy {
    #[must_use]
    pub fn from_key(key: &str) -> Self {
        match key {
            "channel" => Self::Channel,
            "component" => Self::Component,
            _ => Self::State,
        }
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::State => "state",
            Self::Channel => "channel",
            Self::Component => "component",
        }
    }
}

/// Fill of one active particle.
#[must_use]
pub fn agent_color(
    agent: &Agent,
    by: ColorBy,
    trapped: bool,
    component: Option<usize>,
) -> [f32; 3] {
    match by {
        ColorBy::State => {
            if trapped {
                pal(Slot::Held)
            } else if matches!(agent.state, AgentState::Expanding | AgentState::Contracting) {
                pal(Slot::Moving)
            } else {
                pal(Slot::Idle)
            }
        }
        ColorBy::Channel => tint(
            Slot::light(CHANNEL_LIGHT[usize::from(agent.color_idx) % CHANNEL_LIGHT.len()]),
            1.0,
            0.0,
        ),
        ColorBy::Component => {
            component.map_or_else(|| pal(Slot::Idle), |c| tint(Slot::light(c), 1.0, 0.0))
        }
    }
}
