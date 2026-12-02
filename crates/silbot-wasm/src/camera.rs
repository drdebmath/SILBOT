//! Perspective camera, OrbitControls, view presets, and ray-sphere picking in pure Rust.

use crate::math::{Mat4, Ray, Vec3};
use silbot_core::{config::SPHERE_RADIUS, BlockConfig, Simulator, SolidNode};
use std::f32::consts::PI;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CameraPreset {
    Iso,
    Top,
    Front,
    Side,
}

pub struct OrbitCamera {
    pub target: Vec3,
    pub radius: f32,
    pub theta: f32, // azimuth around Y
    pub phi: f32,   // polar angle from +Y
    pub fov_y_rad: f32,
    pub near: f32,
    pub far: f32,
    pub aspect: f32,
    /// Where the picture's centre sits, in NDC (`0, 0` is the middle of the canvas): the page moves
    /// it to the middle of the area its panels leave free.
    pub center_ndc: [f32; 2],
}

impl OrbitCamera {
    /// Initializes camera position `(width*1.2, height*1.8, -10)` targeting `(width/2, height/2, depth/2)`,
    /// matching `js/scene.js` exactly.
    #[must_use]
    pub fn for_block(block: BlockConfig, aspect: f32) -> Self {
        let mut cam = Self {
            target: Vec3::default(),
            radius: 30.0,
            theta: 0.0,
            phi: 1.0,
            fov_y_rad: 60.0_f32.to_radians(),
            near: 0.1,
            far: 1000.0,
            aspect: aspect.max(0.01),
            center_ndc: [0.0, 0.0],
        };
        cam.apply_preset(block, CameraPreset::Iso);
        cam
    }

    #[allow(clippy::cast_precision_loss)]
    pub fn apply_preset(&mut self, block: BlockConfig, preset: CameraPreset) {
        let w = block.width as f32;
        let h = block.height as f32;
        let d = block.depth as f32;
        let center = Vec3::new(w * 0.5, h * 0.5, d * 0.5);
        self.target = center;
        let eye = match preset {
            CameraPreset::Iso => Vec3::new(w * 1.2, h * 1.8, -10.0),
            CameraPreset::Top => Vec3::new(w * 0.5, h * 2.8 + 8.0, d * 0.5 - 0.5),
            CameraPreset::Front => Vec3::new(w * 0.5, h * 0.65, -13.0),
            CameraPreset::Side => Vec3::new(w + 22.0, h * 0.7, d * 0.45),
        };
        let offset = eye.sub(center);
        self.radius = offset.length().max(0.1);
        self.phi = (offset.y / self.radius).clamp(-1.0, 1.0).acos();
        self.theta = offset.x.atan2(offset.z);
    }

    #[must_use]
    pub fn eye(&self) -> Vec3 {
        let sin_p = self.phi.sin();
        Vec3::new(
            self.target.x + self.radius * sin_p * self.theta.sin(),
            self.target.y + self.radius * self.phi.cos(),
            self.target.z + self.radius * sin_p * self.theta.cos(),
        )
    }

    #[must_use]
    pub fn view_matrix(&self) -> Mat4 {
        Mat4::look_at(self.eye(), self.target, Vec3::new(0.0, 1.0, 0.0))
    }

    #[must_use]
    pub fn proj_matrix(&self) -> Mat4 {
        let mut proj = Mat4::perspective(self.fov_y_rad, self.aspect, self.near, self.far);
        // Off-axis shift: clip.w is -z, so these two entries move every point by `center_ndc`.
        proj.m[8] = -self.center_ndc[0];
        proj.m[9] = -self.center_ndc[1];
        proj
    }

    /// Looks at the target from direction `dir` (world space), keeping the distance.
    pub fn look_from(&mut self, dir: Vec3) {
        let d = dir.normalize();
        if d.length() < 0.5 {
            return;
        }
        self.phi = d.y.clamp(-1.0, 1.0).acos().clamp(0.02, PI - 0.02);
        if d.x.abs() > 1e-4 || d.z.abs() > 1e-4 {
            self.theta = d.x.atan2(d.z);
        }
    }

