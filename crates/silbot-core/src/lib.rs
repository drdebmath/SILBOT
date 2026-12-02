//! Deterministic, zero-allocation 3D HCP lattice programmable matter simulation core.
//!
//! No I/O, no DOM, no threads, no `HashMap` iteration order, and no `unsafe`.
//! Native and WebAssembly builds produce bit-identical runs for the same seed and config.

pub mod agent;
pub mod config;
pub mod frame;
pub mod grid;
pub mod lattice;
pub mod rng;
pub mod sim;
pub mod structure;

pub use agent::{Agent, AgentPose, AgentState};
pub use config::{BlockConfig, GridPos, Preset, SimConfig};
pub use frame::{
    pack_cavity_markers, pack_solidified_instances, pack_structure_instances,
    pack_structure_layers, AgentFrameBuffer, SPHERE_INSTANCE_FLOATS,
};
pub use sim::{AgentInspection, Simulator};
pub use structure::{SolidNode, SolidRole};
