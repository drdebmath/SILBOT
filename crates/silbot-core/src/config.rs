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
pub const DEFAULT_TRAPPED_SCAN_INTERVAL: f64 = 0.35;
pub const DEFAULT_SOLIDIFY_QUEUE_INTERVAL: f64 = 0.08;
pub const DEFAULT_CIRCUIT_PINS_PER_EDGE: u8 = 2;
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

/// Mobility Matters `orientation` axis for HCP particles (S#27).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum OrientationModel {
    /// Full common orientation (compass + chirality). Default for parity.
    #[default]
    Full,
    /// Common primary direction without shared chirality (per-particle handedness flip).
    Direction,
    /// Common chirality without shared direction (per-particle rotation & Z-hemisphere flip).
    Chirality,
    /// Neither common direction nor common chirality (fully disoriented local HCP frames).
    None,
}

/// Mobility Matters `scheduler` axis for programmable matter activations (S#28).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum SchedulerMode {
    /// Original continuous-time `dt` inchworm animation and funnel push-chain. Default for parity.
    #[default]
    Continuous,
    /// Discrete sequential scheduler: at most one particle activates per step.
    Sequential,
    /// Discrete synchronous rounds: every active particle acts simultaneously from a
    /// round-start snapshot with deterministic target-conflict resolution.
    Synchronous,
    /// Weak asynchronous scheduler: non-atomic interleaved activations that may act on
    /// stale snapshots and abort on concurrent target conflicts.
    #[cfg_attr(feature = "serde", serde(alias = "weak"))]
    WeakAsync,
    /// Strong asynchronous scheduler: atomic activations of a fair adversarial subset per step.
    #[cfg_attr(feature = "serde", serde(alias = "strong"))]
    StrongAsync,
}

/// Mobility Matters `communication` axis (S#29).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum CommunicationModel {
    /// Implicit occupancy-only sensing (no explicit message passing). Default for parity.
    #[default]
    Implicit,
    /// Explicit 12-neighbour local flag/message exchange across bonded HCP edges.
    Local,
    /// Reconfigurable amoebot circuits (pin partition sets + circuit-wide synchronous beeps)
    /// in addition to local 12-neighbour communication.
    Circuits,
}

/// Internal pin-partitioning policy for a particle under `CommunicationModel::Circuits` (S#29).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum PinConfigPolicy {
    /// Pin 0 links all 12 incident ports into a single global circuit per component;
    /// Pin 1 links the 6 in-plane XY ports separately from the 6 out-of-plane Z ports.
    #[default]
    GlobalAndPlanar,
    /// Every pin index `k` connects all 12 ports together inside the particle.
    AllConnected,
    /// Every incident port pin is isolated (local-only 1-hop beeps).
    Isolated,
}

/// Mobility Matters `memory` axis (S#30).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum MemoryModel {
    /// Original SILBOT particle memory (`last_pos`, `pref_dir_x`, `pref_dir_z`). Default for parity.
    #[default]
    Standard,
    /// Strict oblivious SILBOT particle: no `last_pos`, no retained directional preference,
    /// and 0 bits of persistent state across activations.
    Oblivious,
    /// Constant-bit finite-state particle memory masked strictly to `1..=16` bits.
    ConstantBits(u8),
}

impl MemoryModel {
    /// Number of persistent state bits permitted by this model (`None` for legacy `Standard`).
    #[must_use]
    pub const fn bit_limit(self) -> Option<u8> {
        match self {
            Self::Standard => None,
            Self::Oblivious => Some(0),
            Self::ConstantBits(bits) => {
                if bits == 0 {
                    Some(1)
                } else if bits > 16 {
                    Some(16)
                } else {
                    Some(bits)
                }
            }
        }
    }

    /// Bitmask applied to `Agent::mem_state`.
    #[must_use]
    pub const fn state_mask(self) -> u16 {
        match self.bit_limit() {
            None => u16::MAX,
            Some(0) => 0,
            Some(16) => u16::MAX,
            Some(b) => ((1u32 << b) - 1) as u16,
        }
    }
}

/// Mobility Matters `algorithm` axis (S#30).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum AlgorithmMode {
    /// Deterministic rule selection. Default for parity.
    #[default]
    Deterministic,
    /// Per-activation seeded RNG rule selection (coin flips & randomized tie-breaking).
    Randomized,
}

/// Mobility Matters `shape` axis target cavity descriptors (S#31).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ShapePreset {
    /// Original undulating tunnel cavity. Default for parity.
    #[default]
    #[cfg_attr(feature = "serde", serde(alias = "default"))]
    DefaultTunnel,
    /// Simply-connected compact 3D rectangular chamber (0 holes).
    #[cfg_attr(feature = "serde", serde(alias = "simply_connected"))]
    SimplyConnectedBox,
    /// Hollow ring cavity enclosing 1 interior solid hole pillar.
    #[cfg_attr(feature = "serde", serde(alias = "ring", alias = "torus"))]
    HollowRing,
    /// Multi-chamber cavity enclosing 2 distinct interior solid hole pillars.
    #[cfg_attr(feature = "serde", serde(alias = "holes"))]
    MultiChamberHoles,
}

