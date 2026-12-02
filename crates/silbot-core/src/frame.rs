//! GPU-ready instance buffer packing for zero-allocation frame rendering.
//!
//! Each sphere instance is packed into 15 tightly-aligned `f32`s (60 bytes):
//! `[pos.x, pos.y, pos.z, quat.x, quat.y, quat.z, quat.w, scale.x, scale.y, scale.z, r, g, b, roughness, metalness]`

use crate::config::{hex_to_rgb, COLOR_WALL};
use crate::sim::Simulator;
use crate::structure::SolidNode;

pub const SPHERE_INSTANCE_FLOATS: usize = 15;

/// Reusable packed instance arrays for active agents.
#[derive(Clone, Debug, Default)]
pub struct AgentFrameBuffer {
    pub data: Vec<f32>,
    pub count: usize,
}

impl AgentFrameBuffer {
    /// Fills the buffer with all active agents' stretched/squeezed poses without reallocating.
    pub fn fill_from(&mut self, sim: &Simulator) {
        let count = sim.active_agent_count();
        self.count = count;
        self.data.clear();
        self.data.reserve(count * SPHERE_INSTANCE_FLOATS);
        for agent in sim.active_agents() {
            let pose = agent.render_pose();
            let [r, g, b] = hex_to_rgb(pose.color_hex);
            self.data.extend_from_slice(&[
                pose.position[0],
                pose.position[1],
                pose.position[2],
                pose.rotation[0],
                pose.rotation[1],
                pose.rotation[2],
                pose.rotation[3],
                pose.scale[0],
                pose.scale[1],
                pose.scale[2],
                r,
                g,
                b,
                0.2, // active agent roughness
                0.3, // active agent metalness
            ]);
        }
    }
}

/// Packs static structure solid nodes into the same 15-float sphere instance layout.
#[must_use]
pub fn pack_structure_instances(nodes: &[SolidNode]) -> Vec<f32> {
    let mut out = Vec::with_capacity(nodes.len() * SPHERE_INSTANCE_FLOATS);
    for n in nodes {
        let [r, g, b] = hex_to_rgb(n.color_hex);
        out.extend_from_slice(&[
            n.world[0], n.world[1], n.world[2], // pos
            0.0, 0.0, 0.0, 1.0, // identity quat
            1.0, 1.0, 1.0, // unit scale
            r, g, b,   // color
            0.9, // structure roughness
            0.1, // structure metalness
        ]);
    }
    out
}

/// Packs static structure solid nodes into `(outer_shell_instances, inner_rim_instances)`
/// so the renderer can toggle Cavity Shell / X-Ray modes with zero runtime repacking.
#[must_use]
pub fn pack_structure_layers(nodes: &[SolidNode]) -> (Vec<f32>, Vec<f32>) {
    let mut outer = Vec::with_capacity(nodes.len() * SPHERE_INSTANCE_FLOATS);
    let mut inner = Vec::with_capacity(nodes.len() * SPHERE_INSTANCE_FLOATS / 2);
    for n in nodes {
        let [r, g, b] = hex_to_rgb(n.color_hex);
        let target = if n.is_outer_shell() {
            &mut outer
        } else {
            &mut inner
        };
        target.extend_from_slice(&[
            n.world[0], n.world[1], n.world[2], // pos
            0.0, 0.0, 0.0, 1.0, // identity quat
            1.0, 1.0, 1.0, // unit scale
            r, g, b,   // color
            0.9, // structure roughness
            0.1, // structure metalness
        ]);
    }
    (outer, inner)
}

/// Packs remaining unfilled cavity positions as subtle small cyan markers.
pub fn pack_cavity_markers(positions: &[[f32; 3]], out: &mut Vec<f32>) {
    out.clear();
    out.reserve(positions.len() * SPHERE_INSTANCE_FLOATS);
    for &p in positions {
        out.extend_from_slice(&[
            p[0], p[1], p[2], // pos
            0.0, 0.0, 0.0, 1.0, // identity quat
            0.34, 0.34, 0.34, // compact marker scale
            0.22, 0.74, 0.97, // sky cyan (#38bdf8)
            0.4, 0.1,
        ]);
    }
}

/// Packs a slice of newly solidified wall positions into the 15-float sphere instance layout.
pub fn pack_solidified_instances(positions: &[[f32; 3]], out: &mut Vec<f32>) {
    out.clear();
    out.reserve(positions.len() * SPHERE_INSTANCE_FLOATS);
    let [r, g, b] = hex_to_rgb(COLOR_WALL);
    for &p in positions {
        out.extend_from_slice(&[
            p[0], p[1], p[2], // pos
            0.0, 0.0, 0.0, 1.0, // identity quat
            1.0, 1.0, 1.0, // unit scale
            r, g, b,   // wall color
            0.9, // wall roughness
            0.1, // wall metalness
        ]);
    }
}
