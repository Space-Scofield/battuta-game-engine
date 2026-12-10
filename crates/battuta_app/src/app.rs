//! Aplicación: une simulación, render y UI en el bucle de winit.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Context as _;
use engine_audio::{AudioEngine, AudioSettings, Mood, Sfx};
use engine_core::{ArmyId, ProvinceId, VirtualFs};
use engine_map::IdMap;
use engine_map::{MAP_DEFINITION, ProvinceGraph, load_map};
use engine_render::{Camera2D, ProvinceVisual, UnitInstance};
use engine_sim::{
    CommandKey, IssuerId, ScheduledCommand, SimCommand, Simulation, procedural_scenario,
};
use engine_ui::{
    AvSettings, FrameStats, MapMode, SimSpeed, Tool, UiAction, UiState, build_visuals,
};
use winit::application::ApplicationHandler;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::WindowId;

use crate::army_view::{self, ArmyMarker};
use crate::config::Config;
use crate::effects::MapEffects;
use crate::frame_clock::FrameClock;
use crate::graphics::{FrameOutcome, Graphics};
use crate::input::{CLICK_SLOP, Drag, InputState};

/// Emisor de los comandos del jugador local.
const LOCAL_PLAYER: IssuerId = IssuerId(0);
/// Velocidad de paneo por teclado en píxeles de pantalla por segundo.
const KEY_PAN_SPEED: f32 = 900.0;

pub struct App {
    sim: Simulation,
    id_map: IdMap,
    ui: UiState,
    stats: FrameStats,
    camera: Camera2D,
    input: InputState,
    clock: FrameClock,
    visuals: Vec<ProvinceVisual>,
    /// Centro de cada provincia en coordenadas de mundo.
    centroids: Vec<[f32; 2]>,
    unit_instances: Vec<UnitInstance>,
    army_markers: Vec<ArmyMarker>,
    audio: AudioEngine,
    effects: MapEffects,
    rendered_mode: Option<MapMode>,
    next_seq: u32,
    gfx: Option<Graphics>,
    error: Option<anyhow::Error>,
    /// Captura automática: ruta y frames restantes antes de tomarla.
    auto_screenshot: Option<(PathBuf, u32)>,
    pending_capture: Option<PathBuf>,
    /// Modo `--screenshot`: renderizar solo offscreen y salir tras capturar.
    exit_after_capture: bool,
}

/// Coste medio de las fronteras del mapa (mínimo 1).
fn mean_edge_cost(graph: &ProvinceGraph) -> u64 {
    let (sum, n) = graph
        .provinces()
        .flat_map(|p| graph.edges(p).map(|(_, c)| u64::from(c)))
        .fold((0_u64, 0_u64), |(s, n), c| (s + c, n + 1));
    (sum / n.max(1)).max(1)
}

/// Guarda un frame RGBA8 como PNG.
fn save_png(path: &Path, size: [u32; 2], rgba: &[u8]) -> anyhow::Result<()> {
    let file =
        std::fs::File::create(path).with_context(|| format!("creando {}", path.display()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), size[0], size[1]);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(rgba)?;
    Ok(())
}

