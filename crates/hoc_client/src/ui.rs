use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use hoc_sim::GameSpeed;

use crate::{ConfigHandle, GameConfigAsset, InspectorOpen, SimResource, loc::LocResource};

/// Draws the top HUD bar and Milestone 1 status panel via `bevy_egui`.
pub fn draw_hud_system(
    mut contexts: EguiContexts,
    mut sim: ResMut<SimResource>,
    mut loc: ResMut<LocResource>,
    mut inspector: ResMut<InspectorOpen>,
    config_handle: Res<ConfigHandle>,
    configs: Res<Assets<GameConfigAsset>>,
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

    egui::CentralPanel::default().show(&mut viewport_ui, |ui| {
        ui.heading(loc.0.t("welcome-heading"));
        ui.add_space(8.0);
        ui.label(loc.0.t("welcome-body"));
        ui.add_space(12.0);

        if let Some(cfg) = config {
            ui.label(format!(
                "{}: {} ({:04}–{:04})",
                cfg.scenario_id,
                cfg.major_tags.join(", "),
                cfg.start_year,
                cfg.end_year
            ));
        } else {
            ui.label(loc.0.t("status-config-loading"));
        }
    });

    Ok(())
}
