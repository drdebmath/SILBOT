//! Deterministic, zero-allocation 3D HCP lattice programmable matter simulation core.
//!
//! No I/O, no DOM, no threads, no `HashMap` iteration order, and no `unsafe`.
//! Native and WebAssembly builds produce bit-identical runs for the same seed and config.
//!
//! [`planar`] is a separate model: the planar SILBOT paper model of D'Angelo et al.
//! (AAMAS 2020) with Algorithms LESC and CHLE. The 3D cavity simulator ([`sim`]) does
//! NOT implement CHLE.

pub mod agent;
pub mod comm;
pub mod config;
pub mod frame;
pub mod grid;
pub mod lattice;
pub mod planar;
pub mod rng;
pub mod sim;
pub mod structure;

pub use agent::{Agent, AgentPose, AgentState};
pub use comm::{CircuitBond, CircuitSummary, LocalNeighborView, PinConfigPolicy};
pub use config::{
    AlgorithmMode, BlockConfig, CommunicationModel, ConnectivityPolicy, GridPos, MemoryModel,
    OrientationModel, Preset, PushOrder, SchedulerMode, ShapePreset, SimConfig,
};
pub use frame::{
    pack_cavity_markers, pack_solidified_instances, pack_structure_instances,
    pack_structure_layers, AgentFrameBuffer, SPHERE_INSTANCE_FLOATS,
};
pub use lattice::{
    analyze_shape_holes, build_shape_cavity, hcp_neighbors, hcp_opposite_port, hcp_port_between,
    LocalFrame, ShapeAnalysis, HCP_NEIGHBOR_COUNT,
};
pub use sim::{
    AgentInspection, ConflictRecord, HoleGroup, PinDot, RoundStats, SimTelemetry, Simulator,
};
pub use structure::{SolidNode, SolidRole};