/// Mobility Matters `connectivity` axis (S#31).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum ConnectivityPolicy {
    /// Do not enforce or reject moves on connectivity grounds. Default for parity.
    #[default]
    Unchecked,
    /// Strictly reject moves that would split a connected component of the particle graph.
    Connected,
    /// Allow temporary disconnection while tracking component counts and disconnection events.
    #[cfg_attr(feature = "serde", serde(alias = "may-disconnect"))]
    MayDisconnect,
}

/// Order in which a continuous-mode push chain starts moving. Adapted from
/// sohilthakur11/SILBOT-xx (commit 113bd3a).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(rename_all = "snake_case"))]
pub enum PushOrder {
    /// The original JS behaviour, kept for the parity fixtures: the push recurses
    /// along the chain and each particle with a free target starts at once, so a
    /// particle in the middle of a chain can expand with nothing expanded toward it.
    #[default]
    Simultaneous,
    /// The route is searched first (nothing moves yet); then only the pushed
    /// particle expands, and each next particle expands once the particle behind it
    /// is fully expanded toward its node. An expanded particle holds until its target
    /// node is vacated, so contractions run back from the free end.
    Outward,
}

/// Configuration for creating a `Simulator`.
#[derive(Clone, Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "serde", serde(default))]
pub struct SimConfig {
    pub seed: u32,
    pub block: BlockConfig,
    /// Optional explicit cavity cells. When `None` or empty, `shape` builds the cavity.
    pub cavity_cells: Option<Vec<[i32; 3]>>,
    /// Seconds between automatic particle injections per funnel.
    pub spawn_interval: f64,
    /// Base agent movement speed multiplier.
    pub agent_speed: f64,
    /// Speed multiplier while falling into cavity cells.
    pub fall_multiplier: f64,
    /// Speed multiplier while crawling horizontally.
    pub move_multiplier: f64,

    // --- S#26: PR #2 trapped/stranded detection & gradual completion ---
    /// Periodically scan for stranded idle particles and solidify at most one per scan interval.
    pub detect_trapped: bool,
    /// Interval (seconds) between stranded-agent scans when `detect_trapped` is true.
    pub trapped_scan_interval: f64,
    /// Interval (seconds) between sequential solidifications in `process_solidify_queue`.
    pub solidify_queue_interval: f64,
    /// Automatically detect when all funnels are blocked and trigger `force_solidify_all`.
    pub auto_complete: bool,

    // --- S#27: Orientation axis ---
    pub orientation: OrientationModel,

    // --- S#28: Scheduler axis ---
    pub scheduler: SchedulerMode,

    // --- S#29: Communication axis ---
    pub communication: CommunicationModel,
    /// Number of circuit pins per incident HCP edge (`1..=4`) under `CommunicationModel::Circuits`.
    pub circuit_pins_per_edge: u8,
    /// Internal pin-partitioning policy under `CommunicationModel::Circuits`.
    pub pin_policy: PinConfigPolicy,

    // --- S#30: Memory & Algorithm axes ---
    pub memory: MemoryModel,
    pub algorithm: AlgorithmMode,

    // --- S#31: Shape & Connectivity axes ---
    pub shape: ShapePreset,
    pub connectivity: ConnectivityPolicy,

    // --- Push chains (continuous mode; adapted from sohilthakur11/SILBOT-xx 113bd3a) ---
    pub push_order: PushOrder,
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
            detect_trapped: false,
            trapped_scan_interval: DEFAULT_TRAPPED_SCAN_INTERVAL,
            solidify_queue_interval: DEFAULT_SOLIDIFY_QUEUE_INTERVAL,
            auto_complete: false,
            orientation: OrientationModel::Full,
            scheduler: SchedulerMode::Continuous,
            communication: CommunicationModel::Implicit,
            circuit_pins_per_edge: DEFAULT_CIRCUIT_PINS_PER_EDGE,
            pin_policy: PinConfigPolicy::GlobalAndPlanar,
            memory: MemoryModel::Standard,
            algorithm: AlgorithmMode::Deterministic,
            shape: ShapePreset::DefaultTunnel,
            connectivity: ConnectivityPolicy::Unchecked,
            push_order: PushOrder::Simultaneous,
        }
    }
}

impl SimConfig {
    /// Returns `true` when every S#26–S#31 extension flag is at its parity-preserving default.
    #[must_use]
    pub const fn uses_default_assumptions(&self) -> bool {
        !self.detect_trapped
            && !self.auto_complete
            && matches!(self.orientation, OrientationModel::Full)
            && matches!(self.scheduler, SchedulerMode::Continuous)
            && matches!(self.communication, CommunicationModel::Implicit)
            && matches!(self.memory, MemoryModel::Standard)
            && matches!(self.algorithm, AlgorithmMode::Deterministic)
            && matches!(self.shape, ShapePreset::DefaultTunnel)
            && matches!(self.connectivity, ConnectivityPolicy::Unchecked)
            && matches!(self.push_order, PushOrder::Simultaneous)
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