impl App {
    pub fn new(config: Config) -> anyhow::Result<Self> {
        let start = Instant::now();
        let vfs = VirtualFs::with_mods(&config.data_dir, &config.mods_dir, &config.mods)
            .context("montando el sistema de archivos virtual")?;
        println!("VFS: {}", vfs.layers().collect::<Vec<_>>().join(" > "));
        let generated = load_map(&vfs, MAP_DEFINITION, config.seed).with_context(|| {
            format!(
                "cargando el mapa ({MAP_DEFINITION}, servido por '{}')",
                vfs.resolve(MAP_DEFINITION).unwrap_or("ninguna capa")
            )
        })?;
        let graph = generated.topology.graph.clone();
        // Radio de expansión de los países: ~6 provincias de distancia media.
        let mean_cost = mean_edge_cost(&generated.topology.graph);
        let reach = 6 * mean_cost;
        let mut scenario = procedural_scenario(graph, config.seed, config.countries, reach);
        scenario.geometry = generated.topology.geometry.clone();
        let centroids = army_view::centroids(&generated.topology.geometry);
        let sim = Simulation::new(scenario).context("creando la simulación")?;
        println!(
            "Mundo: {} provincias, {} países, semilla {} ({:?})",
            sim.province_count(),
            sim.country_count(),
            config.seed,
            start.elapsed()
        );
        // El audio nunca suena en modo captura (headless).
        let audio = AudioEngine::new(&vfs, config.audio && config.screenshot.is_none());
        let st = audio.status();
        println!(
            "Audio: {} · efectos de archivo {}/{} · música paz {}{} / guerra {}{}",
            st.silent_reason
                .as_deref()
                .map_or("salida activa".to_owned(), |r| format!("silencioso ({r})")),
            st.sfx_from_files,
            Sfx::ALL.len(),
            st.music_tracks[0],
            if st.synthesized_music[0] {
                " (sintetizada)"
            } else {
                ""
            },
            st.music_tracks[1],
            if st.synthesized_music[1] {
                " (sintetizada)"
            } else {
                ""
            },
        );
        for warning in &st.warnings {
            eprintln!("audio: {warning}");
        }
        let mut ui = UiState {
            map_mode: config.mode,
            ..UiState::default()
        };
        if config.speed > 0 {
            ui.set_speed(SimSpeed::Level(config.speed));
        }
        let mut app = Self {
            sim,
            id_map: generated.id_map,
            ui,
            camera: Camera2D::default(),
            input: InputState::default(),
            clock: FrameClock::new(),
            visuals: Vec::new(),
            centroids,
            unit_instances: Vec::new(),
            army_markers: Vec::new(),
            stats: FrameStats {
                audio_note: audio.status().silent_reason.clone(),
                ..FrameStats::default()
            },
            audio,
            effects: MapEffects::default(),
            rendered_mode: None,
            next_seq: 0,
            gfx: None,
            error: None,
            exit_after_capture: config.screenshot.is_some(),
            auto_screenshot: config.screenshot.map(|p| (p, config.frames)),
            pending_capture: None,
        };
        if config.demo {
            app.demo_orders();
        }
        Ok(app)
    }

    /// Cada ejército marcha hacia la posición inicial del siguiente, salvo
    /// el segundo, que se queda y recibe a un ejército de otro país encima
    /// (punto de contacto para los efectos de combate).
    fn demo_orders(&mut self) {
        let armies = self.sim.armies();
        if let [_, holder, other, ..] = armies.as_slice() {
            self.submit(SimCommand::SpawnArmy {
                owner: other.owner,
                province: holder.location,
                men: 5_000,
            });
        }
        for (i, army) in armies.iter().enumerate() {
            if i == 1 {
                continue;
            }
            let target = armies[(i + 1) % armies.len()].location;
            self.submit(SimCommand::MoveArmy {
                army: army.id,
                to: target,
            });
        }
        self.ui.selected_army = armies.first().map(|a| a.id);
    }

    pub fn into_result(self) -> anyhow::Result<()> {
        self.error.map_or(Ok(()), Err)
    }

    fn map_size(&self) -> [f32; 2] {
        [self.id_map.width() as f32, self.id_map.height() as f32]
    }

    fn province_at_cursor(&self, viewport: [f32; 2]) -> Option<ProvinceId> {
        let cursor = self.input.cursor?;
        let [x, y] = self.camera.screen_to_world(cursor, viewport);
        if x < 0.0 || y < 0.0 {
            return None;
        }
        self.id_map.get(x as u32, y as u32)
    }

    /// Programa un comando del jugador local para el próximo tick.
    fn submit(&mut self, command: SimCommand) {
        let cmd = ScheduledCommand {
            key: CommandKey {
                tick: self.sim.tick() + 1,
                issuer: LOCAL_PLAYER,
                seq: self.next_seq,
            },
            command,
        };
        self.next_seq = self.next_seq.wrapping_add(1);
        if let Err(e) = self.sim.submit(cmd) {
            eprintln!("comando rechazado: {e}");
        } else if self.ui.speed == SimSpeed::Paused {
            // En pausa, el comando se aplica avanzando exactamente un tick.
            self.sim.step();
            self.rendered_mode = None;
        }
    }

