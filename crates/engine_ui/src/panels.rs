//! Paneles de la interfaz.

use egui::{Color32, RichText, Ui};
use engine_core::{CountryId, Fixed, ProvinceId, TICKS_PER_DAY};
use engine_sim::{ArmySnapshot, Simulation};

use crate::colors::{UNOWNED, country_color};
use crate::map_modes::MapMode;
use crate::state::{FrameStats, SimSpeed, Tool, UiAction, UiState};

fn swatch(rgb: [u8; 3]) -> RichText {
    RichText::new("■").color(Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
}

fn country_label(id: Option<CountryId>) -> String {
    id.map_or_else(|| "Sin dueño".to_owned(), |c| format!("País {}", c.0))
}

fn gold(f: Fixed) -> String {
    format!("{:.1}", f.to_num::<f64>())
}

fn thousands(v: i64) -> String {
    let s = v.unsigned_abs().to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push('.');
        }
        out.push(ch);
    }
    if v < 0 { format!("-{out}") } else { out }
}

/// Dibuja toda la interfaz. Las acciones resultantes quedan en `state.actions`.
pub fn draw(ui: &mut Ui, state: &mut UiState, sim: &Simulation, stats: &FrameStats) {
    top_bar(ui, state, sim, stats);
    inspector(ui, state, sim, stats);
}

fn top_bar(ui: &mut Ui, state: &mut UiState, sim: &Simulation, stats: &FrameStats) {
    egui::Panel::top("top_bar").show(ui, |ui| {
        ui.horizontal(|ui| {
            let clock = sim.clock();
            ui.label(RichText::new(clock.date().to_string()).monospace().strong());
            ui.label(RichText::new(format!("tick {}", clock.tick())).weak());
            ui.separator();

            let paused = state.speed == SimSpeed::Paused;
            if ui
                .selectable_label(paused, "⏸")
                .on_hover_text("Pausa (espacio)")
                .clicked()
            {
                state.toggle_pause();
            }
            for level in 1..=SimSpeed::MAX_LEVEL {
                let active = state.speed == SimSpeed::Level(level);
                let hint = format!("Velocidad {level} (tecla {level})");
                if ui
                    .selectable_label(active, level.to_string())
                    .on_hover_text(hint)
                    .clicked()
                {
                    state.set_speed(SimSpeed::Level(level));
                }
            }
            ui.separator();

            ui.label("Mapa:");
            for mode in MapMode::ALL {
                ui.selectable_value(&mut state.map_mode, mode, mode.label());
            }
            ui.separator();

            ui.label("Herramienta:");
            ui.selectable_value(&mut state.tool, Tool::Select, "Seleccionar");
            let painting = matches!(state.tool, Tool::Paint(_));
            if ui
                .selectable_label(painting, "Pintar país")
                .on_hover_text(
                    "Clic en el mapa: transfiere la provincia al país elegido en el inspector",
                )
                .clicked()
            {
                state.tool = if painting {
                    Tool::Select
                } else {
                    Tool::Paint(state.transfer_target)
                };
            }

            ui.separator();
            audio_menu(ui, state, stats);

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{:.0} FPS · {:.1} ms", stats.fps, stats.frame_ms))
                        .monospace()
                        .weak(),
                );
            });
        });
    });
}

