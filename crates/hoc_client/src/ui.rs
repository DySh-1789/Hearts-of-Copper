use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use hoc_data::map::ProvinceKind;
use hoc_sim::{GameSpeed, PopStratum, ResourceKind};

use crate::loc::LocResource;
use crate::map::{MapMode, MapState};
use crate::{InspectorOpen, SimResource, UiState};

const PLAYABLE_TAGS: [&str; 9] = [
    "GER", "SOV", "ENG", "FRA", "ITA", "USA", "JAP", "MAN", "MEN",
];

fn res_label(kind: ResourceKind, loc: &LocResource) -> String {
    match kind {
        ResourceKind::Energy => loc.0.t("hud-energy"),
        ResourceKind::Metal => loc.0.t("hud-metal"),
        ResourceKind::Rares => loc.0.t("hud-rares"),
        ResourceKind::Oil => loc.0.t("hud-oil"),
        ResourceKind::Supplies => loc.0.t("hud-supplies"),
    }
}

/// Draws the top HUD bar, economy/production/trade windows, map mode selector,
/// and province info card via `bevy_egui`.
#[allow(clippy::too_many_arguments)]
pub fn draw_hud_system(
    mut contexts: EguiContexts,
    mut sim: ResMut<SimResource>,
    mut loc: ResMut<LocResource>,
    mut inspector: ResMut<InspectorOpen>,
    mut ui_state: ResMut<UiState>,
    mut map_state: Option<ResMut<MapState>>,
) -> Result {
    let ctx = contexts.ctx_mut()?;
    let mut viewport_ui = egui::Ui::new(
        ctx.clone(),
        "hoc_viewport".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );

    // Sync slider drafts whenever the active player country switches.
    if ui_state.synced_tag != ui_state.player_tag
        && let Some(ce) = sim.0.economy().countries.get(&ui_state.player_tag)
    {
        ui_state.draft_consumer = ce.consumer_share_pct;
        ui_state.draft_production = ce.production_share_pct;
        ui_state.draft_supplies = ce.supplies_share_pct;
        ui_state.synced_tag = ui_state.player_tag.clone();
    }

    egui::Panel::top("hoc_top_bar").show(&mut viewport_ui, |ui| {
        ui.horizontal(|ui| {
            ui.strong(loc.0.t("game-title"));
            ui.separator();

            // Country selector.
            egui::ComboBox::from_id_salt("player_tag_combo")
                .width(56.0)
                .selected_text(&ui_state.player_tag)
                .show_ui(ui, |ui| {
                    for tag in PLAYABLE_TAGS {
                        ui.selectable_value(&mut ui_state.player_tag, tag.to_string(), tag);
                    }
                });

            // Live resource tickers.
            if let Some(ce) = sim.0.economy().countries.get(&ui_state.player_tag) {
                ui.separator();
                let fmt_res = |label: &str, val: i64, d: i64| {
                    let sign = if d >= 0 { "+" } else { "" };
                    format!("{label}:{val}({sign}{d})")
                };
                ui.label(fmt_res(
                    &loc.0.t("hud-energy"),
                    ce.stockpile.energy.to_num::<i64>(),
                    ce.daily_delta.energy.to_num::<i64>(),
                ));
                ui.label(fmt_res(
                    &loc.0.t("hud-metal"),
                    ce.stockpile.metal.to_num::<i64>(),
                    ce.daily_delta.metal.to_num::<i64>(),
                ));
                ui.label(fmt_res(
                    &loc.0.t("hud-rares"),
                    ce.stockpile.rares.to_num::<i64>(),
                    ce.daily_delta.rares.to_num::<i64>(),
                ));
                ui.label(fmt_res(
                    &loc.0.t("hud-oil"),
                    ce.stockpile.oil.to_num::<i64>(),
                    ce.daily_delta.oil.to_num::<i64>(),
                ));
                ui.label(fmt_res(
                    &loc.0.t("hud-supplies"),
                    ce.stockpile.supplies.to_num::<i64>(),
                    ce.daily_delta.supplies.to_num::<i64>(),
                ));
                ui.separator();
                ui.label(format!(
                    "{}:{}/{}",
                    loc.0.t("hud-ic"),
                    ce.effective_ic.to_num::<i64>(),
                    ce.base_ic.to_num::<i64>()
                ));
                ui.label(format!(
                    "{}:{}k",
                    loc.0.t("hud-mp"),
                    ce.manpower_pool_k.to_num::<i64>()
                ));
                ui.label(format!(
                    "{}:{}%",
                    loc.0.t("hud-sat"),
                    ce.avg_satisfaction().to_num::<i64>()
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
                ui.separator();
                let mut speed_level = sim.0.clock().speed.level();
                if ui.button("+").clicked() {
                    speed_level = speed_level.saturating_add(1);
                }
                ui.label(format!("{speed_level}/{}", GameSpeed::MAX));
                if ui.button("-").clicked() {
                    speed_level = speed_level.saturating_sub(1);
                }
                if speed_level != sim.0.clock().speed.level() {
                    sim.0.clock_mut().speed = GameSpeed::new(speed_level);
                }

                let paused = sim.0.clock().paused;
                let pkey = if paused { "hud-paused" } else { "hud-running" };
                if ui.selectable_label(!paused, loc.0.t(pkey)).clicked() {
                    sim.0.clock_mut().paused = !paused;
                }
                let d = sim.0.clock().date;
                ui.label(format!(
                    "{:04}-{:02}-{:02} {:02}h",
                    d.year, d.month, d.day, d.hour
                ));
            });
        });

        ui.horizontal(|ui| {
            ui.toggle_value(&mut ui_state.show_econ, loc.0.t("hud-panel-economy"));
            ui.toggle_value(&mut ui_state.show_prod, loc.0.t("hud-panel-production"));
            ui.toggle_value(&mut ui_state.show_trade, loc.0.t("hud-panel-trade"));
            if let Some(msg) = &ui_state.last_status {
                ui.separator();
                ui.weak(msg);
            }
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

    // Economy & POPs Window.
    if ui_state.show_econ {
        draw_economy_window(ctx, &mut sim, &loc, &mut ui_state);
    }

    // Production Queue Window.
    if ui_state.show_prod {
        draw_production_window(ctx, &mut sim, &loc, &mut ui_state, state);
    }

    // Trade Window.
    if ui_state.show_trade {
        draw_trade_window(ctx, &mut sim, &loc, &mut ui_state);
    }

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
                    ui.horizontal(|ui| {
                        ui.label(format!("{}: {} ({})", loc.0.t("prov-owner"), cname, tag));
                        if ui_state.player_tag != *tag
                            && ui.small_button(loc.0.t("hud-play-as")).clicked()
                        {
                            ui_state.player_tag = tag.clone();
                        }
                    });
                }
                ui.label(format!("{}: {:?}", loc.0.t("prov-terrain"), prov.terrain));
                if let Some(pe) = sim.0.economy().provinces.get(&pid) {
                    ui.label(format!(
                        "{}: {}k",
                        loc.0.t("prov-pop"),
                        pe.population_thousands
                    ));
                    ui.label(format!("{}: {}", loc.0.t("prov-ic"), pe.base_ic));
                    ui.label(format!(
                        "{}: E:{} M:{} R:{} Oil:{}",
                        loc.0.t("prov-deposits"),
                        pe.deposits.energy.to_num::<i64>(),
                        pe.deposits.metal.to_num::<i64>(),
                        pe.deposits.rares.to_num::<i64>(),
                        pe.deposits.oil.to_num::<i64>(),
                    ));
                }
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

fn draw_economy_window(
    ctx: &egui::Context,
    sim: &mut SimResource,
    loc: &LocResource,
    ui_state: &mut UiState,
) {
    let tag = ui_state.player_tag.clone();
    let Some(ce_snapshot) = sim.0.economy().countries.get(&tag).cloned() else {
        return;
    };

    egui::Window::new(loc.0.t("econ-title"))
        .default_pos(egui::pos2(16.0, 82.0))
        .resizable(false)
        .show(ctx, |ui| {
            ui.strong(format!(
                "{tag} — {}: {} / {}",
                loc.0.t("hud-ic"),
                ce_snapshot.effective_ic.to_num::<i64>(),
                ce_snapshot.base_ic.to_num::<i64>()
            ));
            ui.label(format!(
                "{} {}: {} IC ({}%)",
                loc.0.t("econ-consumer"),
                loc.0.t("econ-demand"),
                ce_snapshot.required_consumer_ic.to_num::<i64>(),
                ce_snapshot.consumer_demand_pct
            ));
            ui.separator();
            ui.label(loc.0.t("econ-sliders"));
            ui.add(
                egui::Slider::new(&mut ui_state.draft_consumer, 0..=100)
                    .text(loc.0.t("econ-consumer")),
            );
            ui.add(
                egui::Slider::new(&mut ui_state.draft_production, 0..=100)
                    .text(loc.0.t("econ-production")),
            );
            ui.add(
                egui::Slider::new(&mut ui_state.draft_supplies, 0..=100)
                    .text(loc.0.t("econ-supplies")),
            );
            if ui.button(loc.0.t("econ-apply")).clicked()
                && let Some(ce) = sim.0.economy_mut().countries.get_mut(&tag)
            {
                ce.set_ic_shares(
                    ui_state.draft_consumer,
                    ui_state.draft_production,
                    ui_state.draft_supplies,
                );
                ui_state.draft_consumer = ce.consumer_share_pct;
                ui_state.draft_production = ce.production_share_pct;
                ui_state.draft_supplies = ce.supplies_share_pct;
            }
            ui.separator();
            ui.strong(loc.0.t("econ-pops"));
            for pop in &ce_snapshot.pops {
                let key = match pop.stratum {
                    PopStratum::Peasants => "pop-peasants",
                    PopStratum::Workers => "pop-workers",
                    PopStratum::Clerks => "pop-clerks",
                };
                let sat = pop.satisfaction.to_num::<f32>() / 100.0;
                ui.label(format!("{}: {}k", loc.0.t(key), pop.count_thousands));
                ui.add(
                    egui::ProgressBar::new(sat)
                        .text(format!("{}%", pop.satisfaction.to_num::<i64>())),
                );
            }
        });
}

fn draw_production_window(
    ctx: &egui::Context,
    sim: &mut SimResource,
    loc: &LocResource,
    ui_state: &mut UiState,
    map_state: &MapState,
) {
    let tag = ui_state.player_tag.clone();
    let Some(cfg) = sim.0.economy().config.clone() else {
        return;
    };
    let Some(ce_snapshot) = sim.0.economy().countries.get(&tag).cloned() else {
        return;
    };

    // Factory targets the selected owned province, falling back to country capital.
    let target_prov = map_state
        .selected
        .filter(|&pid| {
            map_state
                .data
                .provinces
                .get((pid - 1) as usize)
                .and_then(|p| p.owner_tag.as_deref())
                == Some(tag.as_str())
        })
        .or_else(|| {
            map_state
                .data
                .countries
                .iter()
                .find(|c| c.tag == tag)
                .and_then(|c| c.capital_province)
        });

    egui::Window::new(loc.0.t("prod-title"))
        .default_pos(egui::pos2(300.0, 82.0))
        .default_width(320.0)
        .show(ctx, |ui| {
            ui.strong(loc.0.t("prod-catalog"));
            for item in &cfg.production_items {
                ui.horizontal(|ui| {
                    let text = format!(
                        "{} ({} ICd, {}k MP)",
                        loc.0.t(&item.name_key),
                        item.cost_ic_days,
                        item.manpower_thousands
                    );
                    if ui.button(text).clicked() {
                        match sim
                            .0
                            .economy_mut()
                            .enqueue_production(&tag, &item.id, target_prov)
                        {
                            Ok(id) => ui_state.last_status = Some(format!("Queued #{id}")),
                            Err(e) => ui_state.last_status = Some(e.to_string()),
                        }
                    }
                });
            }
            ui.separator();
            ui.strong(loc.0.t("prod-queue"));
            if ce_snapshot.queue.is_empty() {
                ui.weak(loc.0.t("prod-empty"));
            } else {
                let mut cancel_id = None;
                for order in &ce_snapshot.queue {
                    let frac = (order.progress_ic_days.to_num::<f32>()
                        / order.cost_ic_days.to_num::<f32>().max(1.0))
                    .clamp(0.0, 1.0);
                    ui.horizontal(|ui| {
                        let name = cfg
                            .item(&order.item_id)
                            .map(|i| loc.0.t(&i.name_key))
                            .unwrap_or_else(|| order.item_id.clone());
                        ui.label(name);
                        if ui.small_button(loc.0.t("prod-cancel")).clicked() {
                            cancel_id = Some(order.id);
                        }
                    });
                    ui.add(egui::ProgressBar::new(frac).text(format!(
                        "{}/{} ICd",
                        order.progress_ic_days.to_num::<i64>(),
                        order.cost_ic_days.to_num::<i64>()
                    )));
                }
                if let Some(id) = cancel_id {
                    sim.0.economy_mut().cancel_production(&tag, id);
                }
            }

            if !ce_snapshot.completed_items.is_empty() {
                ui.separator();
                ui.strong(loc.0.t("prod-completed"));
                for (id, count) in &ce_snapshot.completed_items {
                    let name = cfg
                        .item(id)
                        .map(|i| loc.0.t(&i.name_key))
                        .unwrap_or_else(|| id.clone());
                    ui.label(format!("{name}: {count}"));
                }
            }
        });
}

fn draw_trade_window(
    ctx: &egui::Context,
    sim: &mut SimResource,
    loc: &LocResource,
    ui_state: &mut UiState,
) {
    let tag = ui_state.player_tag.clone();
    let deals = sim.0.economy().trades.clone();

    egui::Window::new(loc.0.t("trade-title"))
        .default_pos(egui::pos2(640.0, 82.0))
        .default_width(340.0)
        .show(ctx, |ui| {
            ui.strong(loc.0.t("trade-new"));
            egui::ComboBox::from_label(loc.0.t("trade-partner"))
                .selected_text(&ui_state.trade_partner)
                .show_ui(ui, |ui| {
                    for ptag in PLAYABLE_TAGS {
                        if ptag != tag {
                            ui.selectable_value(
                                &mut ui_state.trade_partner,
                                ptag.to_string(),
                                ptag,
                            );
                        }
                    }
                });
            ui.horizontal(|ui| {
                ui.label(loc.0.t("trade-give"));
                egui::ComboBox::from_id_salt("trade_exp_kind")
                    .selected_text(res_label(ui_state.trade_export_kind, loc))
                    .width(56.0)
                    .show_ui(ui, |ui| {
                        for rk in ResourceKind::ALL {
                            ui.selectable_value(
                                &mut ui_state.trade_export_kind,
                                rk,
                                res_label(rk, loc),
                            );
                        }
                    });
                ui.add(egui::DragValue::new(&mut ui_state.trade_export_amt).range(0..=500));
            });
            ui.horizontal(|ui| {
                ui.label(loc.0.t("trade-get"));
                egui::ComboBox::from_id_salt("trade_imp_kind")
                    .selected_text(res_label(ui_state.trade_import_kind, loc))
                    .width(56.0)
                    .show_ui(ui, |ui| {
                        for rk in ResourceKind::ALL {
                            ui.selectable_value(
                                &mut ui_state.trade_import_kind,
                                rk,
                                res_label(rk, loc),
                            );
                        }
                    });
                ui.add(egui::DragValue::new(&mut ui_state.trade_import_amt).range(0..=500));
            });
            if ui.button(loc.0.t("trade-create")).clicked() {
                match sim.0.economy_mut().create_trade(
                    &tag,
                    &ui_state.trade_partner,
                    ui_state.trade_export_kind,
                    ui_state.trade_export_amt,
                    ui_state.trade_import_kind,
                    ui_state.trade_import_amt,
                ) {
                    Ok(id) => ui_state.last_status = Some(format!("Trade #{id}")),
                    Err(e) => ui_state.last_status = Some(e.to_string()),
                }
            }
            ui.separator();
            ui.strong(loc.0.t("trade-active"));
            if deals.is_empty() {
                ui.weak(loc.0.t("trade-empty"));
            } else {
                let mut cancel_id = None;
                for deal in &deals {
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{} {} {} <-> {} {} {}",
                            deal.exporter,
                            deal.export_amount.to_num::<i64>(),
                            res_label(deal.export_kind, loc),
                            deal.importer,
                            deal.import_amount.to_num::<i64>(),
                            res_label(deal.import_kind, loc),
                        ));
                        if ui.small_button(loc.0.t("trade-cancel")).clicked() {
                            cancel_id = Some(deal.id);
                        }
                    });
                }
                if let Some(id) = cancel_id {
                    sim.0.economy_mut().cancel_trade(id);
                }
            }
        });
}
