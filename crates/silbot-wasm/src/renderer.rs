//! Pure-Rust WebGL2 instanced 3D renderer (`#![forbid(unsafe_code)]`).
//!
//! Supports Full / Cavity Shell / X-Ray / Particles-Only modes, live 3D X/Y/Z
//! cutaway slice planes, unfilled cavity overlay, hover ghost funnel, selected
//! agent highlight, the 12-neighbour local view, circuit tubes and hole-boundary marks.
//!
//! Every colour is a slot of the `u_palette` uniform, filled from the page's design tokens
//! (`set_palette`), so the scene follows the light and dark themes; a theme change cross-fades.

use crate::camera::OrbitCamera;
use crate::mesh::{build_inverted_cone, build_sphere, MeshData};
use crate::scene::{pack_cavity, pack_solidified, pal, push_sphere, Slot};
use crate::shaders::{FRAGMENT_SHADER, PALETTE_SLOTS, VERTEX_SHADER};
use silbot_core::config::{FUNNEL_HEIGHT, FUNNEL_RADIUS, FUNNEL_Y_OFFSET, SPHERE_RADIUS};
use silbot_core::SPHERE_INSTANCE_FLOATS;
use wasm_bindgen::JsCast;
use web_sys::{
    HtmlCanvasElement, WebGl2RenderingContext as GL, WebGlBuffer, WebGlProgram, WebGlShader,
    WebGlUniformLocation, WebGlVertexArrayObject,
};

const INSTANCE_STRIDE_BYTES: i32 = (SPHERE_INSTANCE_FLOATS * 4) as i32;
/// Seconds a theme change takes to cross-fade in the scene.
const PALETTE_FADE_SECONDS: f32 = 0.25;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StructureViewMode {
    Full,
    Shell,
    XRay,
    AgentsOnly,
}