    /// Looks at the middle of the box `min..max` from the present direction, from as near as keeps
    /// the whole box inside the free part of the view (`free_w`, `free_h`: the share of the width
    /// and of the height that no panel covers).
    pub fn fit(&mut self, min: Vec3, max: Vec3, free_w: f32, free_h: f32) {
        self.target = min.add(max).scale(0.5);
        let bound = max.sub(min).length() * 0.5 + SPHERE_RADIUS;
        let tan_v = (self.fov_y_rad * 0.5).tan();
        let half_v = (tan_v * free_h.clamp(0.3, 1.0)).atan();
        let half_h = (tan_v * self.aspect * free_w.clamp(0.3, 1.0)).atan();
        self.radius = (bound / half_v.min(half_h).sin().max(0.05)).clamp(3.0, 200.0);
    }

    /// CSS pixels covered on screen by one world unit at `world`'s depth.
    #[must_use]
    pub fn pixels_per_unit(&self, world: [f32; 3], viewport_h: f32) -> f32 {
        let eye = self.eye();
        let forward = self.target.sub(eye).normalize();
        let depth = Vec3::from_array(world).sub(eye).dot(forward).max(0.05);
        viewport_h / (2.0 * depth * (self.fov_y_rad * 0.5).tan())
    }

    #[must_use]
    pub fn view_proj_matrix(&self) -> Mat4 {
        self.proj_matrix().mul(self.view_matrix())
    }

    /// Orbit camera around `target` by screen-space pixel deltas.
    pub fn orbit(&mut self, dx: f32, dy: f32, viewport_h: f32) {
        let scale = 2.0 * PI / viewport_h.max(1.0);
        self.theta -= dx * scale;
        self.phi = (self.phi - dy * scale).clamp(0.02, PI - 0.02);
    }

    /// Pan `target` parallel to the camera view plane.
    pub fn pan(&mut self, dx: f32, dy: f32, viewport_h: f32) {
        let eye = self.eye();
        let forward = self.target.sub(eye).normalize();
        let right = forward.cross(Vec3::new(0.0, 1.0, 0.0)).normalize();
        let up = right.cross(forward).normalize();
        let world_per_px = 2.0 * self.radius * (self.fov_y_rad * 0.5).tan() / viewport_h.max(1.0);
        self.target = self
            .target
            .sub(right.scale(dx * world_per_px))
            .add(up.scale(dy * world_per_px));
    }

    /// Multiplicative wheel zoom matching OrbitControls feel.
    pub fn zoom(&mut self, delta_y: f32) {
        let factor = (1.0 + delta_y * 0.0012).clamp(0.75, 1.35);
        self.radius = (self.radius * factor).clamp(3.0, 200.0);
    }

    /// Pinch zoom by a direct scale ratio (`prev_dist / curr_dist`).
    pub fn zoom_ratio(&mut self, ratio: f32) {
        self.radius = (self.radius * ratio.clamp(0.5, 2.0)).clamp(3.0, 200.0);
    }

    /// Unprojects viewport pixel `(client_x, client_y)` into a world-space picking ray.
    #[must_use]
    pub fn screen_ray(&self, client_x: f32, client_y: f32, width: f32, height: f32) -> Option<Ray> {
        let ndc_x = (client_x / width.max(1.0)) * 2.0 - 1.0;
        let ndc_y = -(client_y / height.max(1.0)) * 2.0 + 1.0;
        let inv_vp = self.view_proj_matrix().invert()?;
        let near_pt = inv_vp.transform_point_perspective(ndc_x, ndc_y, -1.0);
        let far_pt = inv_vp.transform_point_perspective(ndc_x, ndc_y, 1.0);
        let dir = far_pt.sub(near_pt).normalize();
        Some(Ray {
            origin: self.eye(),
            dir,
        })
    }

