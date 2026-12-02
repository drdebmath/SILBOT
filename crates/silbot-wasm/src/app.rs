//! Complete interactive desktop + mobile SILBOT application driven from Rust/WASM.

use crate::camera::{
    pick_active_agent, pick_structure_node, Aabb, CameraPreset, OrbitCamera,
};
use crate::renderer::{RenderOptions, StructureViewMode, WebGlRenderer};
use silbot_core::{
    pack_structure_layers, AgentFrameBuffer, GridPos, Preset, SimConfig, Simulator, SolidNode,
};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::prelude::*;
use web_sys::{
    Document, Element, Event, HtmlAnchorElement, HtmlButtonElement, HtmlCanvasElement,
    HtmlElement, HtmlInputElement, HtmlSelectElement, KeyboardEvent, PointerEvent, WheelEvent,
    Window,
};

#[derive(Clone, Copy, Debug)]
struct ActivePointer {
    id: i32,
    button: i16,
    shift: bool,
    start_x: f32,
    start_y: f32,
    x: f32,
    y: f32,
    moved: bool,
}

pub(crate) struct AppState {
    window: Window,
    document: Document,
    canvas: HtmlCanvasElement,
    // Toolbar & HUD elements
    preset_sel: HtmlSelectElement,
    btn_play: HtmlButtonElement,
    ico_play: Element,
    lbl_play: Element,
    btn_autofill: HtmlButtonElement,
    lbl_autofill: Element,
    btn_inject: HtmlButtonElement,
    speed_sel: HtmlSelectElement,
    btn_controls: HtmlButtonElement,
    btn_log: HtmlButtonElement,
    log_badge: Element,
    hud_pct: Element,
    hud_bar: HtmlElement,
    agent_count_el: Element,
    solidified_el: Element,
    cavity_rem_el: Element,
    funnel_count_el: Element,
    sim_time_el: Element,
    perf_ms_el: Element,
    hud_hint_el: Element,
    // Drawers & overlays
    controls_drawer: HtmlElement,
    log_drawer: HtmlElement,
    event_log_el: Element,
    inspector_el: HtmlElement,
    insp_swatch: HtmlElement,
    insp_heading: Element,
    insp_state: Element,
    insp_dl: Element,
    help_modal: HtmlElement,
    hover_tip: HtmlElement,
    toast_el: HtmlElement,
    btn_restore_ui: HtmlButtonElement,
    // Control inputs
    chk_cavity: HtmlInputElement,
    slice_x: HtmlInputElement,
    slice_y: HtmlInputElement,
    slice_z: HtmlInputElement,
    slice_x_val: Element,
    slice_y_val: Element,
    slice_z_val: Element,
    inp_seed: HtmlInputElement,
    inp_spawn: HtmlInputElement,
    inp_spawn_val: Element,
    inp_speed: HtmlInputElement,
    inp_speed_val: Element,
    // Core simulation & renderer state
    preset: Preset,
    seed: u32,
    sim: Simulator,
    solid_nodes: Vec<SolidNode>,
    solid_bounds: Aabb,
    camera: OrbitCamera,
    renderer: WebGlRenderer,
    render_opts: RenderOptions,
    frame_buf: AgentFrameBuffer,
    cavity_coords_scratch: Vec<GridPos>,
    cavity_world_scratch: Vec<[f32; 3]>,
    // Interactive state
    playing: bool,
    speed_mult: f64,
    slice_pct: [f32; 3],
    pointers: Vec<ActivePointer>,
    hovered_funnel: Option<([f32; 3], bool)>,
    selected_agent: Option<u32>,
    unread_logs: usize,
    toast_until_ms: f64,
    viewport_w: f32,
    viewport_h: f32,
    last_ts: Option<f64>,
    last_hud_ts: f64,
    frame_count: u64,
    last_frame_ms: f64,
}

impl AppState {
    fn log_message(&mut self, message: &str) {
        let now = js_sys::Date::new_0();
        let h = now.get_hours();
        let m = now.get_minutes();
        let s = now.get_seconds();
        let time = format!("{h:02}:{m:02}:{s:02}");

        if let Ok(entry) = self.document.create_element("div") {
            entry.set_class_name("log-entry");
            if let Ok(span) = self.document.create_element("span") {
                span.set_class_name("log-time");
                span.set_text_content(Some(&format!("[{time}]")));
                let _ = entry.append_child(&span);
            }
            let text_node = self.document.create_text_node(&format!(" {message}"));
            let _ = entry.append_child(&text_node);
            let _ = self.event_log_el.append_child(&entry);
            self.event_log_el
                .set_scroll_top(self.event_log_el.scroll_height());
        }

        if self.log_drawer.hidden() {
            self.unread_logs += 1;
            self.log_badge.set_text_content(Some(&self.unread_logs.to_string()));
            let _ = self.log_badge.remove_attribute("hidden");
        }
    }

    fn flush_sim_logs(&mut self) {
        for msg in self.sim.drain_logs() {
            self.log_message(&msg);
        }
    }

    fn show_toast(&mut self, msg: &str) {
        self.toast_el.set_text_content(Some(msg));
        self.toast_el.set_hidden(false);
        let now = self.window.performance().map_or(0.0, |p| p.now());
        self.toast_until_ms = now + 2200.0;
    }

    fn sync_toolbar_buttons(&self) {
        let has_funnels = !self.sim.funnels().is_empty();
        self.btn_autofill.set_disabled(!has_funnels);
        self.btn_inject.set_disabled(!has_funnels);

        if self.playing {
            self.ico_play.set_text_content(Some("⏸"));
            self.lbl_play.set_text_content(Some("Pause"));
            self.btn_play.set_class_name("btn primary");
        } else {
            self.ico_play.set_text_content(Some("▶"));
            self.lbl_play.set_text_content(Some("Play"));
            self.btn_play.set_class_name("btn accent-green");
        }

        if self.sim.is_auto_filling() {
            self.lbl_autofill.set_text_content(Some("Stop Fill"));
            self.btn_autofill.set_class_name("btn accent-red");
        } else {
            self.lbl_autofill.set_text_content(Some("Auto-Fill"));
            self.btn_autofill.set_class_name("btn accent-green");
        }
    }