fn audio_menu(ui: &mut Ui, state: &mut UiState, stats: &FrameStats) {
    let icon = if state.av.muted {
        "🔇 Audio"
    } else {
        "🔊 Audio"
    };
    ui.menu_button(icon, |ui| {
        let av = &mut state.av;
        ui.add(egui::Slider::new(&mut av.master, 0.0..=1.0).text("Maestro"));
        ui.add(egui::Slider::new(&mut av.music, 0.0..=1.0).text("Música"));
        ui.add(egui::Slider::new(&mut av.sfx, 0.0..=1.0).text("Efectos"));
        ui.horizontal(|ui| {
            ui.checkbox(&mut av.muted, "Silenciar");
            if ui.button("Saltar pista ⏭").clicked() {
                state.actions.push(UiAction::SkipTrack);
            }
        });
        ui.label(RichText::new(format!("Sonando: {}", stats.now_playing)).weak());
        if let Some(note) = &stats.audio_note {
            ui.label(RichText::new(format!("Sin salida de audio: {note}")).weak());
        }
        ui.separator();
        let av = &mut state.av;
        ui.checkbox(&mut av.war_mood, "Música de guerra")
            .on_hover_text("Depuración: fuerza el contexto bélico (aún no hay guerras)");
        ui.checkbox(&mut av.vfx, "Efectos visuales");
        ui.label(
            RichText::new(format!(
                "Partículas: {} / {}",
                stats.particles, stats.particle_cap
            ))
            .weak(),
        );
    });
}

fn inspector(ui: &mut Ui, state: &mut UiState, sim: &Simulation, stats: &FrameStats) {
    egui::Panel::left("inspector")
        .resizable(true)
        .default_size(270.0)
        .show(ui, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                if let Some(army) = state.selected_army.and_then(|id| sim.army(id)) {
                    army_details(ui, state, sim, &army);
                    ui.separator();
                }
                ui.heading("Provincia");
                let shown = state.selected.or(state.hovered);
                match shown.and_then(|id| sim.province(id)) {
                    Some(p) => province_details(ui, state, sim, p.id),
                    None => {
                        ui.label(RichText::new("Pasa el ratón o haz clic sobre el mapa").weak());
                    }
                }

                ui.separator();
                ui.heading("Países");
                egui::Grid::new("countries")
                    .striped(true)
                    .num_columns(4)
                    .show(ui, |ui| {
                        ui.label("");
                        ui.label("País");
                        ui.label("Prov.");
                        ui.label("Oro");
                        ui.end_row();
                        for i in 0..sim.country_count() as u32 {
                            let Some(c) = sim.country(CountryId(i)) else {
                                continue;
                            };
                            ui.label(swatch(country_color(i)));
                            let target = state.transfer_target == Some(c.id);
                            if ui
                                .selectable_label(target, country_label(Some(c.id)))
                                .on_hover_text("Elegir como destino de transferencias")
                                .clicked()
                            {
                                state.transfer_target = Some(c.id);
                                if let Tool::Paint(_) = state.tool {
                                    state.tool = Tool::Paint(state.transfer_target);
                                }
                            }
                            ui.label(c.provinces.to_string());
                            ui.label(gold(c.treasury));
                            ui.end_row();
                        }
                    });

                ui.separator();
                ui.collapsing("Debug", |ui| {
                    ui.monospace(format!(
                        "sim: {:.2} ms/frame ({} ticks)",
                        stats.sim_ms, stats.ticks_this_frame
                    ));
                    ui.monospace(format!(
                        "provincias subidas a GPU: {}",
                        stats.changed_provinces
                    ));
                    ui.monospace(format!("zoom: {:.2}", stats.zoom));
                    ui.monospace(format!("frames omitidos: {}", stats.skipped_frames));
                    ui.monospace(format!(
                        "velocidad: {} ticks/s",
                        state.speed.ticks_per_second()
                    ));
                    if ui.button("Calcular hash de estado").clicked() {
                        state.actions.push(UiAction::ComputeHash);
                    }
                    if let Some((tick, hash)) = &state.last_hash {
                        let hex = hash.to_string();
                        ui.monospace(format!("tick {tick}: {}…", &hex[..16]))
                            .on_hover_text(hex);
                    }
                });
            });
        });
}