impl StructureViewMode {
    #[must_use]
    pub fn from_key(key: &str) -> Self {
        match key {
            "shell" => Self::Shell,
            "xray" => Self::XRay,
            "agents" => Self::AgentsOnly,
            _ => Self::Full,
        }
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Full => "full",
            Self::Shell => "shell",
            Self::XRay => "xray",
            Self::AgentsOnly => "agents",
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct RenderOptions {
    pub view_mode: StructureViewMode,
    pub show_cavity: bool,
    pub clip_max: [f32; 3],
}

struct InstancedLayer {
    vao: WebGlVertexArrayObject,
    instance_buf: WebGlBuffer,
    index_count: i32,
    instance_count: i32,
    capacity_floats: usize,
    staging: js_sys::Float32Array,
}

impl InstancedLayer {
    fn new(
        gl: &GL,
        mesh_vbo: &WebGlBuffer,
        mesh_ebo: &WebGlBuffer,
        index_count: i32,
        initial_instances: usize,
        usage: u32,
    ) -> Result<Self, String> {
        let vao = gl
            .create_vertex_array()
            .ok_or("failed to create WebGL2 VAO")?;
        let instance_buf = gl
            .create_buffer()
            .ok_or("failed to create WebGL2 instance buffer")?;

        gl.bind_vertex_array(Some(&vao));

        // Shared mesh geometry: [px, py, pz, nx, ny, nz]
        gl.bind_buffer(GL::ARRAY_BUFFER, Some(mesh_vbo));
        gl.bind_buffer(GL::ELEMENT_ARRAY_BUFFER, Some(mesh_ebo));
        gl.enable_vertex_attrib_array(0);
        gl.vertex_attrib_pointer_with_i32(0, 3, GL::FLOAT, false, 24, 0);
        gl.enable_vertex_attrib_array(1);
        gl.vertex_attrib_pointer_with_i32(1, 3, GL::FLOAT, false, 24, 12);

        let cap_floats = initial_instances.max(16) * SPHERE_INSTANCE_FLOATS;
        gl.bind_buffer(GL::ARRAY_BUFFER, Some(&instance_buf));
        gl.buffer_data_with_i32(GL::ARRAY_BUFFER, (cap_floats * 4) as i32, usage);

        gl.enable_vertex_attrib_array(2);
        gl.vertex_attrib_pointer_with_i32(2, 3, GL::FLOAT, false, INSTANCE_STRIDE_BYTES, 0);
        gl.vertex_attrib_divisor(2, 1);

        gl.enable_vertex_attrib_array(3);
        gl.vertex_attrib_pointer_with_i32(3, 4, GL::FLOAT, false, INSTANCE_STRIDE_BYTES, 12);
        gl.vertex_attrib_divisor(3, 1);

        gl.enable_vertex_attrib_array(4);
        gl.vertex_attrib_pointer_with_i32(4, 3, GL::FLOAT, false, INSTANCE_STRIDE_BYTES, 28);
        gl.vertex_attrib_divisor(4, 1);

        gl.enable_vertex_attrib_array(5);
        gl.vertex_attrib_pointer_with_i32(5, 3, GL::FLOAT, false, INSTANCE_STRIDE_BYTES, 40);
        gl.vertex_attrib_divisor(5, 1);

        gl.enable_vertex_attrib_array(6);
        gl.vertex_attrib_pointer_with_i32(6, 2, GL::FLOAT, false, INSTANCE_STRIDE_BYTES, 52);
        gl.vertex_attrib_divisor(6, 1);

        gl.bind_vertex_array(None);

        Ok(Self {
            vao,
            instance_buf,
            index_count,
            instance_count: 0,
            capacity_floats: cap_floats,
            staging: js_sys::Float32Array::new_with_length(cap_floats as u32),
        })
    }

    #[allow(clippy::cast_possible_truncation)]
    fn upload(&mut self, gl: &GL, data: &[f32], usage: u32) {
        let count = data.len() / SPHERE_INSTANCE_FLOATS;
        if count == 0 && self.instance_count == 0 {
            return;
        }
        self.instance_count = count as i32;
        if data.is_empty() {
            return;
        }
        gl.bind_buffer(GL::ARRAY_BUFFER, Some(&self.instance_buf));
        if data.len() > self.capacity_floats {
            let new_cap = data.len().next_power_of_two();
            self.capacity_floats = new_cap;
            self.staging = js_sys::Float32Array::new_with_length(new_cap as u32);
            gl.buffer_data_with_i32(GL::ARRAY_BUFFER, (new_cap * 4) as i32, usage);
        }
        let view = self.staging.subarray(0, data.len() as u32);
        view.copy_from(data);
        gl.buffer_sub_data_with_i32_and_array_buffer_view(GL::ARRAY_BUFFER, 0, &view);
    }

    #[allow(clippy::cast_possible_truncation)]
    fn append_or_grow(
        &mut self,
        gl: &GL,
        start_instance: usize,
        delta_data: &[f32],
        full_pack: impl FnOnce(&mut Vec<f32>),
        scratch: &mut Vec<f32>,
        usage: u32,
    ) {
        let delta_instances = delta_data.len() / SPHERE_INSTANCE_FLOATS;
        let total_instances = start_instance + delta_instances;
        let total_floats = total_instances * SPHERE_INSTANCE_FLOATS;
        if total_floats <= self.capacity_floats {
            gl.bind_buffer(GL::ARRAY_BUFFER, Some(&self.instance_buf));
            let view = self.staging.subarray(0, delta_data.len() as u32);
            view.copy_from(delta_data);
            let byte_offset = (start_instance * SPHERE_INSTANCE_FLOATS * 4) as i32;
            gl.buffer_sub_data_with_i32_and_array_buffer_view(GL::ARRAY_BUFFER, byte_offset, &view);
            self.instance_count = total_instances as i32;
        } else {
            full_pack(scratch);
            self.upload(gl, scratch, usage);
        }
    }

    fn draw(&self, gl: &GL) {
        if self.instance_count <= 0 {
            return;
        }
        gl.bind_vertex_array(Some(&self.vao));
        gl.draw_elements_instanced_with_i32(
            GL::TRIANGLES,
            self.index_count,
            GL::UNSIGNED_SHORT,
            0,
            self.instance_count,
        );
    }
}

pub struct WebGlRenderer {
    gl: GL,
    program: WebGlProgram,
    u_view: WebGlUniformLocation,
    u_view_proj: WebGlUniformLocation,
    u_camera_pos: WebGlUniformLocation,
    u_light_dir: WebGlUniformLocation,
    u_fog_color: WebGlUniformLocation,
    u_fog_density: WebGlUniformLocation,
    u_clip_max: WebGlUniformLocation,
    u_clip_enabled: WebGlUniformLocation,
    u_alpha: WebGlUniformLocation,
    u_palette: WebGlUniformLocation,
    /// Palette now on screen, the one it fades from, and the one the tokens ask for (rgb per slot).
    palette: [f32; PALETTE_SLOTS * 3],
    palette_from: [f32; PALETTE_SLOTS * 3],
    palette_target: [f32; PALETTE_SLOTS * 3],
    palette_fade: f32,
    palette_set: bool,
    _sphere_vbo: WebGlBuffer,
    _sphere_ebo: WebGlBuffer,
    _cone_vbo: WebGlBuffer,
    _cone_ebo: WebGlBuffer,
    outer_shell_layer: InstancedLayer,
    inner_rim_layer: InstancedLayer,
    solidified_layer: InstancedLayer,
    agents_layer: InstancedLayer,
    funnels_layer: InstancedLayer,
    cavity_layer: InstancedLayer,
    highlight_layer: InstancedLayer,
    ghost_funnel_layer: InstancedLayer,
    local_view_layer: InstancedLayer,
    marks_layer: InstancedLayer,
    bonds_layer: InstancedLayer,
    uploaded_solidified: usize,
    uploaded_funnels: usize,
    uploaded_cavity_count: usize,
    scratch: Vec<f32>,
}

impl WebGlRenderer {
    pub fn new(
        canvas: &HtmlCanvasElement,
        outer_shell_data: &[f32],
        inner_rim_data: &[f32],
    ) -> Result<Self, String> {
        let opts = js_sys::Object::new();
        let _ = js_sys::Reflect::set(&opts, &"antialias".into(), &true.into());
        let _ = js_sys::Reflect::set(&opts, &"alpha".into(), &false.into());
        let _ = js_sys::Reflect::set(&opts, &"powerPreference".into(), &"high-performance".into());
        let ctx = canvas
            .get_context_with_context_options("webgl2", &opts)
            .map_err(|e| format!("webgl2 context error: {e:?}"))?
            .ok_or("WebGL2 is not supported in this browser")?;
        let gl: GL = ctx
            .dyn_into::<GL>()
            .map_err(|_| "failed to cast WebGL2 context")?;

        let program = link_program(&gl, VERTEX_SHADER, FRAGMENT_SHADER)?;
        let u_view = gl
            .get_uniform_location(&program, "u_view")
            .ok_or("missing u_view")?;
        let u_view_proj = gl
            .get_uniform_location(&program, "u_view_proj")
            .ok_or("missing u_view_proj")?;
        let u_camera_pos = gl
            .get_uniform_location(&program, "u_camera_pos")
            .ok_or("missing u_camera_pos")?;
        let u_light_dir = gl
            .get_uniform_location(&program, "u_light_dir")
            .ok_or("missing u_light_dir")?;
        let u_fog_color = gl
            .get_uniform_location(&program, "u_fog_color")
            .ok_or("missing u_fog_color")?;
        let u_fog_density = gl
            .get_uniform_location(&program, "u_fog_density")
            .ok_or("missing u_fog_density")?;
        let u_clip_max = gl
            .get_uniform_location(&program, "u_clip_max")
            .ok_or("missing u_clip_max")?;
        let u_clip_enabled = gl
            .get_uniform_location(&program, "u_clip_enabled")
            .ok_or("missing u_clip_enabled")?;
        let u_alpha = gl
            .get_uniform_location(&program, "u_alpha")
            .ok_or("missing u_alpha")?;
        let u_palette = gl
            .get_uniform_location(&program, "u_palette")
            .ok_or("missing u_palette")?;

        let sphere = build_sphere(SPHERE_RADIUS, 20, 16);
        let (sphere_vbo, sphere_ebo, sphere_idx_count) = upload_mesh(&gl, &sphere)?;

        let cone = build_inverted_cone(FUNNEL_RADIUS, FUNNEL_HEIGHT, 24);
        let (cone_vbo, cone_ebo, cone_idx_count) = upload_mesh(&gl, &cone)?;

        let mut outer_shell_layer = InstancedLayer::new(
            &gl,
            &sphere_vbo,
            &sphere_ebo,
            sphere_idx_count,
            (outer_shell_data.len() / SPHERE_INSTANCE_FLOATS).max(16),
            GL::STATIC_DRAW,
        )?;
        outer_shell_layer.upload(&gl, outer_shell_data, GL::STATIC_DRAW);

        let mut inner_rim_layer = InstancedLayer::new(
            &gl,
            &sphere_vbo,
            &sphere_ebo,
            sphere_idx_count,
            (inner_rim_data.len() / SPHERE_INSTANCE_FLOATS).max(16),
            GL::STATIC_DRAW,
        )?;
        inner_rim_layer.upload(&gl, inner_rim_data, GL::STATIC_DRAW);

        let solidified_layer = InstancedLayer::new(
            &gl,
            &sphere_vbo,
            &sphere_ebo,
            sphere_idx_count,
            128,
            GL::DYNAMIC_DRAW,
        )?;
        let agents_layer = InstancedLayer::new(
            &gl,
            &sphere_vbo,
            &sphere_ebo,
            sphere_idx_count,
            128,
            GL::DYNAMIC_DRAW,
        )?;
        let funnels_layer = InstancedLayer::new(
            &gl,
            &cone_vbo,
            &cone_ebo,
            cone_idx_count,
            16,
            GL::DYNAMIC_DRAW,
        )?;
        let cavity_layer = InstancedLayer::new(
            &gl,
            &sphere_vbo,
            &sphere_ebo,
            sphere_idx_count,
            256,
            GL::DYNAMIC_DRAW,
        )?;
        let highlight_layer = InstancedLayer::new(
            &gl,
            &sphere_vbo,
            &sphere_ebo,
            sphere_idx_count,
            16,
            GL::DYNAMIC_DRAW,
        )?;
        let ghost_funnel_layer = InstancedLayer::new(
            &gl,
            &cone_vbo,
            &cone_ebo,
            cone_idx_count,
            16,
            GL::DYNAMIC_DRAW,
        )?;
        let local_view_layer = InstancedLayer::new(
            &gl,
            &sphere_vbo,
            &sphere_ebo,
            sphere_idx_count,
            64,
            GL::DYNAMIC_DRAW,
        )?;
        let marks_layer = InstancedLayer::new(
            &gl,
            &sphere_vbo,
            &sphere_ebo,
            sphere_idx_count,
            128,
            GL::DYNAMIC_DRAW,
        )?;
        let bonds_layer = InstancedLayer::new(
            &gl,
            &sphere_vbo,
            &sphere_ebo,
            sphere_idx_count,
            256,
            GL::DYNAMIC_DRAW,
        )?;

        gl.enable(GL::DEPTH_TEST);
        gl.depth_func(GL::LESS);
        gl.enable(GL::CULL_FACE);
        gl.cull_face(GL::BACK);
        gl.blend_func(GL::SRC_ALPHA, GL::ONE_MINUS_SRC_ALPHA);

        Ok(Self {
            gl,
            program,
            u_view,
            u_view_proj,
            u_camera_pos,
            u_light_dir,
            u_fog_color,
            u_fog_density,
            u_clip_max,
            u_clip_enabled,
            u_alpha,
            u_palette,
            // Mid grey until the page hands over its tokens, so a missing palette is visible, not black.
            palette: [0.5; PALETTE_SLOTS * 3],
            palette_from: [0.5; PALETTE_SLOTS * 3],
            palette_target: [0.5; PALETTE_SLOTS * 3],
            palette_fade: 1.0,
            palette_set: false,
            _sphere_vbo: sphere_vbo,
            _sphere_ebo: sphere_ebo,
            _cone_vbo: cone_vbo,
            _cone_ebo: cone_ebo,
            outer_shell_layer,
            inner_rim_layer,
            solidified_layer,
            agents_layer,
            funnels_layer,
            cavity_layer,
            highlight_layer,
            ghost_funnel_layer,
            local_view_layer,
            marks_layer,
            bonds_layer,
            uploaded_solidified: 0,
            uploaded_funnels: 0,
            uploaded_cavity_count: usize::MAX,
            scratch: Vec::with_capacity(1024),
        })
    }

    /// Replaces the static structure buffers (called on preset switch / reset).
    pub fn set_structure(&mut self, outer_shell_data: &[f32], inner_rim_data: &[f32]) {
        self.outer_shell_layer
            .upload(&self.gl, outer_shell_data, GL::STATIC_DRAW);
        self.inner_rim_layer
            .upload(&self.gl, inner_rim_data, GL::STATIC_DRAW);
        self.uploaded_solidified = usize::MAX;
        self.uploaded_funnels = usize::MAX;
        self.uploaded_cavity_count = usize::MAX;
    }

    pub fn resize(&self, pixel_w: i32, pixel_h: i32) {
        self.gl.viewport(0, 0, pixel_w.max(1), pixel_h.max(1));
    }

    /// Takes the page's token colours (`rgb` per slot, in `[0, 1]`). The first palette, and any
    /// palette with `animate` off, applies at once; later ones cross-fade.
    pub fn set_palette(&mut self, rgb: &[f32], animate: bool) {
        let n = rgb.len().min(PALETTE_SLOTS * 3);
        self.palette_target[..n].copy_from_slice(&rgb[..n]);
        if animate && self.palette_set {
            self.palette_from = self.palette;
            self.palette_fade = 0.0;
        } else {
            self.palette = self.palette_target;
            self.palette_fade = 1.0;
        }
        self.palette_set = true;
    }

    /// Advances the cross-fade by `dt` seconds; returns `true` while it is still running.
    pub fn advance_palette(&mut self, dt: f32) -> bool {
        if self.palette_fade >= 1.0 {
            return false;
        }
        self.palette_fade = (self.palette_fade + dt / PALETTE_FADE_SECONDS).min(1.0);
        let t = self.palette_fade;
        for i in 0..self.palette.len() {
            self.palette[i] =
                self.palette_from[i] + (self.palette_target[i] - self.palette_from[i]) * t;
        }
        true
    }

    /// The palette the tokens asked for, slot by slot (for the page checks).
    #[must_use]
    pub fn palette_target(&self) -> &[f32] {
        &self.palette_target
    }

    pub fn sync_solidified(&mut self, positions: &[[f32; 3]]) {
        if positions.len() == self.uploaded_solidified {
            return;
        }
        if self.uploaded_solidified != usize::MAX && positions.len() > self.uploaded_solidified {
            let delta = &positions[self.uploaded_solidified..];
            let mut delta_buf = Vec::new();
            pack_solidified(delta, &mut delta_buf);
            let start = self.uploaded_solidified;
            self.solidified_layer.append_or_grow(
                &self.gl,
                start,
                &delta_buf,
                |s| pack_solidified(positions, s),
                &mut self.scratch,
                GL::DYNAMIC_DRAW,
            );
        } else {
            pack_solidified(positions, &mut self.scratch);
            self.solidified_layer
                .upload(&self.gl, &self.scratch, GL::DYNAMIC_DRAW);
        }
        self.uploaded_solidified = positions.len();
    }

    pub fn sync_funnels(&mut self, positions: &[[f32; 3]]) {
        if positions.len() == self.uploaded_funnels {
            return;
        }
        self.scratch.clear();
        self.scratch
            .reserve(positions.len() * SPHERE_INSTANCE_FLOATS);
        let [r, g, b] = pal(Slot::Home);
        for &p in positions {
            self.scratch.extend_from_slice(&[
                p[0],
                p[1] + FUNNEL_Y_OFFSET,
                p[2],
                0.0,
                0.0,
                0.0,
                1.0,
                1.0,
                1.0,
                1.0,
                r,
                g,
                b,
                0.45,
                0.8,
            ]);
        }
        self.funnels_layer
            .upload(&self.gl, &self.scratch, GL::DYNAMIC_DRAW);
        self.uploaded_funnels = positions.len();
    }

    pub fn sync_agents(&mut self, agent_instances: &[f32]) {
        self.agents_layer
            .upload(&self.gl, agent_instances, GL::DYNAMIC_DRAW);
    }

    pub fn sync_cavity_markers(&mut self, positions: &[[f32; 3]], enabled: bool) {
        if !enabled {
            return;
        }
        if positions.len() == self.uploaded_cavity_count {
            return;
        }
        pack_cavity(positions, &mut self.scratch);
        self.cavity_layer
            .upload(&self.gl, &self.scratch, GL::DYNAMIC_DRAW);
        self.uploaded_cavity_count = positions.len();
    }

    /// Updates optional hover ghost funnel (on a purple top node) and selection halo.
    pub fn sync_overlays(
        &mut self,
        hover_funnel_world: Option<([f32; 3], bool /* is_remove */)>,
        selected_agent_world: Option<[f32; 3]>,
    ) {
        if let Some((p, is_remove)) = hover_funnel_world {
            // Danger when the click would remove a funnel, safe when it would place one.
            let color = if is_remove {
                pal(Slot::Danger)
            } else {
                pal(Slot::Safe)
            };
            let data = [
                p[0],
                p[1] + FUNNEL_Y_OFFSET,
                p[2],
                0.0,
                0.0,
                0.0,
                1.0,
                1.03,
                1.03,
                1.03,
                color[0],
                color[1],
                color[2],
                0.35,
                0.4,
            ];
            self.ghost_funnel_layer
                .upload(&self.gl, &data, GL::DYNAMIC_DRAW);
        } else {
            self.ghost_funnel_layer
                .upload(&self.gl, &[], GL::DYNAMIC_DRAW);
        }

        if let Some(p) = selected_agent_world {
            self.scratch.clear();
            push_sphere(&mut self.scratch, p, 1.32, pal(Slot::Accent), 0.2, 0.1);
            self.highlight_layer
                .upload(&self.gl, &self.scratch, GL::DYNAMIC_DRAW);
        } else {
            self.highlight_layer.upload(&self.gl, &[], GL::DYNAMIC_DRAW);
        }
    }

    /// The translucent spheres of a particle's 12 neighbour cells (pre-packed instances).
    pub fn sync_local_view(&mut self, instances: &[f32]) {
        self.local_view_layer
            .upload(&self.gl, instances, GL::DYNAMIC_DRAW);
    }

    /// Translucent marks on lattice cells: hole boundaries (pre-packed instances).
    pub fn sync_marks(&mut self, instances: &[f32]) {
        self.marks_layer
            .upload(&self.gl, instances, GL::DYNAMIC_DRAW);
    }

    /// Opaque tubes along bonds: circuits and local links (pre-packed instances).
    pub fn sync_bonds(&mut self, instances: &[f32]) {
        self.bonds_layer
            .upload(&self.gl, instances, GL::DYNAMIC_DRAW);
    }

    pub fn render(&self, camera: &OrbitCamera, opts: RenderOptions) {
        let gl = &self.gl;
        // Clear colour and fog are the page's `--canvas`.
        let (bg_r, bg_g, bg_b) = (self.palette[0], self.palette[1], self.palette[2]);
        gl.clear_color(bg_r, bg_g, bg_b, 1.0);
        gl.clear(GL::COLOR_BUFFER_BIT | GL::DEPTH_BUFFER_BIT);
        gl.use_program(Some(&self.program));
        gl.uniform3fv_with_f32_array(Some(&self.u_palette), &self.palette);

        let view = camera.view_matrix();
        let vp = camera.proj_matrix().mul(view);
        let eye = camera.eye();

        gl.uniform_matrix4fv_with_f32_array(Some(&self.u_view), false, &view.m);
        gl.uniform_matrix4fv_with_f32_array(Some(&self.u_view_proj), false, &vp.m);
        gl.uniform3f(Some(&self.u_camera_pos), eye.x, eye.y, eye.z);
        gl.uniform3f(Some(&self.u_light_dir), 25.0, 35.0, -5.0);
        gl.uniform3f(Some(&self.u_fog_color), bg_r, bg_g, bg_b);
        gl.uniform1f(Some(&self.u_fog_density), 0.015);
        gl.uniform3f(
            Some(&self.u_clip_max),
            opts.clip_max[0],
            opts.clip_max[1],
            opts.clip_max[2],
        );

        // 1. Opaque pass
        gl.disable(GL::BLEND);
        gl.depth_mask(true);
        gl.uniform1f(Some(&self.u_alpha), 1.0);

        // Structure layers honor the 3D cutaway slice planes.
        gl.uniform1f(Some(&self.u_clip_enabled), 1.0);
        match opts.view_mode {
            StructureViewMode::Full => {
                self.outer_shell_layer.draw(gl);
                self.inner_rim_layer.draw(gl);
            }
            StructureViewMode::Shell | StructureViewMode::XRay => {
                self.inner_rim_layer.draw(gl);
            }
            StructureViewMode::AgentsOnly => {}
        }

        // Solidified walls, active agents, and funnels stay visible even past the structure clip plane.
        gl.uniform1f(Some(&self.u_clip_enabled), 0.0);
        self.solidified_layer.draw(gl);
        self.agents_layer.draw(gl);
        self.bonds_layer.draw(gl);
        self.funnels_layer.draw(gl);

        // 2. Translucent pass (unfilled cavity markers, X-Ray outer shell, hover ghost, selection halo)
        let need_blend = opts.show_cavity
            || opts.view_mode == StructureViewMode::XRay
            || self.ghost_funnel_layer.instance_count > 0
            || self.highlight_layer.instance_count > 0
            || self.local_view_layer.instance_count > 0
            || self.marks_layer.instance_count > 0;
        if need_blend {
            gl.enable(GL::BLEND);
            gl.depth_mask(false);

            if opts.show_cavity {
                gl.uniform1f(Some(&self.u_clip_enabled), 0.0);
                gl.uniform1f(Some(&self.u_alpha), 0.42);
                self.cavity_layer.draw(gl);
            }

            if self.marks_layer.instance_count > 0 {
                gl.uniform1f(Some(&self.u_clip_enabled), 0.0);
                gl.uniform1f(Some(&self.u_alpha), 0.55);
                self.marks_layer.draw(gl);
            }

            if self.local_view_layer.instance_count > 0 {
                gl.uniform1f(Some(&self.u_clip_enabled), 0.0);
                gl.uniform1f(Some(&self.u_alpha), 0.38);
                self.local_view_layer.draw(gl);
            }

            if self.highlight_layer.instance_count > 0 {
                gl.uniform1f(Some(&self.u_clip_enabled), 0.0);
                gl.uniform1f(Some(&self.u_alpha), 0.40);
                self.highlight_layer.draw(gl);
            }

            if self.ghost_funnel_layer.instance_count > 0 {
                gl.uniform1f(Some(&self.u_clip_enabled), 0.0);
                gl.uniform1f(Some(&self.u_alpha), 0.55);
                self.ghost_funnel_layer.draw(gl);
            }

            if opts.view_mode == StructureViewMode::XRay {
                gl.uniform1f(Some(&self.u_clip_enabled), 1.0);
                gl.uniform1f(Some(&self.u_alpha), 0.16);
                self.outer_shell_layer.draw(gl);
            }

            gl.depth_mask(true);
            gl.disable(GL::BLEND);
        }

        gl.bind_vertex_array(None);
    }
}

#[allow(clippy::cast_possible_truncation)]
fn upload_mesh(gl: &GL, mesh: &MeshData) -> Result<(WebGlBuffer, WebGlBuffer, i32), String> {
    let vbo = gl.create_buffer().ok_or("failed to create mesh VBO")?;
    gl.bind_buffer(GL::ARRAY_BUFFER, Some(&vbo));
    let verts = js_sys::Float32Array::from(mesh.vertices.as_slice());
    gl.buffer_data_with_array_buffer_view(GL::ARRAY_BUFFER, &verts, GL::STATIC_DRAW);

    let ebo = gl.create_buffer().ok_or("failed to create mesh EBO")?;
    gl.bind_buffer(GL::ELEMENT_ARRAY_BUFFER, Some(&ebo));
    let idx = js_sys::Uint16Array::from(mesh.indices.as_slice());
    gl.buffer_data_with_array_buffer_view(GL::ELEMENT_ARRAY_BUFFER, &idx, GL::STATIC_DRAW);

    Ok((vbo, ebo, mesh.indices.len() as i32))
}

fn compile_shader(gl: &GL, kind: u32, src: &str) -> Result<WebGlShader, String> {
    let shader = gl.create_shader(kind).ok_or("failed to create shader")?;
    gl.shader_source(&shader, src);
    gl.compile_shader(&shader);
    if gl
        .get_shader_parameter(&shader, GL::COMPILE_STATUS)
        .as_bool()
        .unwrap_or(false)
    {
        Ok(shader)
    } else {
        let log = gl.get_shader_info_log(&shader).unwrap_or_default();
        Err(format!("shader compile failed: {log}"))
    }
}

fn link_program(gl: &GL, vert_src: &str, frag_src: &str) -> Result<WebGlProgram, String> {
    let vert = compile_shader(gl, GL::VERTEX_SHADER, vert_src)?;
    let frag = compile_shader(gl, GL::FRAGMENT_SHADER, frag_src)?;
    let program = gl.create_program().ok_or("failed to create program")?;
    gl.attach_shader(&program, &vert);
    gl.attach_shader(&program, &frag);
    gl.link_program(&program);
    if gl
        .get_program_parameter(&program, GL::LINK_STATUS)
        .as_bool()
        .unwrap_or(false)
    {
        Ok(program)
    } else {
        let log = gl.get_program_info_log(&program).unwrap_or_default();
        Err(format!("program link failed: {log}"))
    }
}