    fn army_at_cursor(&self, viewport: [f32; 2]) -> Option<ArmyId> {
        army_view::pick(
            &self.army_markers,
            &self.camera,
            self.input.cursor?,
            viewport,
        )
    }

    fn left_click(&mut self, viewport: [f32; 2]) {
        if self.ui.tool == Tool::Select
            && let Some(army) = self.army_at_cursor(viewport)
        {
            self.ui.selected_army = Some(army);
            self.audio.play(Sfx::UiClick);
            return;
        }
        let province = self.province_at_cursor(viewport);
        match (self.ui.tool, province) {
            (Tool::Select, p) => {
                self.ui.selected = p;
                self.ui.selected_army = None;
                if p.is_some() {
                    self.audio.play(Sfx::UiClick);
                }
            }
            (Tool::Paint(to), Some(province)) => {
                self.submit(SimCommand::TransferProvince { province, to });
            }
            (Tool::Paint(_), None) => {}
        }
    }

    fn right_click(&mut self, viewport: [f32; 2]) {
        if let (Some(army), Some(to)) = (self.ui.selected_army, self.province_at_cursor(viewport)) {
            self.submit(SimCommand::MoveArmy { army, to });
            self.audio.play(Sfx::OrderMove);
        }
    }

    /// Lleva los ajustes de la UI al motor de audio y lo avanza un frame.
    fn sync_audio(&mut self, dt: f64) {
        let AvSettings {
            master,
            music,
            sfx,
            muted,
            war_mood,
            ..
        } = self.ui.av;
        self.audio.set_settings(AudioSettings {
            master,
            music,
            sfx,
            muted,
        });
        let mood = if war_mood { Mood::War } else { Mood::Peace };
        if self.audio.set_mood(mood) {
            self.audio.play(if war_mood {
                Sfx::WarDeclared
            } else {
                Sfx::PeaceTreaty
            });
        }
        self.audio.update(dt);
        self.stats.now_playing = match self.audio.now_playing() {
            Some((Mood::Peace, i)) => format!("paz #{}", i + 1),
            Some((Mood::War, i)) => format!("guerra #{}", i + 1),
            None => "nada".to_owned(),
        };
    }

    fn handle_key(&mut self, key: KeyCode, pressed: bool) {
        if self.input.set_pan_key(key, pressed) || !pressed {
            return;
        }
        match key {
            KeyCode::Space => self.ui.toggle_pause(),
            KeyCode::Digit1 => self.ui.set_speed(SimSpeed::Level(1)),
            KeyCode::Digit2 => self.ui.set_speed(SimSpeed::Level(2)),
            KeyCode::Digit3 => self.ui.set_speed(SimSpeed::Level(3)),
            KeyCode::Digit4 => self.ui.set_speed(SimSpeed::Level(4)),
            KeyCode::Digit5 => self.ui.set_speed(SimSpeed::Level(5)),
            KeyCode::F1 => self.ui.map_mode = MapMode::Political,
            KeyCode::F2 => self.ui.map_mode = MapMode::Population,
            KeyCode::F3 => self.ui.map_mode = MapMode::Regions,
            KeyCode::F12 => {
                self.pending_capture = Some(PathBuf::from(format!(
                    "battuta-tick{}.png",
                    self.sim.tick()
                )));
            }
            KeyCode::Escape => {
                self.ui.selected = None;
                self.ui.selected_army = None;
                self.ui.tool = Tool::Select;
            }
            _ => {}
        }
    }