    #[allow(clippy::cast_precision_loss)]
    fn sync_hud(&mut self, force: bool) {
        let now = self.window.performance().map_or(0.0, |p| p.now());
        if !force && (now - self.last_hud_ts) < 60.0 {
            return;
        }
        self.last_hud_ts = now;

        let initial = self.sim.initial_cavity_cells();
        let remaining = self.sim.remaining_cavity_cells();
        let filled = initial.saturating_sub(remaining);
        let pct = if initial > 0 {
            (filled as f64 / initial as f64) * 100.0
        } else {
            100.0
        };

        self.hud_pct.set_text_content(Some(&format!("{pct:.1}%")));
        let _ = self
            .hud_bar
            .style()
            .set_property("width", &format!("{pct:.2}%"));
        self.agent_count_el
            .set_text_content(Some(&self.sim.active_agent_count().to_string()));
        self.solidified_el
            .set_text_content(Some(&self.sim.solidified_count().to_string()));
        self.cavity_rem_el
            .set_text_content(Some(&remaining.to_string()));
        self.funnel_count_el
            .set_text_content(Some(&self.sim.funnels().len().to_string()));
        self.sim_time_el
            .set_text_content(Some(&format!("{:.1}s", self.sim.sim_time())));
        self.perf_ms_el
            .set_text_content(Some(&format!("{:.1}ms", self.last_frame_ms)));

        if self.sim.funnels().is_empty() {
            self.hud_hint_el
                .set_text_content(Some("Tap a purple top node to place a funnel."));
            let _ = self.hud_hint_el.remove_attribute("hidden");
        } else if !self.sim.is_auto_filling() && self.sim.active_agent_count() == 0 {
            self.hud_hint_el
                .set_text_content(Some("Press Auto-Fill or +1 to inject particles."));
            let _ = self.hud_hint_el.remove_attribute("hidden");
        } else {
            let _ = self.hud_hint_el.set_attribute("hidden", "");
        }

        self.sync_inspector();
    }

    fn sync_inspector(&mut self) {
        let Some(agent_id) = self.selected_agent else {
            self.inspector_el.set_hidden(true);
            return;
        };
        let Some(info) = self.sim.inspect_agent(agent_id) else {
            self.selected_agent = None;
            self.inspector_el.set_hidden(true);
            return;
        };
        self.inspector_el.set_hidden(false);
        let hex = format!("#{:06x}", info.color_hex);
        let _ = self.insp_swatch.style().set_property("background", &hex);
        self.insp_heading
            .set_text_content(Some(&format!("Agent #{agent_id}")));
        self.insp_state
            .set_text_content(Some(info.state.as_str()));

        let last_str = info.last_pos.map_or_else(
            || "—".to_owned(),
            |p| format!("({}, {}, {})", p.x, p.y, p.z),
        );
        let html = format!(
            "<dt>Grid</dt><dd>({},{},{})</dd>\
             <dt>Target</dt><dd>({},{},{})</dd>\
             <dt>Progress</dt><dd>{:.0}%</dd>\
             <dt>Pref Dir</dt><dd>X:{:+} Z:{:+}</dd>\
             <dt>Last Cell</dt><dd>{}</dd>\
             <dt>Can Move</dt><dd>{}</dd>",
            info.pos.x,
            info.pos.y,
            info.pos.z,
            info.target.x,
            info.target.y,
            info.target.z,
            info.progress * 100.0,
            info.pref_dir_x,
            info.pref_dir_z,
            last_str,
            if info.can_move_further { "Yes" } else { "No (solidifies)" },
        );
        self.insp_dl.set_inner_html(&html);
    }

    fn update_clip_bounds(&mut self) {
        let min = self.solid_bounds.min;
        let max = self.solid_bounds.max;
        let margin = 0.6_f32;
        let calc = |lo: f32, hi: f32, pct: f32| -> f32 {
            if pct >= 99.5 {
                hi + 10.0
            } else {
                (lo - margin) + ((hi - lo) + 2.0 * margin) * (pct / 100.0)
            }
        };
        self.render_opts.clip_max = [
            calc(min.x, max.x, self.slice_pct[0]),
            calc(min.y, max.y, self.slice_pct[1]),
            calc(min.z, max.z, self.slice_pct[2]),
        ];
    }

    fn apply_preset(&mut self, preset: Preset, keep_funnels: bool) {
        let prev_funnels = if keep_funnels {
            self.sim.funnels().to_vec()
        } else {
            Vec::new()
        };
        let prev_autofill = keep_funnels && self.sim.is_auto_filling();

        self.preset = preset;
        let (mut cfg, preset_funnels, preset_autofill) = preset.build(self.seed);
        cfg.spawn_interval = self.sim.spawn_interval();
        cfg.agent_speed = self.sim.agent_speed();

        self.sim = Simulator::new(&cfg);
        self.solid_nodes = self.sim.build_structure();
        self.solid_bounds = Aabb::from_nodes(&self.solid_nodes);
        let (outer, inner) = pack_structure_layers(&self.solid_nodes);
        self.renderer.set_structure(&outer, &inner);

        let funnels_to_place = if keep_funnels {
            prev_funnels
        } else {
            preset_funnels
        };
        for f in funnels_to_place {
            self.sim.place_funnel_at_node(f);
        }
        let auto = if keep_funnels {
            prev_autofill && !self.sim.funnels().is_empty()
        } else {
            preset_autofill && !self.sim.funnels().is_empty()
        };
        self.sim.toggle_auto_fill(auto);
        self.playing = true;
        self.selected_agent = None;
        self.hovered_funnel = None;
        self.update_clip_bounds();
        self.flush_sim_logs();
        self.sync_toolbar_buttons();
        self.sync_hud(true);
        self.render_frame();
    }

    fn toggle_play(&mut self) {
        self.playing = !self.playing;
        self.sync_toolbar_buttons();
    }

    fn step_once(&mut self) {
        self.playing = false;
        self.sim.update(0.05);
        self.flush_sim_logs();
        self.sync_toolbar_buttons();
        self.sync_hud(true);
        self.render_frame();
    }

    fn toggle_autofill(&mut self) {
        if self.sim.funnels().is_empty() {
            return;
        }
        let next = !self.sim.is_auto_filling();
        self.sim.toggle_auto_fill(next);
        if next {
            self.playing = true;
            self.log_message("Auto-fill started. Injecting particles...");
        } else {
            self.log_message("Auto-fill stopped.");
        }
        self.sync_toolbar_buttons();
        self.sync_hud(true);
    }

    fn inject_once(&mut self) {
        if self.sim.funnels().is_empty() {
            return;
        }
        self.sim.inject_all_funnels();
        self.flush_sim_logs();
        self.sync_hud(true);
        self.render_frame();
    }

    fn set_view_mode(&mut self, mode: StructureViewMode) {
        self.render_opts.view_mode = mode;
        if let Ok(nodes) = self.document.query_selector_all("#view-mode .seg") {
            for i in 0..nodes.length() {
                if let Some(el) = nodes.get(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                    let is_active = el.get_attribute("data-mode").as_deref() == Some(mode.key());
                    let _ = el.class_list().toggle_with_force("active", is_active);
                }
            }
        }
        self.render_frame();
    }