fn province_details(ui: &mut Ui, state: &mut UiState, sim: &Simulation, id: ProvinceId) {
    let Some(p) = sim.province(id) else { return };
    let region = sim.map().region_of(id);
    egui::Grid::new("province").num_columns(2).show(ui, |ui| {
        ui.label("Id");
        ui.monospace(id.0.to_string());
        ui.end_row();
        ui.label("Región");
        ui.monospace(region.0.to_string());
        ui.end_row();
        ui.label("Dueño");
        ui.horizontal(|ui| {
            ui.label(swatch(p.owner.map_or(UNOWNED, |c| country_color(c.0))));
            ui.label(country_label(p.owner));
        });
        ui.end_row();
        ui.label("Población");
        ui.monospace(thousands(p.population));
        ui.end_row();
        ui.label("Crecimiento");
        ui.monospace(format!(
            "{:.2} %/mes",
            p.growth_rate.to_num::<f64>() * 100.0
        ));
        ui.end_row();
        ui.label("Vecinos");
        ui.monospace(sim.map().neighbors(id).len().to_string());
        ui.end_row();
    });

    if state.selected == Some(id) {
        ui.horizontal(|ui| {
            let target = state.transfer_target;
            let enabled = target.is_some() && target != p.owner;
            if ui
                .add_enabled(
                    enabled,
                    egui::Button::new(format!("Transferir a {}", country_label(target))),
                )
                .clicked()
            {
                state.actions.push(UiAction::Transfer {
                    province: id,
                    to: target,
                });
            }
            if ui
                .add_enabled(p.owner.is_some(), egui::Button::new("Liberar"))
                .clicked()
            {
                state.actions.push(UiAction::Transfer {
                    province: id,
                    to: None,
                });
            }
        });
        if let Some(owner) = state.transfer_target
            && ui
                .button(format!("Crear ejército de {}", country_label(Some(owner))))
                .clicked()
        {
            state.actions.push(UiAction::SpawnArmy {
                owner,
                province: id,
            });
        }
        if ui.small_button("Deseleccionar").clicked() {
            state.selected = None;
        }
    }
}

/// Coste de viaje pendiente de un ejército (puntos), recorriendo su ruta.
fn remaining_cost(sim: &Simulation, army: &ArmySnapshot) -> u64 {
    let route = sim.army_route(army.id);
    let mut from = army.location;
    let mut total = 0_u64;
    for &p in route {
        total += u64::from(sim.map().edge_cost(from, p).unwrap_or(0));
        from = p;
    }
    total.saturating_sub(u64::from(army.progress))
}

fn army_details(ui: &mut Ui, state: &mut UiState, sim: &Simulation, army: &ArmySnapshot) {
    ui.heading(format!("Ejército {}", army.id.0));
    egui::Grid::new("army").num_columns(2).show(ui, |ui| {
        ui.label("País");
        ui.horizontal(|ui| {
            ui.label(swatch(country_color(army.owner.0)));
            ui.label(country_label(Some(army.owner)));
        });
        ui.end_row();
        ui.label("Efectivos");
        ui.monospace(thousands(army.men));
        ui.end_row();
        ui.label("Ubicación");
        ui.monospace(army.location.0.to_string());
        ui.end_row();
        ui.label("Destino");
        match army.destination {
            Some(d) => {
                let ticks = remaining_cost(sim, army).div_ceil(u64::from(army.speed.max(1)));
                ui.monospace(format!(
                    "{} (≈{:.1} días)",
                    d.0,
                    ticks as f64 / TICKS_PER_DAY as f64
                ));
            }
            None => {
                ui.label(RichText::new("En espera").weak());
            }
        }
        ui.end_row();
    });
    ui.label(RichText::new("Clic derecho en el mapa: mover").weak());
    ui.horizontal(|ui| {
        if ui
            .add_enabled(army.destination.is_some(), egui::Button::new("Detener"))
            .clicked()
        {
            state.actions.push(UiAction::MoveArmy {
                army: army.id,
                to: army.location,
            });
        }
        if ui.small_button("Deseleccionar").clicked() {
            state.selected_army = None;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::thousands;

    #[test]
    fn formats_thousands() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_000), "1.000");
        assert_eq!(thousands(-1_234_567), "-1.234.567");
    }
}