    fn frame(&mut self, event_loop: &ActiveEventLoop) {
        if let Some((path, frames)) = self.auto_screenshot.as_mut() {
            if *frames == 0 {
                self.pending_capture = Some(path.clone());
                self.auto_screenshot = None;
            } else {
                *frames -= 1;
            }
        }
        let Some(gfx) = self.gfx.as_ref() else { return };
        let viewport = gfx.viewport();

        // 1. Tiempo real → ticks de simulación.
        let (dt, ticks) = self.clock.tick(self.ui.speed.ticks_per_second());
        let sim_start = Instant::now();
        self.sim.run_ticks(ticks);
        self.stats.sim_ms = sim_start.elapsed().as_secs_f32() * 1000.0;
        self.stats.ticks_this_frame = ticks as u32;
        self.stats.fps = self.clock.fps();
        self.stats.frame_ms = dt.as_secs_f32() * 1000.0;

        // 2. Cámara por teclado.
        let dir = self.input.pan_direction();
        let step = KEY_PAN_SPEED * dt.as_secs_f32();
        self.camera.pan_pixels([-dir[0] * step, -dir[1] * step]);
        self.camera.clamp_to(self.map_size());
        self.stats.zoom = self.camera.zoom;

        // 3. Hover (solo si el puntero no está sobre la UI).
        self.ui.hovered = if gfx.egui_ctx.is_pointer_over_egui() {
            None
        } else {
            self.province_at_cursor(viewport)
        };

        // 4. UI.
        let Some(gfx) = self.gfx.as_mut() else { return };
        let raw_input = gfx.egui_state.take_egui_input(&gfx.window);
        let (ui, sim, stats) = (&mut self.ui, &self.sim, &self.stats);
        let full_output = gfx
            .egui_ctx
            .run_ui(raw_input, |root| engine_ui::draw(root, ui, sim, stats));
        for action in std::mem::take(&mut self.ui.actions) {
            match action {
                UiAction::ComputeHash => {
                    let hash = self.sim.state_hash();
                    self.ui.last_hash = Some((self.sim.tick(), hash));
                }
                UiAction::Transfer { province, to } => {
                    self.submit(SimCommand::TransferProvince { province, to });
                }
                UiAction::SpawnArmy { owner, province } => {
                    self.submit(SimCommand::SpawnArmy {
                        owner,
                        province,
                        men: 10_000,
                    });
                }
                UiAction::MoveArmy { army, to } => {
                    self.submit(SimCommand::MoveArmy { army, to });
                    self.audio.play(Sfx::OrderMove);
                    continue;
                }
                UiAction::SkipTrack => self.audio.skip_track(),
            }
            self.audio.play(Sfx::UiClick);
        }
        self.sync_audio(dt.as_secs_f64());

        // 5. Datos visuales del mapa: solo si avanzó la simulación o cambió el modo.
        if ticks > 0 || self.rendered_mode != Some(self.ui.map_mode) {
            build_visuals(self.ui.map_mode, &self.sim, &mut self.visuals);
            self.rendered_mode = Some(self.ui.map_mode);
            if let Some(gfx) = self.gfx.as_mut() {
                self.stats.changed_provinces =
                    gfx.map.update_provinces(&gfx.gpu.queue, &self.visuals);
            }
        }

        // 6. Ejércitos, interpolados entre ticks.
        army_view::build(
            &self.sim,
            &self.centroids,
            &self.camera,
            self.clock.alpha(),
            self.ui.selected_army,
            &mut self.unit_instances,
            &mut self.army_markers,
        );

        // 7. Efectos visuales (tiempo real del frame, no de simulación).
        // Los contactos solo cambian con la simulación, pero un comando en
        // pausa también avanza un tick: recalcular es barato (pocos ejércitos).
        self.effects.refresh_sites(&self.sim);
        self.effects.update(
            dt.as_secs_f32(),
            self.ui.av.vfx,
            &self.army_markers,
            &self.centroids,
            &self.camera,
            viewport,
        );
        self.stats.particles = self.effects.layer.len();
        self.stats.particle_cap = self.effects.layer.max();

        // 8. Render.
        let Some(gfx) = self.gfx.as_mut() else { return };
        gfx.vfx
            .update(&gfx.gpu.device, &gfx.gpu.queue, &self.effects.instances);
        gfx.vfx
            .prepare(&gfx.gpu.queue, &self.camera, gfx.gpu.size());
        gfx.units
            .update(&gfx.gpu.device, &gfx.gpu.queue, &self.unit_instances);
        gfx.units
            .prepare(&gfx.gpu.queue, &self.camera, gfx.gpu.size());
        gfx.map
            .set_highlight(self.ui.hovered.map(|p| p.0), self.ui.selected.map(|p| p.0));
        gfx.map
            .prepare(&gfx.gpu.queue, &self.camera, gfx.gpu.size());
        match gfx.render(
            full_output,
            !self.exit_after_capture,
            self.pending_capture.is_some(),
        ) {
            FrameOutcome::Presented(capture) => {
                if let (Some(result), Some(path)) = (capture, self.pending_capture.take()) {
                    let size = gfx.gpu.size();
                    match result.and_then(|rgba| save_png(&path, size, &rgba)) {
                        Ok(()) => println!("Captura guardada en {}", path.display()),
                        Err(e) => eprintln!("captura fallida: {e:#}"),
                    }
                    if self.exit_after_capture {
                        event_loop.exit();
                    }
                }
            }
            // Frame omitido: la captura pendiente se reintenta en el siguiente.
            FrameOutcome::Skipped => self.stats.skipped_frames += 1,
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.gfx.is_some() {
            return;
        }
        match Graphics::new(event_loop, &self.id_map, self.sim.province_count()) {
            Ok(gfx) => {
                self.camera.fit(self.map_size(), gfx.viewport());
                self.gfx = Some(gfx);
            }
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(gfx) = self.gfx.as_mut() else { return };
        let response = gfx.egui_state.on_window_event(&gfx.window, &event);
        let over_ui = gfx.egui_ctx.is_pointer_over_egui();
        let viewport = gfx.viewport();

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(size) => gfx.gpu.resize([size.width, size.height]),
            WindowEvent::RedrawRequested => self.frame(event_loop),
            WindowEvent::CursorMoved { position, .. } => {
                let pos = [position.x as f32, position.y as f32];
                if let Some(drag) = self.input.drag.as_mut() {
                    let dx = pos[0] - drag.start[0];
                    let dy = pos[1] - drag.start[1];
                    if !drag.moved && dx.hypot(dy) > CLICK_SLOP {
                        drag.moved = true;
                    }
                    if drag.moved {
                        self.camera
                            .pan_pixels([pos[0] - drag.last[0], pos[1] - drag.last[1]]);
                    }
                    drag.last = pos;
                }
                self.input.cursor = Some(pos);
            }
            WindowEvent::CursorLeft { .. } => self.input.cursor = None,
            WindowEvent::MouseInput { state, button, .. } => match state {
                ElementState::Pressed if !response.consumed && !over_ui => {
                    if let Some(pos) = self.input.cursor {
                        self.input.drag = Some(Drag {
                            start: pos,
                            last: pos,
                            moved: false,
                            button,
                        });
                    }
                }
                ElementState::Released => {
                    if let Some(drag) = self.input.drag.take()
                        && !drag.moved
                    {
                        match drag.button {
                            MouseButton::Left => self.left_click(viewport),
                            MouseButton::Right => self.right_click(viewport),
                            _ => {}
                        }
                    }
                }
                ElementState::Pressed => {}
            },
            WindowEvent::MouseWheel { delta, .. } if !over_ui => {
                let factor = match delta {
                    MouseScrollDelta::LineDelta(_, y) => 1.15_f32.powf(y),
                    MouseScrollDelta::PixelDelta(p) => 1.0015_f32.powf(p.y as f32),
                };
                let cursor = self
                    .input
                    .cursor
                    .unwrap_or([viewport[0] * 0.5, viewport[1] * 0.5]);
                self.camera.zoom_at(factor, cursor, viewport);
            }
            WindowEvent::KeyboardInput { event, .. } if !response.consumed => {
                if let PhysicalKey::Code(code) = event.physical_key
                    && !event.repeat
                {
                    self.handle_key(code, event.state == ElementState::Pressed);
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.exit_after_capture {
            // Modo captura: no depende de que el compositor pida redibujar
            // (en Wayland no lo hace si la ventana no está visible).
            self.frame(event_loop);
        } else if let Some(gfx) = &self.gfx {
            gfx.window.request_redraw();
        }
    }
}