    fn toggle_theme(&mut self) {
        self.render_opts.dark_theme = !self.render_opts.dark_theme;
        if let Some(root) = self.document.document_element() {
            if self.render_opts.dark_theme {
                let _ = root.set_attribute("data-theme", "dark");
            } else {
                let _ = root.remove_attribute("data-theme");
            }
        }
        if let Ok(Some(storage)) = self.window.local_storage() {
            let val = if self.render_opts.dark_theme {
                "dark"
            } else {
                "light"
            };
            let _ = storage.set_item("silbot-theme", val);
        }
        self.render_frame();
    }

    fn toggle_clean_view(&mut self) {
        if let Some(body) = self.document.body() {
            let clean = body.class_list().toggle("clean-view").unwrap_or(false);
            self.btn_restore_ui.set_hidden(!clean);
        }
    }

    fn set_controls_open(&mut self, open: bool) {
        self.controls_drawer.set_hidden(!open);
        let _ = self
            .btn_controls
            .set_attribute("aria-pressed", if open { "true" } else { "false" });
        // On narrow phones, only keep one bottom sheet open at a time.
        if open && self.viewport_w <= 760.0 {
            self.set_log_open(false);
        }
    }

    fn set_log_open(&mut self, open: bool) {
        self.log_drawer.set_hidden(!open);
        let _ = self
            .btn_log
            .set_attribute("aria-pressed", if open { "true" } else { "false" });
        if open {
            self.unread_logs = 0;
            let _ = self.log_badge.set_attribute("hidden", "");
            self.event_log_el
                .set_scroll_top(self.event_log_el.scroll_height());
            if self.viewport_w <= 760.0 {
                self.set_controls_open(false);
            }
        }
    }

    fn export_png(&mut self) {
        // Render fresh frame immediately before capture so buffer is guaranteed populated.
        self.render_frame();
        if let Ok(url) = self.canvas.to_data_url_with_type("image/png") {
            self.trigger_download(&url, "silbot-view.png");
            self.show_toast("Saved silbot-view.png");
        }
    }

    fn export_json(&mut self) {
        let funnels: Vec<[i32; 3]> = self.sim.funnels().iter().map(|f| [f.x, f.y, f.z]).collect();
        let cfg = serde_json::json!({
            "seed": self.seed,
            "steps": 5000,
            "dt": 0.1,
            "auto_fill": true,
            "funnels": funnels,
        });
        let text = serde_json::to_string_pretty(&cfg).unwrap_or_default();
        let encoded = js_sys::encode_uri_component(&text);
        let url = format!("data:application/json;charset=utf-8,{encoded}");
        self.trigger_download(&url, "silbot-config.json");
        self.show_toast("Exported silbot-config.json");
    }

    fn trigger_download(&self, href: &str, filename: &str) {
        if let Ok(el) = self.document.create_element("a") {
            if let Ok(a) = el.dyn_into::<HtmlAnchorElement>() {
                a.set_href(href);
                a.set_download(filename);
                a.click();
            }
        }
    }

    fn include_structure_flags(&self) -> (bool, bool) {
        match self.render_opts.view_mode {
            StructureViewMode::Full => (true, true),
            StructureViewMode::Shell | StructureViewMode::XRay => (false, true),
            StructureViewMode::AgentsOnly => (false, false),
        }
    }

    fn handle_hover(&mut self, client_x: f32, client_y: f32) {
        let rect = self.canvas.get_bounding_client_rect();
        #[allow(clippy::cast_possible_truncation)]
        let lx = client_x - rect.left() as f32;
        #[allow(clippy::cast_possible_truncation)]
        let ly = client_y - rect.top() as f32;

        let Some(ray) = self
            .camera
            .screen_ray(lx, ly, self.viewport_w, self.viewport_h)
        else {
            self.clear_hover();
            return;
        };

        let (inc_outer, inc_inner) = self.include_structure_flags();
        let agent_hit = pick_active_agent(ray, &self.sim);
        let struct_hit = pick_structure_node(
            ray,
            self.solid_bounds,
            &self.solid_nodes,
            self.render_opts.clip_max,
            inc_outer,
            inc_inner,
        );

        let agent_wins = match (agent_hit, struct_hit) {
            (Some((_, ta)), Some((_, ts))) => ta < ts,
            (Some(_), None) => true,
            _ => false,
        };

        if agent_wins {
            if let Some((aid, _)) = agent_hit {
                self.hovered_funnel = None;
                let _ = self.canvas.class_list().add_1("clickable");
                if let Some(info) = self.sim.inspect_agent(aid) {
                    self.position_tip(
                        client_x,
                        client_y,
                        &format!("Agent #{aid} ({}) · Click to inspect", info.state.as_str()),
                    );
                }
                return;
            }
        }

        if let Some((idx, _)) = struct_hit {
            let node = self.solid_nodes[idx];
            if node.is_top_clickable {
                let exists = self
                    .sim
                    .funnels()
                    .iter()
                    .any(|f| f.x == node.pos.x && f.z == node.pos.z);
                self.hovered_funnel = Some((node.world, exists));
                let _ = self.canvas.class_list().add_1("clickable");
                let action = if exists {
                    "Click to remove funnel"
                } else {
                    "Click to place funnel"
                };
                self.position_tip(
                    client_x,
                    client_y,
                    &format!(
                        "Grid({}, {}, {}) · {action}",
                        node.pos.x, node.pos.y, node.pos.z
                    ),
                );
                return;
            }
        }

        self.clear_hover();
    }

    fn clear_hover(&mut self) {
        self.hovered_funnel = None;
        self.hover_tip.set_hidden(true);
        let _ = self.canvas.class_list().remove_1("clickable");
    }

    fn position_tip(&self, client_x: f32, client_y: f32, text: &str) {
        self.hover_tip.set_text_content(Some(text));
        self.hover_tip.set_hidden(false);
        let x = (client_x + 14.0).min((self.viewport_w - 220.0).max(8.0));
        let y = (client_y - 34.0).max(8.0);
        let style = self.hover_tip.style();
        let _ = style.set_property("left", &format!("{x:.0}px"));
        let _ = style.set_property("top", &format!("{y:.0}px"));
    }

