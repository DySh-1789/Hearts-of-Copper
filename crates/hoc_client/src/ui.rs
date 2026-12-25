use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use hoc_data::map::ProvinceKind;
use hoc_sim::GameSpeed;

use crate::loc::LocResource;
use crate::map::{MapMode, MapState};
use crate::{ConfigHandle, GameConfigAsset, InspectorOpen, SimResource};

/// Draws the transparent map overlay HUD: top bar, bottom-right map mode buttons,
/// and bottom-left province inspector card.
#[allow(clippy::too_many_arguments)]
pub fn draw_hud_system(
    mut contexts: EguiContexts,
    mut sim: ResMut<SimResource>,
    mut loc: ResMut<LocResource>,
    mut inspector: ResMut<InspectorOpen>,
    config_handle: Res<ConfigHandle>,
    configs: Res<Assets<GameConfigAsset>>,
    mut map_state: Option<ResMut<MapState>>,
) -> Result {
    let ctx = contexts.ctx_mut()?;
    let config = configs.get(&config_handle.0).map(|a| &a.0);
    let mut viewport_ui = egui::Ui::new(
        ctx.clone(),
        "hoc_viewport".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );

    egui::Panel::top("hoc_top_bar").show(&mut viewport_ui, |ui| {
        ui.horizontal(|ui| {
            ui.strong(loc.0.t("game-title"));
            ui.separator();

            let clock = sim.0.clock();
            let date_text = format!(
                "{:04}-{:02}-{:02} {:02}:00",
                clock.date.year, clock.date.month, clock.date.day, clock.date.hour
            );
            ui.label(date_text);

            let paused_key = if clock.paused {
                "hud-paused"
            } else {
                "hud-running"
            };
            ui.label(loc.0.t(paused_key));

            if ui.button(loc.0.t("hud-toggle-pause")).clicked() {
                let paused = sim.0.clock().paused;
                sim.0.clock_mut().paused = !paused;
            }

            ui.separator();
            let mut speed_level = sim.0.clock().speed.level();
            if ui.button("-").clicked() {
                speed_level = speed_level.saturating_sub(1);
            }
            ui.label(format!("{speed_level}/{}", GameSpeed::MAX));
            if ui.button("+").clicked() {
                speed_level = speed_level.saturating_add(1);
            }
            if speed_level != sim.0.clock().speed.level() {
                sim.0.clock_mut().speed = GameSpeed::new(speed_level);
            }

            if let Some(cfg) = config {
                ui.separator();
                ui.weak(format!(
                    "{} ({:04}–{:04})",
                    cfg.scenario_id, cfg.start_year, cfg.end_year
                ));
            }

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button(loc.0.t("hud-toggle-lang")).clicked() {
                    loc.0.toggle_locale();
                }
                if ui
                    .selectable_label(inspector.0, loc.0.t("hud-toggle-inspector"))
                    .clicked()
                {
                    inspector.0 = !inspector.0;
                }
            });
        });
    });

    let Some(state) = map_state.as_deref_mut() else {
        egui::Window::new(loc.0.t("game-title"))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(loc.0.t("map-loading"));
            });
        return Ok(());
    };

    // Bottom-right map mode selector (1-5).
    egui::Window::new("map_modes")
        .title_bar(false)
        .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-12.0, -12.0))
        .resizable(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                for (i, mode) in MapMode::ALL.into_iter().enumerate() {
                    let label = format!("{} {}", i + 1, loc.0.t(mode.loc_key()));
                    if ui.selectable_label(state.mode == mode, label).clicked() {
                        state.set_mode(mode);
                    }
                }
            });
        });

    // Bottom-left selected (or hovered) province details panel.
    let active_id = state.selected.or(state.hovered);
    egui::Window::new("province_info")
        .title_bar(false)
        .anchor(egui::Align2::LEFT_BOTTOM, egui::vec2(12.0, -12.0))
        .resizable(false)
        .show(ctx, |ui| {
            if let Some(pid) = active_id
                && let Some(prov) = state.data.provinces.get((pid - 1) as usize)
            {
                ui.strong(&prov.name);
                ui.separator();
                let kind_key = match prov.kind {
                    ProvinceKind::Land => "prov-kind-land",
                    ProvinceKind::Sea => "prov-kind-sea",
                };
                ui.label(format!("{}: {}", loc.0.t("prov-kind"), loc.0.t(kind_key)));
                if let Some(tag) = &prov.owner_tag {
                    let cname = state
                        .data
                        .countries
                        .iter()
                        .find(|c| &c.tag == tag)
                        .map(|c| c.name.as_str())
                        .unwrap_or(tag.as_str());
                    ui.label(format!("{}: {} ({})", loc.0.t("prov-owner"), cname, tag));
                }
                ui.label(format!("{}: {:?}", loc.0.t("prov-terrain"), prov.terrain));
                if prov.is_capital {
                    ui.label(loc.0.t("prov-capital"));
                }
                if prov.is_coastal {
                    ui.label(loc.0.t("prov-coastal"));
                }
                if prov.victory_points > 0 {
                    ui.label(format!("{}: {}", loc.0.t("prov-vp"), prov.victory_points));
                }
                ui.label(format!(
                    "{}: {}",
                    loc.0.t("prov-neighbors"),
                    prov.neighbors.len()
                ));
            } else {
                ui.weak(loc.0.t("prov-hint"));
            }
        });

    Ok(())
}
