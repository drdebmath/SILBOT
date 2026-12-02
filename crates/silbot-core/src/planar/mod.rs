//! Paper-model mode: the SILBOT model of D'Angelo, D'Emidio, Das, Navarra and
//! Prencipe (AAMAS 2020) on the planar triangular lattice, with Algorithm 1
//! (LESC) and Algorithm 2 (CHLE).
//!
//! This is a separate model from the 3D gravity-driven cavity demo in
//! [`crate::sim`]; the 3D demo does NOT implement CHLE.
//!
//! Adapted from sohilthakur11/SILBOT-xx (commits dcc1d13 and 113bd3a).

pub mod json;
pub mod lattice;
pub mod oracle;
pub mod rng;
pub mod rules;
pub mod sim;
pub mod spec;
pub mod view;

#[cfg(test)]
mod tests;

pub use oracle::Walls;
pub use rules::{Algo, ContractRule};
pub use sim::{Finish, Options, PlanarSim, RoundStat, Sched, Status};