    /// Projects a world point to viewport CSS pixels `(x, y)` if in front of the camera.
    #[must_use]
    pub fn world_to_screen(&self, world: [f32; 3], width: f32, height: f32) -> Option<[f32; 2]> {
        let ndc = self
            .view_proj_matrix()
            .project_point(Vec3::from_array(world))?;
        if ndc[2] < -1.0 || ndc[2] > 1.0 {
            return None;
        }
        let sx = (ndc[0] + 1.0) * 0.5 * width;
        let sy = (1.0 - ndc[1]) * 0.5 * height;
        Some([sx, sy])
    }
}

/// Axis-aligned bounding box for fast sky-click rejection before sphere picking.
#[derive(Clone, Copy, Debug)]
pub struct Aabb {
    pub min: Vec3,
    pub max: Vec3,
}

impl Aabb {
    #[must_use]
    pub fn from_nodes(nodes: &[SolidNode]) -> Self {
        let mut min = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        let mut max = Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for n in nodes {
            min.x = min.x.min(n.world[0] - SPHERE_RADIUS);
            min.y = min.y.min(n.world[1] - SPHERE_RADIUS);
            min.z = min.z.min(n.world[2] - SPHERE_RADIUS);
            max.x = max.x.max(n.world[0] + SPHERE_RADIUS);
            max.y = max.y.max(n.world[1] + SPHERE_RADIUS);
            max.z = max.z.max(n.world[2] + SPHERE_RADIUS);
        }
        Self { min, max }
    }

    #[must_use]
    #[inline]
    pub fn intersects_ray(self, ray: Ray) -> bool {
        let mut tmin = 0.0_f32;
        let mut tmax = f32::INFINITY;
        let axes = [
            (ray.origin.x, ray.dir.x, self.min.x, self.max.x),
            (ray.origin.y, ray.dir.y, self.min.y, self.max.y),
            (ray.origin.z, ray.dir.z, self.min.z, self.max.z),
        ];
        for (o, d, bmin, bmax) in axes {
            if d.abs() < 1e-8 {
                if o < bmin || o > bmax {
                    return false;
                }
            } else {
                let inv_d = 1.0 / d;
                let mut t1 = (bmin - o) * inv_d;
                let mut t2 = (bmax - o) * inv_d;
                if t1 > t2 {
                    std::mem::swap(&mut t1, &mut t2);
                }
                tmin = tmin.max(t1);
                tmax = tmax.min(t2);
                if tmin > tmax {
                    return false;
                }
            }
        }
        true
    }
}

/// Finds the closest visible solid structure node along `ray`, respecting cutaway bounds
/// and outer-shell visibility.
#[must_use]
pub fn pick_structure_node(
    ray: Ray,
    bounds: Aabb,
    nodes: &[SolidNode],
    clip_max: [f32; 3],
    include_outer: bool,
    include_inner: bool,
) -> Option<(usize, f32)> {
    if (!include_outer && !include_inner) || !bounds.intersects_ray(ray) {
        return None;
    }
    let mut best_idx = None;
    let mut best_t = f32::INFINITY;
    for (i, node) in nodes.iter().enumerate() {
        if node.is_outer_shell() {
            if !include_outer {
                continue;
            }
        } else if !include_inner {
            continue;
        }
        if node.world[0] > clip_max[0] || node.world[1] > clip_max[1] || node.world[2] > clip_max[2]
        {
            continue;
        }
        if let Some(t) = ray.intersect_sphere(Vec3::from_array(node.world), SPHERE_RADIUS) {
            if t < best_t {
                best_t = t;
                best_idx = Some(i);
            }
        }
    }
    best_idx.map(|i| (i, best_t))
}

/// Finds the closest active agent along `ray` (slightly generous radius for touch picking).
#[must_use]
pub fn pick_active_agent(ray: Ray, sim: &Simulator) -> Option<(u32, f32)> {
    let pick_radius = SPHERE_RADIUS * 1.18;
    let mut best_id = None;
    let mut best_t = f32::INFINITY;
    for (id, agent) in sim.active_agent_entries() {
        let pose = agent.render_pose();
        if let Some(t) = ray.intersect_sphere(Vec3::from_array(pose.position), pick_radius) {
            if t < best_t {
                best_t = t;
                best_id = Some(id);
            }
        }
    }
    best_id.map(|id| (id, best_t))
}
