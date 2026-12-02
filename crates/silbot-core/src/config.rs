//! Static constants and runtime configuration for the SILBOT simulator.

/// Hexagonal Close-Packed (HCP) 3D lattice spacing and layer offsets.
/// Exact IEEE-754 equivalents of `Math.sqrt(3) / 2`, `Math.sqrt(6) / 3`, and `1 / (2 * Math.sqrt(3))`.
pub mod lattice {
    pub const DX: f64 = 1.0;
    pub const DY: f64 = 0.866_025_403_784_438_6; // sqrt(3) / 2
    pub const DZ: f64 = 0.816_496_580_927_726; // sqrt(6) / 3
    pub const OFFSET_Y: f64 = 0.5;
    pub const OFFSET_Z_X: f64 = 0.5;
    pub const OFFSET_Z_Y: f64 = 0.288_675_134_594_812_87; // 1 / (2 * sqrt(3))
}

/// Default block dimensions.
pub const DEFAULT_WIDTH: i32 = 14;
pub const DEFAULT_HEIGHT: i32 = 12;
pub const DEFAULT_DEPTH: i32 = 30;

/// Simulation physics and visual geometry constants.
pub const AGENT_SPEED: f64 = 1.2;
pub const FALL_SPEED_MULTIPLIER: f64 = 5.0;
pub const MOVE_SPEED_MULTIPLIER: f64 = 1.2;
pub const AUTO_FILL_INTERVAL: f64 = 0.3;
pub const SPHERE_RADIUS: f32 = 0.44;
pub const FUNNEL_RADIUS: f32 = 0.8;
pub const FUNNEL_HEIGHT: f32 = 1.5;
pub const FUNNEL_Y_OFFSET: f32 = 1.5;

/// Palette colors (24-bit RGB hex, matching the original SILBOT stylesheet & Three.js config).
pub const BACKGROUND_HEX: u32 = 0xee_f2_f5;
pub const CHANNEL_COLORS: [u32; 5] = [
    0xef_44_44, // red
    0x3b_82_f6, // blue
    0x10_b9_81, // emerald
    0xf5_9e_0b, // amber
    0x8b_5c_f6, // violet
];
pub const COLOR_STRUCTURE: u32 = 0xe2_e8_f0;
pub const COLOR_WALL: u32 = 0x94_a3_b8;
pub const COLOR_TOP: u32 = 0xb4_a4_c4;
pub const COLOR_CUT_EDGE: u32 = 0x8a_7a_9e;
pub const COLOR_FUNNEL: u32 = 0x33_33_33;

/// Convert a 24-bit RGB hex value into normalized `[r, g, b]` floats in `[0.0, 1.0]`.
#[must_use]
pub const fn hex_to_rgb(hex: u32) -> [f32; 3] {
    let r = ((hex >> 16) & 0xff) as f32 / 255.0;
    let g = ((hex >> 8) & 0xff) as f32 / 255.0;
    let b = (hex & 0xff) as f32 / 255.0;
    [r, g, b]
}

/// 3D integer grid coordinate.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GridPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl GridPos {
    #[must_use]
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }
}

/// Dimensions of the lattice block.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct BlockConfig {
    pub width: i32,
    pub height: i32,
    pub depth: i32,
}

impl Default for BlockConfig {
    fn default() -> Self {
        Self {
            width: DEFAULT_WIDTH,
            height: DEFAULT_HEIGHT,
            depth: DEFAULT_DEPTH,
        }
    }
}

/// Configuration for creating a `Simulator`.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct SimConfig {
    pub seed: u32,
    pub block: BlockConfig,
    /// Optional explicit cavity cells. When `None` or empty, the default undulating cavity is built.
    pub cavity_cells: Option<Vec<[i32; 3]>>,
    /// Seconds between automatic particle injections per funnel.
    pub spawn_interval: f64,
    /// Base agent movement speed multiplier.
    pub agent_speed: f64,
    /// Speed multiplier while falling into cavity cells.
    pub fall_multiplier: f64,
    /// Speed multiplier while crawling horizontally.
    pub move_multiplier: f64,
}

impl Default for SimConfig {
    fn default() -> Self {
        Self {
            seed: 42,
            block: BlockConfig::default(),
            cavity_cells: None,
            spawn_interval: AUTO_FILL_INTERVAL,
            agent_speed: AGENT_SPEED,
            fall_multiplier: FALL_SPEED_MULTIPLIER,
            move_multiplier: MOVE_SPEED_MULTIPLIER,
        }
    }
}

/// Built-in demonstration scenarios for the interactive simulator.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Preset {
    /// Default undulating tunnel, empty (user places funnels).
    DefaultEmpty,
    /// Default undulating tunnel with 2 opposing top-rim funnels ready to run.
    DualFunnel,
    /// Default undulating tunnel with 3 funnels distributed along the cavity.
    MultiFunnel,
    /// Compact narrow pocket that rapidly solidifies and hits milestones.
    FastShaft,
}

impl Preset {
    #[must_use]
    pub fn from_key(key: &str) -> Self {
        match key {
            "dual" => Self::DualFunnel,
            "multi" => Self::MultiFunnel,
            "shaft" => Self::FastShaft,
            _ => Self::DefaultEmpty,
        }
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::DefaultEmpty => "default",
            Self::DualFunnel => "dual",
            Self::MultiFunnel => "multi",
            Self::FastShaft => "shaft",
        }
    }

    /// Returns `(config, initial_funnels, start_auto_fill)` for this preset.
    #[must_use]
    pub fn build(self, seed: u32) -> (SimConfig, Vec<GridPos>, bool) {
        match self {
            Self::DefaultEmpty => (
                SimConfig {
                    seed,
                    ..SimConfig::default()
                },
                Vec::new(),
                false,
            ),
            Self::DualFunnel => (
                SimConfig {
                    seed,
                    ..SimConfig::default()
                },
                vec![GridPos::new(3, 11, 5), GridPos::new(10, 11, 15)],
                true,
            ),
            Self::MultiFunnel => (
                SimConfig {
                    seed,
                    ..SimConfig::default()
                },
                vec![
                    GridPos::new(3, 11, 4),
                    GridPos::new(10, 11, 12),
                    GridPos::new(3, 11, 21),
                ],
                true,
            ),
            Self::FastShaft => {
                let mut cells = Vec::new();
                for z in 10..=15 {
                    for y in 2..=9 {
                        cells.push([7, y, z]);
                    }
                    if z <= 13 {
                        for y in 2..=5 {
                            cells.push([6, y, z]);
                            cells.push([8, y, z]);
                        }
                    }
                }
                (
                    SimConfig {
                        seed,
                        cavity_cells: Some(cells),
                        ..SimConfig::default()
                    },
                    vec![GridPos::new(7, 10, 12)],
                    true,
                )
            }
        }
    }
}