    fn handle_tap(&mut self, client_x: f32, client_y: f32) {
        let rect = self.canvas.get_bounding_client_rect();
        #[allow(clippy::cast_possible_truncation)]
        let lx = client_x - rect.left() as f32;
        #[allow(clippy::cast_possible_truncation)]
        let ly = client_y - rect.top() as f32;

        let Some(ray) = self
            .camera
            .screen_ray(lx, ly, self.viewport_w, self.viewport_h)
        else {
            return;
        };

        let (inc_outer, inc_inner) = self.include_structure_flags();
        let agent_hit = pick_active_agent(ray, &self.sim);
        let struct_hit = pick_structure_node(
            ray,
            self.solid_bounds,
            &self.solid_nodes,
            self.render_opts.clip_max,
            inc_outer,
            inc_inner,
        );

        let agent_wins = match (agent_hit, struct_hit) {
            (Some((_, ta)), Some((_, ts))) => ta < ts,
            (Some(_), None) => true,
            _ => false,
        };

        if agent_wins {
            if let Some((aid, _)) = agent_hit {
                self.selected_agent = Some(aid);
                self.sync_inspector();
                self.render_frame();
                return;
            }
        }

        if let Some((idx, _)) = struct_hit {
            let node = self.solid_nodes[idx];
            if node.is_top_clickable {
                let exists = self
                    .sim
                    .funnels()
                    .iter()
                    .any(|f| f.x == node.pos.x && f.z == node.pos.z);
                if exists {
                    self.sim.remove_funnel_at(node.pos.x, node.pos.z);
                } else {
                    self.sim.place_funnel_at_node(node.pos);
                }
                self.flush_sim_logs();
                self.sync_toolbar_buttons();
                self.sync_hud(true);
                self.render_frame();
                return;
            }
        }

        if self.selected_agent.is_some() {
            self.selected_agent = None;
            self.sync_inspector();
            self.render_frame();
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn resize(&mut self) {
        let w = self
            .window
            .inner_width()
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(1280.0)
            .max(1.0);
        let h = self
            .window
            .inner_height()
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(800.0)
            .max(1.0);
        let dpr = self.window.device_pixel_ratio().clamp(1.0, 2.0);
        let px_w = (w * dpr).round() as u32;
        let px_h = (h * dpr).round() as u32;

        self.canvas.set_width(px_w);
        self.canvas.set_height(px_h);
        self.viewport_w = w as f32;
        self.viewport_h = h as f32;
        self.camera.aspect = (w / h) as f32;
        self.renderer.resize(px_w as i32, px_h as i32);
    }

    fn tick(&mut self, ts_ms: f64) {
        let dt_wall = match self.last_ts {
            Some(prev) => ((ts_ms - prev) / 1000.0).clamp(0.0, 0.1),
            None => 0.0,
        };
        self.last_ts = Some(ts_ms);

        let perf_start = self.window.performance().map_or(0.0, |p| p.now());
        if self.toast_until_ms > 0.0 && perf_start >= self.toast_until_ms {
            self.toast_until_ms = 0.0;
            self.toast_el.set_hidden(true);
        }

        if self.playing && dt_wall > 0.0 {
            // Sub-step high speeds so movement & timer intervals remain accurate.
            let mut rem = dt_wall * self.speed_mult;
            let max_sub = 0.05;
            let mut substeps = 0;
            while rem > 1e-9 && substeps < 64 {
                let step_dt = rem.min(max_sub);
                self.sim.update(step_dt);
                rem -= step_dt;
                substeps += 1;
            }
            self.flush_sim_logs();
        }

        self.render_frame();
        if let Some(perf) = self.window.performance() {
            self.last_frame_ms = perf.now() - perf_start;
        }
        self.frame_count += 1;
        self.sync_hud(false);
    }

    fn render_frame(&mut self) {
        self.renderer
            .sync_solidified(self.sim.solidified_world_positions());
        self.renderer
            .sync_funnels(self.sim.funnel_world_positions());
        self.frame_buf.fill_from(&self.sim);
        self.renderer.sync_agents(&self.frame_buf.data);

        if self.render_opts.show_cavity {
            self.sim.collect_cavity_world_positions(
                &mut self.cavity_coords_scratch,
                &mut self.cavity_world_scratch,
            );
            self.renderer
                .sync_cavity_markers(&self.cavity_world_scratch, true);
        }

        let selected_world = self.selected_agent.and_then(|id| {
            self.sim
                .active_agent_entries()
                .find(|&(aid, _)| aid == id)
                .map(|(_, a)| a.render_pose().position)
        });
        self.renderer
            .sync_overlays(self.hovered_funnel, selected_world);
        self.renderer.render(&self.camera, self.render_opts);
    }
}

/// Interactive WASM app handle exposed to `window.silbot` for inspection and UI checks.
#[wasm_bindgen]
pub struct SilbotApp {
    state: Rc<RefCell<AppState>>,
    _listeners: Vec<Box<dyn std::any::Any>>,
}

#[wasm_bindgen]
impl SilbotApp {
    #[must_use]
    pub fn stats_json(&self) -> String {
        let s = self.state.borrow();
        serde_json::json!({
            "active_agents": s.sim.active_agent_count(),
            "solidified_count": s.sim.solidified_count(),
            "remaining_cavity": s.sim.remaining_cavity_cells(),
            "initial_cavity": s.sim.initial_cavity_cells(),
            "structure_nodes": s.solid_nodes.len(),
            "funnels": s.sim.funnels().len(),
            "is_auto_filling": s.sim.is_auto_filling(),
            "playing": s.playing,
            "view_mode": s.render_opts.view_mode.key(),
            "preset": s.preset.key(),
            "frames": s.frame_count,
            "last_frame_ms": s.last_frame_ms,
        })
        .to_string()
    }

    #[must_use]
    pub fn find_clickable_top_node_screen(&self) -> Box<[f32]> {
        let s = self.state.borrow();
        let (inc_outer, inc_inner) = s.include_structure_flags();
        for node in &s.solid_nodes {
            if !node.is_top_clickable || node.pos.y < s.sim.block().height - 1 {
                continue;
            }
            if let Some([sx, sy]) =
                s.camera
                    .world_to_screen(node.world, s.viewport_w, s.viewport_h)
            {
                if sx > 290.0 && sx < s.viewport_w - 250.0 && sy > 80.0 && sy < s.viewport_h - 80.0 {
                    if let Some(ray) = s.camera.screen_ray(sx, sy, s.viewport_w, s.viewport_h) {
                        if let Some((hit, _)) = pick_structure_node(
                            ray,
                            s.solid_bounds,
                            &s.solid_nodes,
                            s.render_opts.clip_max,
                            inc_outer,
                            inc_inner,
                        ) {
                            if s.solid_nodes[hit].is_top_clickable {
                                return Box::new([sx, sy]);
                            }
                        }
                    }
                }
            }
        }
        Box::new([])
    }

    pub fn step(&self, steps: u32, dt: f64) {
        let mut s = self.state.borrow_mut();
        for _ in 0..steps {
            s.sim.update(dt);
        }
        s.flush_sim_logs();
        s.sync_toolbar_buttons();
        s.sync_hud(true);
        s.render_frame();
    }
}

fn get_el(doc: &Document, id: &str) -> Result<Element, JsValue> {
    doc.get_element_by_id(id)
        .ok_or_else(|| JsValue::from_str(&format!("missing #{id}")))
}

fn get_html<T: JsCast>(doc: &Document, id: &str) -> Result<T, JsValue> {
    get_el(doc, id)?
        .dyn_into::<T>()
        .map_err(|_| JsValue::from_str(&format!("#{id} has unexpected element type")))
}

/// Mounts the full desktop + mobile pure-Rust WebGL2 SILBOT simulator into the page DOM.
#[allow(clippy::too_many_lines)]
pub fn mount_app(seed_opt: Option<u32>) -> Result<SilbotApp, JsValue> {
    let window = web_sys::window().ok_or("no global window")?;
    let document = window.document().ok_or("no document")?;

    let container = get_el(&document, "canvas-container")?;
    let canvas: HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
    canvas.set_id("silbot-canvas");
    container.set_inner_html("");
    container.append_child(&canvas)?;

    let preset_sel: HtmlSelectElement = get_html(&document, "preset")?;
    let btn_play: HtmlButtonElement = get_html(&document, "btn-play")?;
    let ico_play = get_el(&document, "ico-play")?;
    let lbl_play = get_el(&document, "lbl-play")?;
    let btn_step: HtmlButtonElement = get_html(&document, "btn-step")?;
    let btn_autofill: HtmlButtonElement = get_html(&document, "btn-autofill")?;
    let lbl_autofill = get_el(&document, "lbl-autofill")?;
    let btn_inject: HtmlButtonElement = get_html(&document, "btn-inject")?;
    let btn_reset: HtmlButtonElement = get_html(&document, "btn-reset")?;
    let speed_sel: HtmlSelectElement = get_html(&document, "speed")?;
    let btn_controls: HtmlButtonElement = get_html(&document, "btn-controls")?;
    let btn_log: HtmlButtonElement = get_html(&document, "btn-log")?;
    let log_badge = get_el(&document, "log-badge")?;

    let hud_pct = get_el(&document, "hud-pct")?;
    let hud_bar: HtmlElement = get_html(&document, "hud-bar")?;
    let agent_count_el = get_el(&document, "agent-count")?;
    let solidified_el = get_el(&document, "sim-step")?;
    let cavity_rem_el = get_el(&document, "cavity-rem")?;
    let funnel_count_el = get_el(&document, "funnel-count")?;
    let sim_time_el = get_el(&document, "sim-time")?;
    let perf_ms_el = get_el(&document, "perf-ms")?;
    let hud_hint_el = get_el(&document, "hud-hint")?;

    let controls_drawer: HtmlElement = get_html(&document, "controls-drawer")?;
    let close_controls: HtmlButtonElement = get_html(&document, "close-controls")?;
    let log_drawer: HtmlElement = get_html(&document, "log-drawer")?;
    let close_log: HtmlButtonElement = get_html(&document, "close-log")?;
    let btn_clear_log: HtmlButtonElement = get_html(&document, "btn-clear-log")?;
    let event_log_el = get_el(&document, "event-log")?;

    let inspector_el: HtmlElement = get_html(&document, "inspector")?;
    let insp_swatch: HtmlElement = get_html(&document, "insp-swatch")?;
    let insp_heading = get_el(&document, "insp-heading")?;
    let insp_state = get_el(&document, "insp-state")?;
    let insp_dl = get_el(&document, "insp-dl")?;
    let close_inspector: HtmlButtonElement = get_html(&document, "close-inspector")?;

    let help_modal: HtmlElement = get_html(&document, "help-modal")?;
    let close_help: HtmlButtonElement = get_html(&document, "close-help")?;
    let hover_tip: HtmlElement = get_html(&document, "hover-tip")?;
    let toast_el: HtmlElement = get_html(&document, "toast")?;
    let btn_restore_ui: HtmlButtonElement = get_html(&document, "btn-restore-ui")?;

    let chk_cavity: HtmlInputElement = get_html(&document, "chk-cavity")?;
    let slice_x: HtmlInputElement = get_html(&document, "slice-x")?;
    let slice_y: HtmlInputElement = get_html(&document, "slice-y")?;
    let slice_z: HtmlInputElement = get_html(&document, "slice-z")?;
    let slice_x_val = get_el(&document, "slice-x-val")?;
    let slice_y_val = get_el(&document, "slice-y-val")?;
    let slice_z_val = get_el(&document, "slice-z-val")?;
    let btn_slice_reset: HtmlButtonElement = get_html(&document, "btn-slice-reset")?;

    let inp_seed: HtmlInputElement = get_html(&document, "inp-seed")?;
    let btn_seed_rand: HtmlButtonElement = get_html(&document, "btn-seed-rand")?;
    let inp_spawn: HtmlInputElement = get_html(&document, "inp-spawn")?;
    let inp_spawn_val = get_el(&document, "inp-spawn-val")?;
    let inp_speed: HtmlInputElement = get_html(&document, "inp-speed")?;
    let inp_speed_val = get_el(&document, "inp-speed-val")?;
    let btn_clear_funnels: HtmlButtonElement = get_html(&document, "btn-clear-funnels")?;
    let btn_reset_all: HtmlButtonElement = get_html(&document, "btn-reset-all")?;

    let btn_theme: HtmlButtonElement = get_html(&document, "btn-theme")?;
    let btn_clean: HtmlButtonElement = get_html(&document, "btn-clean")?;
    let btn_png: HtmlButtonElement = get_html(&document, "btn-png")?;
    let btn_json: HtmlButtonElement = get_html(&document, "btn-json")?;
    let btn_help: HtmlButtonElement = get_html(&document, "btn-help")?;

    let dark_theme = document
        .document_element()
        .and_then(|e| e.get_attribute("data-theme"))
        .as_deref()
        == Some("dark");

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let seed = seed_opt.unwrap_or(42).max(1);
    inp_seed.set_value(&seed.to_string());

    let sim = Simulator::new(&SimConfig {
        seed,
        ..SimConfig::default()
    });
    let solid_nodes = sim.build_structure();
    let solid_bounds = Aabb::from_nodes(&solid_nodes);
    let (outer_shell, inner_rim) = pack_structure_layers(&solid_nodes);
    let renderer =
        WebGlRenderer::new(&canvas, &outer_shell, &inner_rim).map_err(|e| JsValue::from_str(&e))?;
    let camera = OrbitCamera::for_block(sim.block(), 16.0 / 10.0);

    let mut initial = AppState {
        window: window.clone(),
        document: document.clone(),
        canvas: canvas.clone(),
        preset_sel: preset_sel.clone(),
        btn_play: btn_play.clone(),
        ico_play,
        lbl_play,
        btn_autofill: btn_autofill.clone(),
        lbl_autofill,
        btn_inject: btn_inject.clone(),
        speed_sel: speed_sel.clone(),
        btn_controls: btn_controls.clone(),
        btn_log: btn_log.clone(),
        log_badge,
        hud_pct,
        hud_bar,
        agent_count_el,
        solidified_el,
        cavity_rem_el,
        funnel_count_el,
        sim_time_el,
        perf_ms_el,
        hud_hint_el,
        controls_drawer,
        log_drawer,
        event_log_el,
        inspector_el,
        insp_swatch,
        insp_heading,
        insp_state,
        insp_dl,
        help_modal: help_modal.clone(),
        hover_tip,
        toast_el,
        btn_restore_ui: btn_restore_ui.clone(),
        chk_cavity: chk_cavity.clone(),
        slice_x: slice_x.clone(),
        slice_y: slice_y.clone(),
        slice_z: slice_z.clone(),
        slice_x_val,
        slice_y_val,
        slice_z_val,
        inp_seed: inp_seed.clone(),
        inp_spawn: inp_spawn.clone(),
        inp_spawn_val,
        inp_speed: inp_speed.clone(),
        inp_speed_val,
        preset: Preset::DefaultEmpty,
        seed,
        sim,
        solid_nodes,
        solid_bounds,
        camera,
        renderer,
        render_opts: RenderOptions {
            view_mode: StructureViewMode::Full,
            show_cavity: false,
            clip_max: [1000.0, 1000.0, 1000.0],
            dark_theme,
        },
        frame_buf: AgentFrameBuffer::default(),
        cavity_coords_scratch: Vec::new(),
        cavity_world_scratch: Vec::new(),
        playing: true,
        speed_mult: 1.0,
        slice_pct: [100.0, 100.0, 100.0],
        pointers: Vec::with_capacity(4),
        hovered_funnel: None,
        selected_agent: None,
        unread_logs: 0,
        toast_until_ms: 0.0,
        viewport_w: 1280.0,
        viewport_h: 800.0,
        last_ts: None,
        last_hud_ts: 0.0,
        frame_count: 0,
        last_frame_ms: 0.0,
    };

    initial.resize();
    initial.update_clip_bounds();
    // Collapse controls drawer by default on narrow phones so the 3D scene fills the screen.
    if initial.viewport_w <= 760.0 {
        initial.set_controls_open(false);
    }
    initial.log_message("System initialized. Tap purple top nodes to place a funnel.");
    initial.unread_logs = 0;
    let _ = initial.log_badge.set_attribute("hidden", "");
    initial.sync_toolbar_buttons();
    initial.sync_hud(true);
    initial.render_frame();

    let state = Rc::new(RefCell::new(initial));
    let mut listeners: Vec<Box<dyn std::any::Any>> = Vec::new();

    // ── Canvas multi-touch & mouse pointer controls ─────────────────────────
    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
            let mut s = st.borrow_mut();
            let x = e.client_x() as f32;
            let y = e.client_y() as f32;
            s.pointers.retain(|p| p.id != e.pointer_id());
            s.pointers.push(ActivePointer {
                id: e.pointer_id(),
                button: e.button(),
                shift: e.shift_key(),
                start_x: x,
                start_y: y,
                x,
                y,
                moved: false,
            });
            if s.pointers.len() > 1 {
                for p in &mut s.pointers {
                    p.moved = true;
                }
            }
            let _ = s.canvas.set_pointer_capture(e.pointer_id());
            let _ = s.canvas.class_list().add_1("dragging");
            s.clear_hover();
        });
        canvas.add_event_listener_with_callback("pointerdown", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
            let mut s = st.borrow_mut();
            let x = e.client_x() as f32;
            let y = e.client_y() as f32;

            if s.pointers.is_empty() {
                if e.pointer_type() == "mouse" {
                    s.handle_hover(x, y);
                }
                return;
            }

            if s.pointers.len() == 1 {
                if s.pointers[0].id != e.pointer_id() {
                    return;
                }
                let dx = x - s.pointers[0].x;
                let dy = y - s.pointers[0].y;
                s.pointers[0].x = x;
                s.pointers[0].y = y;
                if (x - s.pointers[0].start_x).hypot(y - s.pointers[0].start_y) > 5.0 {
                    s.pointers[0].moved = true;
                }
                let vh = s.viewport_h;
                if s.pointers[0].button == 0 && !s.pointers[0].shift {
                    s.camera.orbit(dx, dy, vh);
                } else {
                    s.camera.pan(dx, dy, vh);
                }
                return;
            }

            // 2-finger pinch-to-zoom + 2-finger pan
            let prev_p0 = (s.pointers[0].x, s.pointers[0].y);
            let prev_p1 = (s.pointers[1].x, s.pointers[1].y);
            let prev_mid = ((prev_p0.0 + prev_p1.0) * 0.5, (prev_p0.1 + prev_p1.1) * 0.5);
            let prev_dist = (prev_p0.0 - prev_p1.0).hypot(prev_p0.1 - prev_p1.1);

            if let Some(p) = s.pointers.iter_mut().find(|p| p.id == e.pointer_id()) {
                p.x = x;
                p.y = y;
                p.moved = true;
            }

            let cur_p0 = (s.pointers[0].x, s.pointers[0].y);
            let cur_p1 = (s.pointers[1].x, s.pointers[1].y);
            let cur_mid = ((cur_p0.0 + cur_p1.0) * 0.5, (cur_p0.1 + cur_p1.1) * 0.5);
            let cur_dist = (cur_p0.0 - cur_p1.0).hypot(cur_p0.1 - cur_p1.1);

            let vh = s.viewport_h;
            s.camera.pan(cur_mid.0 - prev_mid.0, cur_mid.1 - prev_mid.1, vh);
            if cur_dist > 10.0 && prev_dist > 10.0 {
                s.camera.zoom_ratio(prev_dist / cur_dist);
            }
        });
        canvas.add_event_listener_with_callback("pointermove", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(PointerEvent)>::new(move |e: PointerEvent| {
            let mut s = st.borrow_mut();
            let removed = s
                .pointers
                .iter()
                .position(|p| p.id == e.pointer_id())
                .map(|i| s.pointers.remove(i));
            let _ = s.canvas.release_pointer_capture(e.pointer_id());
            if s.pointers.is_empty() {
                let _ = s.canvas.class_list().remove_1("dragging");
            }
            if let Some(p) = removed {
                if s.pointers.is_empty() && p.button == 0 && !p.moved {
                    s.handle_tap(e.client_x() as f32, e.client_y() as f32);
                }
            }
        });
        canvas.add_event_listener_with_callback("pointerup", cb.as_ref().unchecked_ref())?;
        canvas.add_event_listener_with_callback("pointercancel", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
            st.borrow_mut().clear_hover();
        });
        canvas.add_event_listener_with_callback("pointerleave", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    {
        let cb = Closure::<dyn FnMut(Event)>::new(move |e: Event| e.prevent_default());
        canvas.add_event_listener_with_callback("contextmenu", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(WheelEvent)>::new(move |e: WheelEvent| {
            e.prevent_default();
            #[allow(clippy::cast_possible_truncation)]
            st.borrow_mut().camera.zoom(e.delta_y() as f32);
        });
        canvas.add_event_listener_with_callback("wheel", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
            st.borrow_mut().resize();
        });
        window.add_event_listener_with_callback("resize", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    // ── Toolbar bindings ────────────────────────────────────────────────────
    macro_rules! on_click {
        ($el:expr, $state:ident, $body:expr) => {{
            let $state = Rc::clone(&state);
            let cb = Closure::<dyn FnMut(Event)>::new(move |_: Event| $body);
            $el.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref())?;
            listeners.push(Box::new(cb));
        }};
    }

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
            let mut s = st.borrow_mut();
            let preset = Preset::from_key(&s.preset_sel.value());
            s.apply_preset(preset, false);
        });
        preset_sel.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    on_click!(btn_play, st, st.borrow_mut().toggle_play());
    on_click!(btn_step, st, st.borrow_mut().step_once());
    on_click!(btn_autofill, st, st.borrow_mut().toggle_autofill());
    on_click!(btn_inject, st, st.borrow_mut().inject_once());
    on_click!(btn_reset, st, {
        let mut s = st.borrow_mut();
        let preset = s.preset;
        s.apply_preset(preset, true);
        s.show_toast("Simulation reset");
    });

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
            let mut s = st.borrow_mut();
            if let Ok(v) = s.speed_sel.value().parse::<f64>() {
                s.speed_mult = v.clamp(0.1, 100.0);
            }
        });
        speed_sel.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    on_click!(btn_controls, st, {
        let mut s = st.borrow_mut();
        let open = s.controls_drawer.hidden();
        s.set_controls_open(open);
    });
    on_click!(close_controls, st, st.borrow_mut().set_controls_open(false));
    on_click!(btn_log, st, {
        let mut s = st.borrow_mut();
        let open = s.log_drawer.hidden();
        s.set_log_open(open);
    });
    on_click!(close_log, st, st.borrow_mut().set_log_open(false));
    on_click!(btn_clear_log, st, {
        st.borrow_mut().event_log_el.set_inner_html("");
    });
    on_click!(close_inspector, st, {
        let mut s = st.borrow_mut();
        s.selected_agent = None;
        s.sync_inspector();
    });

    // ── View Mode segmented pills ───────────────────────────────────────────
    if let Ok(seg_nodes) = document.query_selector_all("#view-mode .seg") {
        for i in 0..seg_nodes.length() {
            if let Some(el) = seg_nodes.get(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                let mode_key = el.get_attribute("data-mode").unwrap_or_default();
                let mode = StructureViewMode::from_key(&mode_key);
                let st = Rc::clone(&state);
                let cb = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
                    st.borrow_mut().set_view_mode(mode);
                });
                el.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref())?;
                listeners.push(Box::new(cb));
            }
        }
    }

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
            let mut s = st.borrow_mut();
            s.render_opts.show_cavity = s.chk_cavity.checked();
            s.render_frame();
        });
        chk_cavity.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    // ── 3D Cutaway Sliders ──────────────────────────────────────────────────
    macro_rules! bind_slice {
        ($el:expr, $axis:expr) => {{
            let st = Rc::clone(&state);
            let cb = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
                let mut s = st.borrow_mut();
                let raw = match $axis {
                    0 => s.slice_x.value(),
                    1 => s.slice_y.value(),
                    _ => s.slice_z.value(),
                };
                if let Ok(v) = raw.parse::<f32>() {
                    s.slice_pct[$axis] = v.clamp(0.0, 100.0);
                    let txt = format!("{:.0}%", s.slice_pct[$axis]);
                    match $axis {
                        0 => s.slice_x_val.set_text_content(Some(&txt)),
                        1 => s.slice_y_val.set_text_content(Some(&txt)),
                        _ => s.slice_z_val.set_text_content(Some(&txt)),
                    }
                    s.update_clip_bounds();
                    s.render_frame();
                }
            });
            $el.add_event_listener_with_callback("input", cb.as_ref().unchecked_ref())?;
            listeners.push(Box::new(cb));
        }};
    }
    bind_slice!(slice_x, 0);
    bind_slice!(slice_y, 1);
    bind_slice!(slice_z, 2);

    on_click!(btn_slice_reset, st, {
        let mut s = st.borrow_mut();
        s.slice_pct = [100.0, 100.0, 100.0];
        s.slice_x.set_value("100");
        s.slice_y.set_value("100");
        s.slice_z.set_value("100");
        s.slice_x_val.set_text_content(Some("100%"));
        s.slice_y_val.set_text_content(Some("100%"));
        s.slice_z_val.set_text_content(Some("100%"));
        s.update_clip_bounds();
        s.render_frame();
    });

    // ── Simulation parameters ───────────────────────────────────────────────
    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
            let mut s = st.borrow_mut();
            if let Ok(v) = s.inp_seed.value().parse::<u32>() {
                s.seed = v.max(1);
                let preset = s.preset;
                s.apply_preset(preset, true);
            }
        });
        inp_seed.add_event_listener_with_callback("change", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    on_click!(btn_seed_rand, st, {
        let mut s = st.borrow_mut();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let next = ((js_sys::Math::random() * 999_999.0) as u32).max(1);
        s.seed = next;
        s.inp_seed.set_value(&next.to_string());
        let preset = s.preset;
        s.apply_preset(preset, true);
        s.show_toast(&format!("Seed {next}"));
    });

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
            let mut s = st.borrow_mut();
            if let Ok(v) = s.inp_spawn.value().parse::<f64>() {
                let sec = (v / 100.0).clamp(0.05, 1.0);
                s.sim.set_spawn_interval(sec);
                s.inp_spawn_val.set_text_content(Some(&format!("{sec:.2}s")));
            }
        });
        inp_spawn.add_event_listener_with_callback("input", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
            let mut s = st.borrow_mut();
            if let Ok(v) = s.inp_speed.value().parse::<f64>() {
                let spd = (v / 10.0).clamp(0.4, 4.0);
                s.sim.set_agent_speed(spd);
                s.inp_speed_val.set_text_content(Some(&format!("{spd:.1}×")));
            }
        });
        inp_speed.add_event_listener_with_callback("input", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    on_click!(btn_clear_funnels, st, {
        let mut s = st.borrow_mut();
        s.sim.clear_funnels();
        s.flush_sim_logs();
        s.sync_toolbar_buttons();
        s.sync_hud(true);
        s.render_frame();
        s.show_toast("Funnels cleared");
    });

    on_click!(btn_reset_all, st, {
        let mut s = st.borrow_mut();
        s.preset = Preset::DefaultEmpty;
        s.preset_sel.set_value("default");
        s.apply_preset(Preset::DefaultEmpty, false);
        s.show_toast("Cleared all");
    });

    // ── Bottom view tools & camera presets ──────────────────────────────────
    if let Ok(cam_nodes) = document.query_selector_all(".cam-btn") {
        for i in 0..cam_nodes.length() {
            if let Some(el) = cam_nodes.get(i).and_then(|n| n.dyn_into::<Element>().ok()) {
                let preset = match el.get_attribute("data-cam").as_deref() {
                    Some("top") => CameraPreset::Top,
                    Some("front") => CameraPreset::Front,
                    Some("side") => CameraPreset::Side,
                    _ => CameraPreset::Iso,
                };
                let st = Rc::clone(&state);
                let cb = Closure::<dyn FnMut(Event)>::new(move |_: Event| {
                    let mut s = st.borrow_mut();
                    let blk = s.sim.block();
                    s.camera.apply_preset(blk, preset);
                    s.render_frame();
                });
                el.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref())?;
                listeners.push(Box::new(cb));
            }
        }
    }

    on_click!(btn_theme, st, st.borrow_mut().toggle_theme());
    on_click!(btn_clean, st, st.borrow_mut().toggle_clean_view());
    on_click!(btn_restore_ui, st, st.borrow_mut().toggle_clean_view());
    on_click!(btn_png, st, st.borrow_mut().export_png());
    on_click!(btn_json, st, st.borrow_mut().export_json());
    on_click!(btn_help, st, {
        let s = st.borrow_mut();
        s.help_modal.set_hidden(!s.help_modal.hidden());
    });
    on_click!(close_help, st, st.borrow_mut().help_modal.set_hidden(true));

    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(Event)>::new(move |e: Event| {
            let s = st.borrow_mut();
            if e.target().as_ref() == Some(s.help_modal.as_ref()) {
                s.help_modal.set_hidden(true);
            }
        });
        help_modal.add_event_listener_with_callback("click", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    // ── Keyboard shortcuts ──────────────────────────────────────────────────
    {
        let st = Rc::clone(&state);
        let cb = Closure::<dyn FnMut(KeyboardEvent)>::new(move |e: KeyboardEvent| {
            if e.meta_key() || e.ctrl_key() || e.alt_key() {
                return;
            }
            if let Some(target) = e.target().and_then(|t| t.dyn_into::<Element>().ok()) {
                let tag = target.tag_name();
                if tag == "INPUT" || tag == "SELECT" || tag == "TEXTAREA" {
                    return;
                }
            }
            let mut s = st.borrow_mut();
            let key = e.key();
            match key.as_str() {
                " " => {
                    e.prevent_default();
                    s.toggle_play();
                }
                "ArrowRight" => {
                    e.prevent_default();
                    s.step_once();
                }
                "a" | "A" => s.toggle_autofill(),
                "i" | "I" => s.inject_once(),
                "r" | "R" => {
                    let preset = s.preset;
                    s.apply_preset(preset, true);
                    s.show_toast("Simulation reset");
                }
                "s" | "S" => {
                    let open = s.controls_drawer.hidden();
                    s.set_controls_open(open);
                }
                "l" | "L" => {
                    let open = s.log_drawer.hidden();
                    s.set_log_open(open);
                }
                "t" | "T" => s.toggle_theme(),
                "h" | "H" => s.toggle_clean_view(),
                "e" | "E" => s.export_png(),
                "1" | "f" | "F" => {
                    let b = s.sim.block();
                    s.camera.apply_preset(b, CameraPreset::Iso);
                }
                "2" => {
                    let b = s.sim.block();
                    s.camera.apply_preset(b, CameraPreset::Top);
                }
                "3" => {
                    let b = s.sim.block();
                    s.camera.apply_preset(b, CameraPreset::Front);
                }
                "4" => {
                    let b = s.sim.block();
                    s.camera.apply_preset(b, CameraPreset::Side);
                }
                "?" => s.help_modal.set_hidden(!s.help_modal.hidden()),
                "Escape" => {
                    if !s.help_modal.hidden() {
                        s.help_modal.set_hidden(true);
                    } else if s.selected_agent.is_some() {
                        s.selected_agent = None;
                        s.sync_inspector();
                    } else if s.viewport_w <= 760.0 {
                        s.set_controls_open(false);
                        s.set_log_open(false);
                    }
                }
                _ => {}
            }
        });
        window.add_event_listener_with_callback("keydown", cb.as_ref().unchecked_ref())?;
        listeners.push(Box::new(cb));
    }

    // ── requestAnimationFrame loop ──────────────────────────────────────────
    {
        type RafClosure = Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>>;
        let st = Rc::clone(&state);
        let raf_slot: RafClosure = Rc::new(RefCell::new(None));
        let raf_slot_inner = Rc::clone(&raf_slot);
        let win_loop = window.clone();

        *raf_slot.borrow_mut() = Some(Closure::new(move |ts: f64| {
            st.borrow_mut().tick(ts);
            if let Some(cb) = raf_slot_inner.borrow().as_ref() {
                let _ = win_loop.request_animation_frame(cb.as_ref().unchecked_ref());
            }
        }));
        if let Some(cb) = raf_slot.borrow().as_ref() {
            window.request_animation_frame(cb.as_ref().unchecked_ref())?;
        }
        listeners.push(Box::new(raf_slot));
    }

    Ok(SilbotApp {
        state,
        _listeners: listeners,
    })
}
