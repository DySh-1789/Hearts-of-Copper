use std::collections::{BTreeMap, HashMap};

use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use hoc_data::map::ProvinceKind;
use hoc_data::tech::{TechBranch, TechEffect};
use hoc_sim::{
    Division, GameSpeed, MAX_ARMY_DIVISIONS, MAX_PLANNING_BONUS, PopStratum, ResourceKind,
};

use crate::audio::{AudioState, SfxQueue, UiSfx};
use crate::loc::LocResource;
use crate::map::{MapMode, MapState};
use crate::theme::{self, palette};
use crate::{AppScreen, InspectorOpen, MapOrderMode, SimResource, UiState};

const PLAYABLE_TAGS: [&str; 16] = [
    "GER", "SOV", "ENG", "FRA", "ITA", "USA", "JAP", "CHI", "MAN", "MEN", "GXC", "SHX", "PRC",
    "XSM", "YUN", "SIK",
];

const QUICK_SELECT_TAGS: [&str; 10] = [
    "GER", "SOV", "ENG", "FRA", "ITA", "USA", "JAP", "CHI", "MAN", "PRC",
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

/// Draws main menu, interactive country select, map-space country labels, frontline plans,
/// unit counters, drag selection marquee, copper war-room HUD, and bottom army bar.
#[allow(clippy::too_many_arguments)]
pub fn draw_hud_system(
    mut contexts: EguiContexts,
    mut screen: ResMut<AppScreen>,
    mut sim: ResMut<SimResource>,
    mut loc: ResMut<LocResource>,
    mut inspector: ResMut<InspectorOpen>,
    mut ui_state: ResMut<UiState>,
    mut map_state: Option<ResMut<MapState>>,
    mut audio: Option<ResMut<AudioState>>,
    mut sfx: ResMut<SfxQueue>,
    mut camera_q: Query<(&Camera, &GlobalTransform, &Projection, &mut Transform), With<Camera2d>>,
    mut theme_applied: Local<bool>,
) -> Result {
    let ctx = contexts.ctx_mut()?;
    if !*theme_applied {
        theme::apply_copper_theme(ctx);
        *theme_applied = true;
    }

    let mut viewport_ui = egui::Ui::new(
        ctx.clone(),
        "hoc_viewport".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );

    let Some(state_ref) = map_state.as_deref() else {
        egui::Window::new(loc.0.t("game-title"))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(loc.0.t("map-loading"));
            });
        return Ok(());
    };

    // Draw cartographic country labels on every screen so the live map feels alive.
    if let Ok((camera, cam_gtf, proj, _)) = camera_q.single() {
        let cam_scale = match proj {
            Projection::Orthographic(o) => o.scale,
            _ => 1.0,
        };
        let painter = viewport_ui.painter();
        draw_country_labels(painter, camera, cam_gtf, cam_scale, state_ref);
        if *screen == AppScreen::Playing {
            draw_command_overlay(painter, camera, cam_gtf, state_ref, &sim, &ui_state);
            draw_military_map_overlay(painter, camera, cam_gtf, state_ref, &sim, &loc, &ui_state);
            draw_drag_box_marquee(painter, state_ref);
        }
    }

    if *screen == AppScreen::MainMenu {
        let state = map_state.as_deref_mut().unwrap();
        draw_main_menu(ctx, &mut screen, &mut sim, &mut loc, &mut ui_state, state);
        return Ok(());
    }

    if *screen == AppScreen::CountrySelect {
        let mut launch_tag: Option<String> = None;
        let state = map_state.as_deref().unwrap();
        draw_country_select(
            ctx,
            &mut screen,
            &sim,
            &mut loc,
            &mut ui_state,
            state,
            &mut launch_tag,
        );
        if let Some(tag) = launch_tag {
            let mut cam_tf = camera_q.single_mut().ok().map(|(_, _, _, tf)| tf);
            crate::start_campaign_as(
                &tag,
                &mut sim.0,
                &mut ui_state,
                map_state.as_deref_mut(),
                cam_tf.as_deref_mut(),
            );
            *screen = AppScreen::Playing;
        }
        return Ok(());
    }

    // Sync slider drafts, active SimPlayerTag, and clear stale selections on country switch.
    if ui_state.synced_tag != ui_state.player_tag
        && let Some(ce) = sim.0.economy().countries.get(&ui_state.player_tag)
    {
        ui_state.draft_consumer = ce.consumer_share_pct;
        ui_state.draft_production = ce.production_share_pct;
        ui_state.draft_supplies = ce.supplies_share_pct;
        ui_state.selected_divs.clear();
        let new_tag = ui_state.player_tag.clone();
        ui_state.selected_army_id = sim.0.command().army_in_slot(&new_tag, 1).map(|a| a.id);
        ui_state.synced_tag = new_tag.clone();
        sim.0.set_player_tag(&new_tag);
    }

    egui::Panel::top("hoc_top_bar")
        .frame(theme::top_bar_frame())
        .show(&mut viewport_ui, |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(142.0);
                    ui.colored_label(
                        palette::COPPER_GLOW,
                        egui::RichText::new(loc.0.t("game-title").to_uppercase())
                            .strong()
                            .size(13.0),
                    );
                    ui.horizontal(|ui| {
                        egui::ComboBox::from_id_salt("player_tag_combo")
                            .width(56.0)
                            .selected_text(&ui_state.player_tag)
                            .show_ui(ui, |ui| {
                                for tag in PLAYABLE_TAGS {
                                    ui.selectable_value(
                                        &mut ui_state.player_tag,
                                        tag.to_string(),
                                        tag,
                                    );
                                }
                            });
                        let mil = sim.0.military();
                        let div_cnt = mil.divisions_for_country(&ui_state.player_tag);
                        let docks = mil
                            .dockyards
                            .get(&ui_state.player_tag)
                            .copied()
                            .unwrap_or(0);
                        ui.small(format!(
                            "{}:{div_cnt}  {}:{docks}",
                            loc.0.t("hud-divs"),
                            loc.0.t("hud-dockyards")
                        ));
                    });
                });
                ui.separator();

                // Center: resource ticker strip + navigation tabs.
                ui.vertical(|ui| {
                    ui.horizontal(|ui| {
                        if let Some(ce) = sim.0.economy().countries.get(&ui_state.player_tag) {
                            let fmt_res = |ui: &mut egui::Ui, label: &str, val: i64, d: i64| {
                                let sign = if d >= 0 { "+" } else { "" };
                                let col = if d >= 0 {
                                    palette::CREAM_TEXT
                                } else {
                                    palette::ALERT_CRIMSON
                                };
                                ui.label(
                                    egui::RichText::new(format!("{label}:{val}"))
                                        .strong()
                                        .color(palette::CREAM_TEXT)
                                        .size(11.5),
                                );
                                ui.label(
                                    egui::RichText::new(format!("({sign}{d})"))
                                        .color(col)
                                        .size(10.0),
                                );
                            };
                            fmt_res(
                                ui,
                                &loc.0.t("hud-energy"),
                                ce.stockpile.energy.to_num::<i64>(),
                                ce.daily_delta.energy.to_num::<i64>(),
                            );
                            fmt_res(
                                ui,
                                &loc.0.t("hud-metal"),
                                ce.stockpile.metal.to_num::<i64>(),
                                ce.daily_delta.metal.to_num::<i64>(),
                            );
                            fmt_res(
                                ui,
                                &loc.0.t("hud-rares"),
                                ce.stockpile.rares.to_num::<i64>(),
                                ce.daily_delta.rares.to_num::<i64>(),
                            );
                            fmt_res(
                                ui,
                                &loc.0.t("hud-oil"),
                                ce.stockpile.oil.to_num::<i64>(),
                                ce.daily_delta.oil.to_num::<i64>(),
                            );
                            fmt_res(
                                ui,
                                &loc.0.t("hud-supplies"),
                                ce.stockpile.supplies.to_num::<i64>(),
                                ce.daily_delta.supplies.to_num::<i64>(),
                            );
                            ui.separator();
                            ui.colored_label(
                                palette::COPPER_BRIGHT,
                                format!(
                                    "{}:{}/{}",
                                    loc.0.t("hud-ic"),
                                    ce.effective_ic.to_num::<i64>(),
                                    ce.base_ic.to_num::<i64>()
                                ),
                            );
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
                    });
                    ui.horizontal(|ui| {
                        ui.toggle_value(&mut ui_state.show_econ, loc.0.t("hud-panel-economy"));
                        ui.toggle_value(&mut ui_state.show_prod, loc.0.t("hud-panel-production"));
                        ui.toggle_value(&mut ui_state.show_trade, loc.0.t("hud-panel-trade"));
                        ui.toggle_value(&mut ui_state.show_army, loc.0.t("hud-panel-army"));
                        ui.toggle_value(&mut ui_state.show_designer, loc.0.t("hud-panel-designer"));
                        let wing_cnt = sim.0.air().wings_for_country(&ui_state.player_tag);
                        if ui
                            .toggle_value(
                                &mut ui_state.show_air,
                                format!("{} ({wing_cnt})", loc.0.t("hud-panel-air")),
                            )
                            .clicked()
                        {
                            sfx.play(UiSfx::CopperClick);
                        }
                        let ship_cnt = sim.0.naval().ships_for_country(&ui_state.player_tag);
                        if ui
                            .toggle_value(
                                &mut ui_state.show_navy,
                                format!("{} ({ship_cnt})", loc.0.t("hud-panel-navy")),
                            )
                            .clicked()
                        {
                            sfx.play(UiSfx::CopperClick);
                        }
                        if ui
                            .toggle_value(&mut ui_state.show_ledger, loc.0.t("hud-panel-ledger"))
                            .clicked()
                        {
                            sfx.play(UiSfx::CopperClick);
                        }
                        if ui
                            .toggle_value(
                                &mut ui_state.show_decisions,
                                loc.0.t("hud-panel-decisions"),
                            )
                            .clicked()
                        {
                            sfx.play(UiSfx::CopperClick);
                        }
                        ui.toggle_value(&mut ui_state.show_dip, loc.0.t("hud-panel-diplomacy"));
                        ui.toggle_value(&mut ui_state.show_tech, loc.0.t("hud-panel-tech"));
                        let ev_pending = sim.0.events().pending_player_events.len();
                        let ev_label = if ev_pending > 0 {
                            format!("{} ({ev_pending})", loc.0.t("hud-panel-events"))
                        } else {
                            loc.0.t("hud-panel-events")
                        };
                        ui.toggle_value(&mut ui_state.show_events, ev_label);
                        if ui
                            .toggle_value(&mut ui_state.show_summary, loc.0.t("hud-panel-summary"))
                            .clicked()
                        {
                            sfx.play(UiSfx::CopperClick);
                        }
                        if ui
                            .toggle_value(&mut ui_state.show_saves, loc.0.t("hud-panel-saves"))
                            .clicked()
                            && ui_state.show_saves
                        {
                            ui_state.save_list_dirty = true;
                        }
                        if let Some(a) = audio.as_deref_mut() {
                            let sfx_label = if a.muted {
                                loc.0.t("hud-audio-muted")
                            } else {
                                loc.0.t("hud-audio-on")
                            };
                            if ui.selectable_label(!a.muted, sfx_label).clicked() {
                                a.muted = !a.muted;
                                if !a.muted {
                                    sfx.play(UiSfx::CopperClick);
                                }
                            }
                        }
                        ui.separator();
                        let ai_on = sim.0.ai().enabled;
                        let ai_decisions = sim.0.ai().decisions_made;
                        let ai_label = if ai_on {
                            loc.0.t("hud-ai-on")
                        } else {
                            loc.0.t("hud-ai-off")
                        };
                        let ai_btn = ui.selectable_label(ai_on, ai_label).on_hover_text(format!(
                            "{}: {ai_decisions}",
                            loc.0.t("hud-ai-decisions")
                        ));
                        if ai_btn.clicked() {
                            sim.0.ai_mut().enabled = !ai_on;
                        }
                        let wars = sim.0.military().active_wars_for(&ui_state.player_tag);
                        if wars > 0 {
                            ui.separator();
                            ui.colored_label(
                                palette::ALERT_CRIMSON,
                                format!("{}: {wars}", loc.0.t("hud-wars")),
                            );
                        }
                        if !ui_state.selected_divs.is_empty() {
                            ui.separator();
                            ui.colored_label(
                                palette::GOLD_SELECT,
                                format!(
                                    "{}: {}",
                                    loc.0.t("army-selected"),
                                    ui_state.selected_divs.len()
                                ),
                            );
                        }
                        if let Some(msg) = &ui_state.last_status {
                            ui.separator();
                            ui.small(egui::RichText::new(msg).color(palette::MUTED_TEXT));
                        }
                    });
                });

                // Right: circular World Tension brass gauge, date, speed, lang/F12.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            if ui.small_button(loc.0.t("menu-return")).clicked() {
                                sim.0.clock_mut().paused = true;
                                ui_state.order_mode = MapOrderMode::Normal;
                                ui_state.general_picker_army = None;
                                *screen = AppScreen::MainMenu;
                            }
                            if ui.small_button(loc.0.t("hud-toggle-lang")).clicked() {
                                loc.0.toggle_locale();
                            }
                            if ui
                                .selectable_label(inspector.0, loc.0.t("hud-toggle-inspector"))
                                .clicked()
                            {
                                inspector.0 = !inspector.0;
                            }
                            let d = sim.0.clock().date;
                            ui.strong(format!(
                                "{:04}-{:02}-{:02} {:02}h",
                                d.year, d.month, d.day, d.hour
                            ));
                        });
                        ui.horizontal(|ui| {
                            let mut speed_level = sim.0.clock().speed.level();
                            if ui.small_button("+").clicked() {
                                speed_level = speed_level.saturating_add(1);
                            }
                            ui.label(format!("{speed_level}/{}", GameSpeed::MAX));
                            if ui.small_button("-").clicked() {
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
                        });
                    });
                    theme::draw_tension_gauge(
                        ui,
                        sim.0.diplomacy().world_tension,
                        &loc.0.t("hud-tension-tooltip"),
                    );
                });
            });
        });

    let state = map_state.as_deref_mut().unwrap();

    // Pick-mode banner when assigning frontline or offensive target on the map.
    if ui_state.order_mode != MapOrderMode::Normal {
        let hint_key = match ui_state.order_mode {
            MapOrderMode::PickFrontline(_) => "army-pick-front-hint",
            MapOrderMode::PickGoal(_) => "army-pick-goal-hint",
            MapOrderMode::Normal => "",
        };
        egui::Window::new("order_mode_banner")
            .title_bar(false)
            .frame(theme::copper_panel_frame())
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 62.0))
            .resizable(false)
            .show(ctx, |ui| {
                ui.colored_label(palette::GOLD_SELECT, loc.0.t(hint_key));
            });
    }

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

    // Army & Selected Divisions Window.
    if ui_state.show_army {
        let mut focus_pid = None;
        draw_army_window(ctx, &mut sim, &loc, &mut ui_state, state, &mut focus_pid);
        if let Some(pid) = focus_pid
            && let Some(prov) = state.data.provinces.get((pid - 1) as usize)
        {
            state.selected = Some(pid);
            let target = state.centroid_to_world(prov.centroid, 0.0);
            if let Ok((_, _, _, mut cam_tf)) = camera_q.single_mut() {
                cam_tf.translation.x = target.x;
                cam_tf.translation.y = target.y;
            }
        }
    }

    if ui_state.show_designer {
        draw_template_designer_window(ctx, &mut sim, &loc, &mut ui_state);
    }
    if ui_state.show_air {
        draw_air_window(ctx, &mut sim, &loc, &mut ui_state, state, &mut sfx);
    }
    if ui_state.show_navy {
        draw_navy_window(ctx, &mut sim, &loc, &mut ui_state, state, &mut sfx);
    }
    if ui_state.show_ledger {
        draw_ledger_window(ctx, &sim, &loc, &mut ui_state, &mut sfx);
    }
    if ui_state.show_decisions {
        draw_decisions_window(ctx, &mut sim, &loc, &mut ui_state, &mut sfx);
    }

    // Stage 5-10 windows: Diplomacy, Tech Tree, Events Log, Saves, Summary/Victory, General Picker, and Popups.
    if ui_state.show_dip {
        draw_diplomacy_window(ctx, &mut sim, &loc, &mut ui_state, state);
    }
    if ui_state.show_tech {
        draw_tech_window(ctx, &mut sim, &loc, &mut ui_state);
    }
    if ui_state.show_events {
        draw_events_window(ctx, &sim, &loc);
    }
    if ui_state.show_saves {
        let _ = draw_saves_window(ctx, &mut sim, &loc, &mut ui_state, Some(state));
    }
    let auto_endgame =
        sim.0.stats().winner_faction.is_some() && !sim.0.stats().endgame_acknowledged;
    if ui_state.show_summary || auto_endgame {
        draw_summary_window(ctx, &mut sim, &loc, &mut ui_state, &mut screen, &mut sfx);
    }
    if let Some(army_id) = ui_state.general_picker_army {
        draw_general_picker(ctx, &mut sim, &loc, &mut ui_state, army_id);
    }
    draw_pending_event_popup(ctx, &mut sim, &loc, state);
    draw_army_bar(ctx, &mut sim, &loc, &mut ui_state);

    // Bottom-right map mode selector (1-5).
    egui::Window::new("map_modes")
        .title_bar(false)
        .frame(theme::copper_panel_frame())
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
        .frame(theme::copper_panel_frame())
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

                let controller_tag = sim
                    .0
                    .military()
                    .controllers
                    .get(&pid)
                    .cloned()
                    .or_else(|| prov.owner_tag.clone());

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

                if let Some(ctrl) = &controller_tag {
                    if prov.owner_tag.as_deref() != Some(ctrl.as_str()) {
                        ui.colored_label(
                            egui::Color32::from_rgb(245, 198, 92),
                            format!("{}: {ctrl}", loc.0.t("prov-controller")),
                        );
                    }
                    let ideo = sim.0.diplomacy().ideology(ctrl);
                    let fac = sim
                        .0
                        .diplomacy()
                        .country_faction(ctrl)
                        .and_then(|fid| sim.0.diplomacy().factions.get(fid))
                        .map(|f| loc.0.t(&f.name_key))
                        .unwrap_or_else(|| loc.0.t("dip-none"));
                    ui.label(format!(
                        "{}: {} | {}: {}",
                        loc.0.t("prov-ideology"),
                        loc.0.t(ideo.loc_key()),
                        loc.0.t("prov-faction"),
                        fac
                    ));
                    if *ctrl != ui_state.player_tag && prov.kind == ProvinceKind::Land {
                        let at_war = sim.0.military().are_at_war(&ui_state.player_tag, ctrl);
                        let is_ally = sim.0.diplomacy().is_ally(&ui_state.player_tag, ctrl);
                        let has_acc = sim
                            .0
                            .diplomacy()
                            .military_access
                            .contains(&(ui_state.player_tag.clone(), ctrl.clone()));
                        let ptag = ui_state.player_tag.clone();
                        ui.horizontal(|ui| {
                            if at_war {
                                if ui
                                    .button(format!("{} ({ctrl})", loc.0.t("prov-make-peace")))
                                    .clicked()
                                {
                                    sim.0.make_peace_treaty(&ptag, ctrl);
                                    state.dirty_lut = true;
                                    ui_state.last_status = Some(format!(
                                        "{}: {ptag} - {ctrl}",
                                        loc.0.t("status-peace")
                                    ));
                                }
                            } else if !is_ally
                                && ui
                                    .button(format!("{} ({ctrl})", loc.0.t("prov-declare-war")))
                                    .clicked()
                            {
                                sim.0.declare_war_with_allies(&ptag, ctrl);
                                state.dirty_lut = true;
                                ui_state.last_status =
                                    Some(format!("{}: {ptag} vs {ctrl}", loc.0.t("status-war")));
                            }
                            if !at_war && !is_ally {
                                let acc_key = if has_acc {
                                    "dip-revoke-access"
                                } else {
                                    "dip-grant-access"
                                };
                                if ui.small_button(loc.0.t(acc_key)).clicked() {
                                    if has_acc {
                                        sim.0.diplomacy_mut().revoke_access(&ptag, ctrl);
                                    } else {
                                        sim.0.diplomacy_mut().grant_access(&ptag, ctrl);
                                    }
                                    state.dirty_lut = true;
                                }
                            }
                        });
                    }
                }

                ui.label(format!(
                    "{}: {}",
                    loc.0.t("prov-terrain"),
                    loc.0.t(prov.terrain.loc_key())
                ));
                if prov.kind == ProvinceKind::Land {
                    let supplied = sim.0.military().supplied_provinces.contains(&pid);
                    let sup_key = if supplied {
                        "prov-supplied"
                    } else {
                        "prov-unsupplied"
                    };
                    let sup_color = if supplied {
                        egui::Color32::from_rgb(104, 214, 122)
                    } else {
                        egui::Color32::from_rgb(235, 98, 86)
                    };
                    ui.colored_label(sup_color, loc.0.t(sup_key));
                }

                if let Some(pe) = sim.0.economy().provinces.get(&pid).cloned() {
                    ui.label(format!(
                        "{}: {}k",
                        loc.0.t("prov-pop"),
                        pe.population_thousands
                    ));
                    ui.label(format!("{}: {}", loc.0.t("prov-ic"), pe.base_ic));
                    ui.label(format!(
                        "{}: {}/5  |  {}: {}/5  |  {}: {}/3  |  {}: {}/5",
                        loc.0.t("bldg-infra"),
                        pe.infra_level,
                        loc.0.t("bldg-fort"),
                        pe.fort_level,
                        loc.0.t("bldg-port"),
                        pe.port_level,
                        loc.0.t("bldg-aa"),
                        pe.aa_level
                    ));
                    let ptag = ui_state.player_tag.clone();
                    if controller_tag.as_deref() == Some(ptag.as_str()) {
                        ui.horizontal(|ui| {
                            if pe.infra_level < 5
                                && ui
                                    .small_button(format!("+{}", loc.0.t("bldg-infra")))
                                    .clicked()
                                && let Ok(id) = sim.0.economy_mut().enqueue_production(
                                    &ptag,
                                    "infrastructure",
                                    Some(pid),
                                )
                            {
                                ui_state.last_status =
                                    Some(format!("{} #{id}", loc.0.t("status-queued")));
                            }
                            if pe.fort_level < 5
                                && ui
                                    .small_button(format!("+{}", loc.0.t("bldg-fort")))
                                    .clicked()
                                && let Ok(id) = sim.0.economy_mut().enqueue_production(
                                    &ptag,
                                    "land_fort",
                                    Some(pid),
                                )
                            {
                                ui_state.last_status =
                                    Some(format!("{} #{id}", loc.0.t("status-queued")));
                            }
                            if prov.is_coastal
                                && pe.port_level < 3
                                && ui
                                    .small_button(format!("+{}", loc.0.t("bldg-port")))
                                    .clicked()
                                && let Ok(id) = sim.0.economy_mut().enqueue_production(
                                    &ptag,
                                    "naval_port",
                                    Some(pid),
                                )
                            {
                                ui_state.last_status =
                                    Some(format!("{} #{id}", loc.0.t("status-queued")));
                            }
                            if pe.aa_level < 5
                                && ui
                                    .small_button(format!("+{}", loc.0.t("bldg-aa")))
                                    .clicked()
                                && let Ok(id) = sim.0.economy_mut().enqueue_production(
                                    &ptag,
                                    "anti_air",
                                    Some(pid),
                                )
                            {
                                ui_state.last_status =
                                    Some(format!("{} #{id}", loc.0.t("status-queued")));
                            }
                        });
                    }
                    ui.label(format!(
                        "{}: {}:{} {}:{} {}:{} {}:{}",
                        loc.0.t("prov-deposits"),
                        loc.0.t("hud-energy"),
                        pe.deposits.energy.to_num::<i64>(),
                        loc.0.t("hud-metal"),
                        pe.deposits.metal.to_num::<i64>(),
                        loc.0.t("hud-rares"),
                        pe.deposits.rares.to_num::<i64>(),
                        loc.0.t("hud-oil"),
                        pe.deposits.oil.to_num::<i64>(),
                    ));
                }

                // Stationed divisions & active battle info.
                let stationed = sim.0.military().divisions_in_province(pid);
                if !stationed.is_empty() {
                    let friendly_ids: Vec<u64> = stationed
                        .iter()
                        .filter(|d| d.owner_tag == ui_state.player_tag)
                        .map(|d| d.id)
                        .collect();
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{}: {}",
                            loc.0.t("prov-divisions"),
                            stationed.len()
                        ));
                        if !friendly_ids.is_empty()
                            && ui.small_button(loc.0.t("prov-select-divs")).clicked()
                        {
                            ui_state.selected_divs = friendly_ids;
                            ui_state.show_army = true;
                        }
                    });
                }

                if let Some(battle) = sim.0.military().battles.get(&pid) {
                    let tag_amphib = if battle.is_amphibious {
                        format!(" [{}]", loc.0.t("badge-sea"))
                    } else {
                        String::new()
                    };
                    ui.colored_label(
                        egui::Color32::from_rgb(255, 118, 92),
                        format!(
                            "{}: {} ({}) vs {} ({}) {}h{tag_amphib}",
                            loc.0.t("prov-battle"),
                            battle.attacker_tag,
                            battle.attacker_ids.len(),
                            battle.defender_tag,
                            battle.defender_ids.len(),
                            battle.hours_elapsed
                        ),
                    );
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

/// Renders vintage cartographic country names centered over each homeland cluster.
fn draw_country_labels(
    painter: &egui::Painter,
    camera: &Camera,
    cam_gtf: &GlobalTransform,
    cam_scale: f32,
    map_state: &MapState,
) {
    let ref_x = cam_gtf.translation().x;
    let clip = painter.clip_rect().expand(120.0);
    // Keep names legible on political/diplomacy/supply views; slightly dimmer in Terrain/Resources.
    let alpha = match map_state.mode {
        MapMode::Political | MapMode::Diplomacy => 190,
        _ => 115,
    };

    for lbl in &map_state.country_labels {
        let world = map_state.centroid_to_world(lbl.centroid, ref_x);
        let Ok(vp) = camera.world_to_viewport(cam_gtf, world.extend(0.0)) else {
            continue;
        };
        let pos = egui::pos2(vp.x, vp.y);
        if !clip.contains(pos) {
            continue;
        }
        // Scale font smoothly with country homeland width and camera zoom.
        let size = (lbl.span_px / (cam_scale * 21.0)).clamp(0.0, 28.0);
        if size < 9.5 {
            continue;
        }
        let font = egui::FontId::proportional(size);
        let shadow_col =
            egui::Color32::from_rgba_unmultiplied(16, 14, 12, (alpha as f32 * 0.52) as u8);
        let ink_col = egui::Color32::from_rgba_unmultiplied(240, 232, 214, alpha);
        // Subtle 1px drop halo for crisp contrast over borders and muted country hues.
        painter.text(
            pos + egui::vec2(1.0, 1.0),
            egui::Align2::CENTER_CENTER,
            &lbl.name,
            font.clone(),
            shadow_col,
        );
        painter.text(pos, egui::Align2::CENTER_CENTER, &lbl.name, font, ink_col);
    }
}

fn draw_military_map_overlay(
    painter: &egui::Painter,
    camera: &Camera,
    cam_gtf: &GlobalTransform,
    map_state: &MapState,
    sim: &SimResource,
    loc: &LocResource,
    ui_state: &UiState,
) {
    let ref_x = cam_gtf.translation().x;
    let to_screen = |pid: u32| -> Option<egui::Pos2> {
        let prov = map_state.data.provinces.get((pid - 1) as usize)?;
        let world = map_state.centroid_to_world(prov.centroid, ref_x);
        let vp = camera.world_to_viewport(cam_gtf, world.extend(0.0)).ok()?;
        Some(egui::pos2(vp.x, vp.y))
    };

    let mil = sim.0.military();
    let cfg = mil.config.as_ref();
    let mut country_colors: HashMap<&str, egui::Color32> =
        HashMap::with_capacity(map_state.data.countries.len());
    for c in &map_state.data.countries {
        country_colors.insert(
            c.tag.as_str(),
            egui::Color32::from_rgb(c.color[0], c.color[1], c.color[2]),
        );
    }

    let screen_rect = painter.clip_rect().expand(60.0);
    let selected_set: std::collections::BTreeSet<u64> =
        ui_state.selected_divs.iter().copied().collect();

    // 1. Movement path arrows for player or selected divisions.
    let mut drawn_edges: std::collections::BTreeSet<(u32, u32, bool)> =
        std::collections::BTreeSet::new();
    for div in mil.divisions.values() {
        if div.path.is_empty() {
            continue;
        }
        let is_sel = selected_set.contains(&div.id);
        if !is_sel && div.owner_tag != ui_state.player_tag {
            continue;
        }
        let mut prev = div.province_id;
        for &next in &div.path {
            let is_sea = mil
                .province_nav
                .get(&next)
                .is_some_and(|n| n.kind == ProvinceKind::Sea)
                || mil
                    .province_nav
                    .get(&prev)
                    .is_some_and(|n| n.kind == ProvinceKind::Sea);
            if drawn_edges.insert((prev, next, is_sea))
                && let (Some(a), Some(b)) = (to_screen(prev), to_screen(next))
                && (screen_rect.contains(a) || screen_rect.contains(b))
                && a.distance(b) < 900.0
            {
                let color = if is_sea {
                    egui::Color32::from_rgba_unmultiplied(104, 196, 214, 215)
                } else if is_sel {
                    egui::Color32::from_rgba_unmultiplied(234, 178, 92, 240)
                } else {
                    egui::Color32::from_rgba_unmultiplied(112, 186, 134, 200)
                };
                let width = if is_sel { 2.8 } else { 1.8 };
                if is_sea {
                    draw_dashed_line(painter, a, b, 6.0, 4.0, egui::Stroke::new(width, color));
                } else {
                    painter.line_segment([a, b], egui::Stroke::new(width, color));
                }
                draw_arrowhead(painter, a, b, 7.0, color);
            }
            prev = next;
        }
    }

    // 2. Group divisions per province into crisp NATO-style counters with country color stripe.
    let mut stacks: BTreeMap<u32, Vec<&Division>> = BTreeMap::new();
    for div in mil.divisions.values() {
        stacks.entry(div.province_id).or_default().push(div);
    }

    for (pid, divs) in stacks {
        let Some(center) = to_screen(pid) else {
            continue;
        };
        if !screen_rect.contains(center) {
            continue;
        }
        let first = divs[0];
        let any_selected = divs.iter().any(|d| selected_set.contains(&d.id));
        let any_combat = divs.iter().any(|d| d.in_combat);
        let any_unsupplied = divs.iter().any(|d| !d.in_supply);
        let any_embarked = divs.iter().any(|d| d.is_embarked);

        let w = if any_selected { 44.0 } else { 38.0 };
        let h = if any_selected { 28.0 } else { 25.0 };
        let rect = egui::Rect::from_center_size(center, egui::vec2(w, h));
        let base_color = country_colors
            .get(first.owner_tag.as_str())
            .copied()
            .unwrap_or(egui::Color32::from_rgb(132, 132, 132));

        let border_color = if any_selected {
            palette::GOLD_SELECT
        } else if any_combat {
            palette::ALERT_CRIMSON
        } else {
            palette::COPPER_DIM
        };
        let border_w = if any_selected || any_combat { 2.0 } else { 1.1 };

        // Crisp drop shadow and warm gunmetal/parchment NATO counter box.
        painter.rect_filled(
            rect.translate(egui::vec2(1.5, 1.5)),
            2.5,
            egui::Color32::from_black_alpha(140),
        );
        painter.rect_filled(rect, 2.5, palette::PARCHMENT_BG);
        // Country identity stripe across the left margin.
        let stripe = egui::Rect::from_min_size(rect.min, egui::vec2(5.5, rect.height()));
        painter.rect_filled(stripe, 2.0, base_color);
        painter.rect_stroke(
            rect,
            2.5,
            egui::Stroke::new(border_w, border_color),
            egui::StrokeKind::Outside,
        );

        let code = cfg
            .and_then(|c| c.unit_type(&first.unit_type))
            .map(|u| u.short_code.as_str())
            .unwrap_or("DIV");

        // Geometric NATO tactical symbol in dark sepia ink.
        let sym_rect = egui::Rect::from_min_max(
            egui::pos2(rect.left() + 8.0, rect.top() + 3.0),
            egui::pos2(
                if divs.len() > 1 {
                    rect.right() - 12.0
                } else {
                    rect.right() - 4.0
                },
                rect.bottom() - 9.0,
            ),
        );
        painter.rect_stroke(
            sym_rect,
            1.0,
            egui::Stroke::new(0.8, palette::SEPIA_INK),
            egui::StrokeKind::Inside,
        );
        theme::draw_nato_symbol(painter, sym_rect, code, palette::SEPIA_INK);

        // Stack count badge when multiple divisions share a province.
        if divs.len() > 1 {
            painter.text(
                egui::pos2(rect.right() - 6.0, rect.center().y - 3.0),
                egui::Align2::CENTER_CENTER,
                format!("{}", divs.len()),
                egui::FontId::monospace(9.5),
                palette::SEPIA_INK,
            );
        }

        // Average strength & org bars at bottom of counter.
        let mut str_sum = 0.0f32;
        let mut org_sum = 0.0f32;
        for d in &divs {
            let max_s = cfg
                .and_then(|c| c.unit_type(&d.unit_type))
                .map(|u| u.max_strength as f32)
                .unwrap_or(100.0)
                .max(1.0);
            let max_o = cfg
                .and_then(|c| c.unit_type(&d.unit_type))
                .map(|u| u.max_org as f32)
                .unwrap_or(40.0)
                .max(1.0);
            str_sum += (d.strength.to_num::<f32>() / max_s).clamp(0.0, 1.0);
            org_sum += (d.org.to_num::<f32>() / max_o).clamp(0.0, 1.0);
        }
        let inv_n = 1.0 / divs.len() as f32;
        let str_frac = str_sum * inv_n;
        let org_frac = org_sum * inv_n;

        let bar_w = w - 9.0;
        let bx = rect.left() + 7.0;
        let str_rect =
            egui::Rect::from_min_size(egui::pos2(bx, rect.bottom() - 7.5), egui::vec2(bar_w, 2.5));
        let org_rect =
            egui::Rect::from_min_size(egui::pos2(bx, rect.bottom() - 4.0), egui::vec2(bar_w, 2.5));
        painter.rect_filled(str_rect, 0.0, egui::Color32::from_black_alpha(180));
        painter.rect_filled(
            egui::Rect::from_min_size(str_rect.min, egui::vec2(bar_w * str_frac, 3.0)),
            0.0,
            egui::Color32::from_rgb(232, 168, 56),
        );
        painter.rect_filled(org_rect, 0.0, egui::Color32::from_black_alpha(180));
        painter.rect_filled(
            egui::Rect::from_min_size(org_rect.min, egui::vec2(bar_w * org_frac, 3.0)),
            0.0,
            egui::Color32::from_rgb(76, 214, 102),
        );

        // Status indicator pips (red = out of supply, cyan = embarked on sea transport).
        if any_unsupplied {
            painter.circle_filled(
                egui::pos2(rect.right() - 2.0, rect.top() + 2.0),
                4.0,
                egui::Color32::from_rgb(232, 54, 48),
            );
        }
        if any_embarked {
            painter.circle_filled(
                egui::pos2(rect.left() + 2.0, rect.top() + 2.0),
                4.0,
                egui::Color32::from_rgb(76, 212, 240),
            );
        }
    }

    // 3. Active battle markers.
    for battle in mil.battles.values() {
        let Some(center) = to_screen(battle.province_id) else {
            continue;
        };
        if !screen_rect.contains(center) {
            continue;
        }
        let badge = center - egui::vec2(0.0, 22.0);
        let r = egui::Rect::from_center_size(badge, egui::vec2(30.0, 14.0));
        painter.rect_filled(r, 2.0, egui::Color32::from_rgb(186, 42, 34));
        painter.rect_stroke(
            r,
            2.0,
            egui::Stroke::new(1.0, egui::Color32::from_rgb(255, 224, 128)),
            egui::StrokeKind::Outside,
        );
        let label = if battle.is_amphibious {
            loc.0.t("badge-amp")
        } else {
            loc.0.t("badge-bat")
        };
        painter.text(
            badge,
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::monospace(8.5),
            egui::Color32::from_rgb(255, 244, 216),
        );
    }

    // 4. Capital city star markers.
    for (tag, &cap_pid) in &mil.capitals {
        let Some(pos) = to_screen(cap_pid) else {
            continue;
        };
        if !screen_rect.contains(pos) {
            continue;
        }
        let is_player = tag == &ui_state.player_tag;
        let star_col = if is_player {
            palette::GOLD_SELECT
        } else {
            palette::CREAM_TEXT
        };
        painter.circle_stroke(
            pos,
            if is_player { 6.0 } else { 4.2 },
            egui::Stroke::new(1.2, palette::SEPIA_INK),
        );
        painter.text(
            pos,
            egui::Align2::CENTER_CENTER,
            "*",
            egui::FontId::proportional(if is_player { 14.0 } else { 10.5 }),
            star_col,
        );
    }

    // 5. Air wing badges (grouped by active target province).
    let mut air_counts: BTreeMap<u32, (usize, bool)> = BTreeMap::new();
    for w in sim.0.air().wings.values() {
        let entry = air_counts.entry(w.target_province).or_insert((0, false));
        entry.0 += 1;
        if w.owner_tag == ui_state.player_tag {
            entry.1 = true;
        }
    }
    for (pid, (cnt, is_mine)) in air_counts {
        let Some(center) = to_screen(pid) else {
            continue;
        };
        if !screen_rect.contains(center) {
            continue;
        }
        let pos = center + egui::vec2(18.0, -18.0);
        let r = egui::Rect::from_center_size(pos, egui::vec2(26.0, 12.0));
        let fill = if is_mine {
            palette::COPPER_MID
        } else {
            egui::Color32::from_rgb(76, 62, 52)
        };
        painter.rect_filled(r, 2.0, fill);
        painter.rect_stroke(
            r,
            2.0,
            egui::Stroke::new(0.8, palette::CREAM_TEXT),
            egui::StrokeKind::Inside,
        );
        painter.text(
            pos,
            egui::Align2::CENTER_CENTER,
            format!("A{cnt}"),
            egui::FontId::monospace(8.0),
            palette::CREAM_TEXT,
        );
    }

    // 6. Naval fleet badges (grouped by sea zone).
    let mut sea_counts: BTreeMap<u32, (usize, bool)> = BTreeMap::new();
    for s in sim.0.naval().ships.values() {
        let entry = sea_counts.entry(s.sea_zone).or_insert((0, false));
        entry.0 += 1;
        if s.owner_tag == ui_state.player_tag {
            entry.1 = true;
        }
    }
    for (zone, (cnt, is_mine)) in sea_counts {
        let Some(center) = to_screen(zone) else {
            continue;
        };
        if !screen_rect.contains(center) {
            continue;
        }
        let r = egui::Rect::from_center_size(center, egui::vec2(28.0, 13.0));
        let fill = if is_mine {
            egui::Color32::from_rgb(44, 108, 148)
        } else {
            egui::Color32::from_rgb(38, 62, 86)
        };
        painter.rect_filled(r, 3.0, fill);
        painter.rect_stroke(
            r,
            3.0,
            egui::Stroke::new(0.9, egui::Color32::from_rgb(184, 224, 242)),
            egui::StrokeKind::Inside,
        );
        painter.text(
            center,
            egui::Align2::CENTER_CENTER,
            format!("N{cnt}"),
            egui::FontId::monospace(8.2),
            egui::Color32::from_rgb(232, 246, 255),
        );
    }
}

fn draw_dashed_line(
    painter: &egui::Painter,
    a: egui::Pos2,
    b: egui::Pos2,
    dash: f32,
    gap: f32,
    stroke: egui::Stroke,
) {
    let delta = b - a;
    let dist = delta.length();
    if dist < 1.0 {
        return;
    }
    let dir = delta / dist;
    let mut t = 0.0;
    while t < dist {
        let end = (t + dash).min(dist);
        painter.line_segment([a + dir * t, a + dir * end], stroke);
        t += dash + gap;
    }
}

fn draw_arrowhead(
    painter: &egui::Painter,
    a: egui::Pos2,
    b: egui::Pos2,
    size: f32,
    color: egui::Color32,
) {
    let delta = b - a;
    let dist = delta.length();
    if dist < 8.0 {
        return;
    }
    let dir = delta / dist;
    let perp = egui::vec2(-dir.y, dir.x);
    let tip = b - dir * 8.0;
    let left = tip - dir * size + perp * (size * 0.55);
    let right = tip - dir * size - perp * (size * 0.55);
    painter.add(egui::Shape::convex_polygon(
        vec![tip, left, right],
        color,
        egui::Stroke::NONE,
    ));
}

fn draw_army_window(
    ctx: &egui::Context,
    sim: &mut SimResource,
    loc: &LocResource,
    ui_state: &mut UiState,
    map_state: &MapState,
    focus_pid: &mut Option<u32>,
) {
    let tag = ui_state.player_tag.clone();
    let selected_ids = ui_state.selected_divs.clone();
    let selected_snaps: Vec<Division> = selected_ids
        .iter()
        .filter_map(|id| sim.0.military().divisions.get(id).cloned())
        .collect();
    let all_player_divs: Vec<Division> = sim
        .0
        .military()
        .divisions
        .values()
        .filter(|d| d.owner_tag == tag)
        .cloned()
        .collect();

    egui::Window::new(loc.0.t("army-title"))
        .default_pos(egui::pos2(16.0, 260.0))
        .default_width(340.0)
        .show(ctx, |ui| {
            ui.strong(format!(
                "{} ({})",
                loc.0.t("army-selected"),
                selected_snaps.len()
            ));
            if selected_snaps.is_empty() {
                ui.weak(loc.0.t("army-hint"));
            } else {
                if ui.small_button(loc.0.t("army-cancel-move")).clicked() {
                    sim.0.military_mut().cancel_move(&selected_ids);
                }
                for div in &selected_snaps {
                    let pname = map_state
                        .data
                        .provinces
                        .get((div.province_id - 1) as usize)
                        .map(|p| p.name.as_str())
                        .unwrap_or("?");
                    let sup_str = if div.in_supply {
                        loc.0.t("army-sup-ok")
                    } else {
                        loc.0.t("army-sup-no")
                    };
                    let mut flags = String::new();
                    if div.is_embarked {
                        flags.push_str(&format!(" [{}]", loc.0.t("badge-sea")));
                    }
                    if div.in_combat {
                        flags.push_str(&format!(" [{}]", loc.0.t("badge-bat")));
                    }
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.strong(&div.name);
                            ui.label(format!("@ {pname}{flags}"));
                        });
                        ui.label(format!(
                            "{}: {} | {}: {} | {sup_str}",
                            loc.0.t("army-str"),
                            div.strength.to_num::<i64>(),
                            loc.0.t("army-org"),
                            div.org.to_num::<i64>(),
                        ));
                        if !div.path.is_empty() {
                            let rem_h = (div.move_required_hours - div.move_progress_hours)
                                .max(hoc_sim::SimFixed::ZERO)
                                .to_num::<i64>();
                            ui.weak(format!(
                                "{}: {} ({}h -> {})",
                                loc.0.t("army-moving"),
                                div.path.len(),
                                rem_h,
                                div.path.last().copied().unwrap_or(div.province_id)
                            ));
                        }
                    });
                }
            }

            ui.separator();
            ui.strong(format!(
                "{} ({})",
                loc.0.t("army-all"),
                all_player_divs.len()
            ));
            egui::ScrollArea::vertical()
                .max_height(180.0)
                .show(ui, |ui| {
                    for div in &all_player_divs {
                        let is_sel = ui_state.selected_divs.contains(&div.id);
                        let pname = map_state
                            .data
                            .provinces
                            .get((div.province_id - 1) as usize)
                            .map(|p| p.name.as_str())
                            .unwrap_or("?");
                        let label = format!(
                            "{} — {} ({}/{})",
                            div.name,
                            pname,
                            div.strength.to_num::<i64>(),
                            div.org.to_num::<i64>()
                        );
                        if ui.selectable_label(is_sel, label).clicked() {
                            ui_state.selected_divs = vec![div.id];
                            *focus_pid = Some(div.province_id);
                        }
                    }
                });
        });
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
                let fill = if sat >= 0.60 {
                    palette::ORG_GREEN
                } else if sat >= 0.35 {
                    palette::STR_AMBER
                } else {
                    palette::ALERT_CRIMSON
                };
                theme::copper_progress_bar(
                    ui,
                    sat,
                    fill,
                    &format!("{}%", pop.satisfaction.to_num::<i64>()),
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

    // Factory targets the selected controlled province, falling back to country capital.
    let target_prov = map_state
        .selected
        .filter(|&pid| {
            sim.0.military().controllers.get(&pid).map(String::as_str) == Some(tag.as_str())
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
                let unlocked = sim.0.tech().is_item_unlocked(&tag, &item.id, &cfg);
                ui.horizontal(|ui| {
                    let text = if unlocked {
                        format!(
                            "{} ({} ICd, {}k MP)",
                            loc.0.t(&item.name_key),
                            item.cost_ic_days,
                            item.manpower_thousands
                        )
                    } else {
                        format!("[{}] {}", loc.0.t("tech-locked"), loc.0.t(&item.name_key))
                    };
                    if ui.add_enabled(unlocked, egui::Button::new(text)).clicked() {
                        match sim
                            .0
                            .economy_mut()
                            .enqueue_production(&tag, &item.id, target_prov)
                        {
                            Ok(id) => {
                                ui_state.last_status =
                                    Some(format!("{} #{id}", loc.0.t("status-queued")))
                            }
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
                    theme::copper_progress_bar(
                        ui,
                        frac,
                        palette::COPPER_MID,
                        &format!(
                            "{}/{} ICd",
                            order.progress_ic_days.to_num::<i64>(),
                            order.cost_ic_days.to_num::<i64>()
                        ),
                    );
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
                    Ok(id) => {
                        ui_state.last_status = Some(format!("{} #{id}", loc.0.t("status-trade")))
                    }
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

fn draw_diplomacy_window(
    ctx: &egui::Context,
    sim: &mut SimResource,
    loc: &LocResource,
    ui_state: &mut UiState,
    map_state: &mut MapState,
) {
    let ptag = ui_state.player_tag.clone();
    let wt = sim.0.diplomacy().world_tension;
    let p_ideo = sim.0.diplomacy().ideology(&ptag);
    let p_fac = sim.0.diplomacy().country_faction(&ptag).map(str::to_string);
    struct FactionRow {
        id: String,
        name_key: String,
        vp: u32,
        members: Vec<String>,
        color: [u8; 3],
    }
    let faction_rows: Vec<FactionRow> = sim
        .0
        .diplomacy()
        .factions
        .values()
        .map(|f| FactionRow {
            id: f.id.clone(),
            name_key: f.name_key.clone(),
            vp: sim
                .0
                .diplomacy()
                .faction_victory_points(&f.id, sim.0.military()),
            members: f.members.iter().cloned().collect(),
            color: f.color,
        })
        .collect();
    let log_snap = sim.0.diplomacy().log.clone();

    egui::Window::new(loc.0.t("dip-title"))
        .default_pos(egui::pos2(240.0, 92.0))
        .default_width(380.0)
        .show(ctx, |ui| {
            let wt_col = if wt >= 60 {
                palette::ALERT_CRIMSON
            } else if wt >= 25 {
                palette::STR_AMBER
            } else {
                palette::ORG_GREEN
            };
            theme::copper_progress_bar(
                ui,
                f32::from(wt) / 100.0,
                wt_col,
                &format!("{}: {wt}%", loc.0.t("hud-tension")),
            );
            let ai_status = if sim.0.ai().enabled {
                loc.0.t("hud-ai-on")
            } else {
                loc.0.t("hud-ai-off")
            };
            ui.small(format!(
                "{ai_status} · {}: {}",
                loc.0.t("hud-ai-decisions"),
                sim.0.ai().decisions_made
            ));
            ui.separator();
            ui.strong(format!("{} — {ptag}", loc.0.t("dip-your-status")));
            let fac_label = p_fac
                .as_deref()
                .and_then(|fid| sim.0.diplomacy().factions.get(fid))
                .map(|f| loc.0.t(&f.name_key))
                .unwrap_or_else(|| loc.0.t("dip-none"));
            ui.label(format!(
                "{}: {} | {}: {fac_label}",
                loc.0.t("dip-ideology"),
                loc.0.t(p_ideo.loc_key()),
                loc.0.t("dip-faction"),
            ));
            if p_fac.is_some() && ui.small_button(loc.0.t("dip-leave")).clicked() {
                sim.0.leave_faction(&ptag);
                map_state.dirty_lut = true;
            }

            ui.separator();
            ui.strong(loc.0.t("dip-factions"));
            for row in &faction_rows {
                ui.horizontal(|ui| {
                    let swatch = egui::Color32::from_rgb(row.color[0], row.color[1], row.color[2]);
                    ui.colored_label(
                        swatch,
                        format!("{} ({} VP)", loc.0.t(&row.name_key), row.vp),
                    );
                    if p_fac.as_deref() != Some(row.id.as_str())
                        && ui.small_button(loc.0.t("dip-join")).clicked()
                    {
                        sim.0.join_faction(&ptag, &row.id);
                        map_state.dirty_lut = true;
                    }
                });
                if !row.members.is_empty() {
                    ui.weak(row.members.join(", "));
                }
            }

            ui.separator();
            egui::ComboBox::from_label(loc.0.t("dip-target"))
                .selected_text(&ui_state.dip_target)
                .show_ui(ui, |ui| {
                    for tag in PLAYABLE_TAGS {
                        if tag != ptag {
                            ui.selectable_value(&mut ui_state.dip_target, tag.to_string(), tag);
                        }
                    }
                });
            let target = ui_state.dip_target.clone();
            if target != ptag {
                let at_war = sim.0.military().are_at_war(&ptag, &target);
                let is_ally = sim.0.diplomacy().is_ally(&ptag, &target);
                let has_acc = sim
                    .0
                    .diplomacy()
                    .military_access
                    .contains(&(ptag.clone(), target.clone()));
                ui.horizontal(|ui| {
                    if at_war {
                        if ui.button(loc.0.t("prov-make-peace")).clicked() {
                            sim.0.make_peace_treaty(&ptag, &target);
                            map_state.dirty_lut = true;
                        }
                    } else if !is_ally && ui.button(loc.0.t("prov-declare-war")).clicked() {
                        sim.0.declare_war_with_allies(&ptag, &target);
                        map_state.dirty_lut = true;
                    }
                    if !at_war && !is_ally {
                        let acc_key = if has_acc {
                            "dip-revoke-access"
                        } else {
                            "dip-grant-access"
                        };
                        if ui.button(loc.0.t(acc_key)).clicked() {
                            if has_acc {
                                sim.0.diplomacy_mut().revoke_access(&ptag, &target);
                            } else {
                                sim.0.diplomacy_mut().grant_access(&ptag, &target);
                            }
                            map_state.dirty_lut = true;
                        }
                    }
                });
            }

            ui.separator();
            ui.strong(loc.0.t("dip-log"));
            egui::ScrollArea::vertical()
                .max_height(130.0)
                .show(ui, |ui| {
                    for entry in log_snap.iter().rev() {
                        ui.small(entry);
                    }
                });
        });
}

fn draw_tech_window(
    ctx: &egui::Context,
    sim: &mut SimResource,
    loc: &LocResource,
    ui_state: &mut UiState,
) {
    let tag = ui_state.player_tag.clone();
    let Some(cfg) = sim.0.tech().config.clone() else {
        return;
    };
    let ct_snap = sim
        .0
        .tech()
        .countries
        .get(&tag)
        .cloned()
        .unwrap_or_default();
    let mods = sim.0.tech().modifiers_for(&tag);

    egui::Window::new(loc.0.t("tech-title"))
        .default_pos(egui::pos2(460.0, 92.0))
        .default_width(430.0)
        .show(ctx, |ui| {
            ui.strong(format!(
                "{}: {}/{}",
                loc.0.t("tech-slots"),
                ct_snap.slots.len(),
                cfg.max_slots
            ));
            let mut cancel_tid = None;
            for slot in &ct_snap.slots {
                let frac = (slot.progress_days.to_num::<f32>()
                    / slot.cost_days.to_num::<f32>().max(1.0))
                .clamp(0.0, 1.0);
                let name = cfg
                    .tech(&slot.tech_id)
                    .map(|n| loc.0.t(&n.name_key))
                    .unwrap_or_else(|| slot.tech_id.clone());
                ui.horizontal(|ui| {
                    ui.label(name);
                    if ui.small_button(loc.0.t("tech-cancel")).clicked() {
                        cancel_tid = Some(slot.tech_id.clone());
                    }
                });
                theme::copper_progress_bar(
                    ui,
                    frac,
                    palette::COPPER_BRIGHT,
                    &format!(
                        "{}/{}d",
                        slot.progress_days.to_num::<i64>(),
                        slot.cost_days.to_num::<i64>()
                    ),
                );
            }
            if let Some(tid) = cancel_tid {
                sim.0.tech_mut().cancel_research(&tag, &tid);
            }

            ui.separator();
            ui.label(format!(
                "{}: ATK +{}% | DEF +{}% | SPD +{}% | ORG +{} | IC +{}% | SUP +{}% | MP +{}%",
                loc.0.t("tech-bonuses"),
                mods.attack_bonus_pct,
                mods.defense_bonus_pct,
                mods.speed_bonus_pct,
                mods.org_bonus_flat,
                mods.ic_efficiency_pct,
                mods.supply_output_pct,
                mods.manpower_growth_pct,
            ));

            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(280.0)
                .show(ui, |ui| {
                    for branch in TechBranch::ALL {
                        ui.strong(loc.0.t(branch.loc_key()));
                        for node in cfg.technologies.iter().filter(|t| t.branch == branch) {
                            let done = ct_snap.completed.contains(&node.id);
                            let active = ct_snap.slots.iter().any(|s| s.tech_id == node.id);
                            let can_start = sim.0.tech().can_research(&tag, &node.id).is_ok();
                            let eff_text: Vec<String> = node
                                .effects
                                .iter()
                                .map(|e| match e {
                                    TechEffect::AttackBonusPct(v) => format!("ATK +{v}%"),
                                    TechEffect::DefenseBonusPct(v) => format!("DEF +{v}%"),
                                    TechEffect::SpeedBonusPct(v) => format!("SPD +{v}%"),
                                    TechEffect::OrgBonusFlat(v) => format!("ORG +{v}"),
                                    TechEffect::IcEfficiencyPct(v) => format!("IC +{v}%"),
                                    TechEffect::SupplyOutputPct(v) => format!("SUP +{v}%"),
                                    TechEffect::ManpowerGrowthPct(v) => format!("MP +{v}%"),
                                    TechEffect::UnlockUnit(u) => format!("+{u}"),
                                })
                                .collect();
                            ui.horizontal(|ui| {
                                ui.label(format!(
                                    "{} [{}d] ({})",
                                    loc.0.t(&node.name_key),
                                    node.cost_days,
                                    eff_text.join(", ")
                                ));
                                if done {
                                    ui.colored_label(
                                        egui::Color32::from_rgb(96, 214, 118),
                                        loc.0.t("tech-done"),
                                    );
                                } else if active {
                                    ui.weak("...");
                                } else if ui
                                    .add_enabled(
                                        can_start,
                                        egui::Button::new(loc.0.t("tech-start")),
                                    )
                                    .clicked()
                                    && let Err(e) = sim.0.tech_mut().start_research(&tag, &node.id)
                                {
                                    ui_state.last_status = Some(e.to_string());
                                }
                            });
                        }
                        ui.add_space(4.0);
                    }
                });
        });
}

fn draw_events_window(ctx: &egui::Context, sim: &SimResource, loc: &LocResource) {
    let ev_cfg = sim.0.events().config.clone();
    let history = sim.0.events().history.clone();
    let flags: Vec<String> = sim.0.events().flags.iter().cloned().collect();

    egui::Window::new(loc.0.t("events-title"))
        .default_pos(egui::pos2(660.0, 260.0))
        .default_width(340.0)
        .show(ctx, |ui| {
            if history.is_empty() {
                ui.weak(loc.0.t("events-empty"));
            } else {
                egui::ScrollArea::vertical()
                    .max_height(180.0)
                    .show(ui, |ui| {
                        for (date_str, eid, opt) in history.iter().rev() {
                            let title = ev_cfg
                                .as_ref()
                                .and_then(|c| c.event(eid))
                                .map(|e| loc.0.t(&e.title_key))
                                .unwrap_or_else(|| eid.clone());
                            ui.label(format!("{date_str}: {title} (#{})", opt + 1));
                        }
                    });
            }
            if !flags.is_empty() {
                ui.separator();
                ui.strong(loc.0.t("events-flags"));
                ui.weak(flags.join(", "));
            }
        });
}

fn draw_pending_event_popup(
    ctx: &egui::Context,
    sim: &mut SimResource,
    loc: &LocResource,
    map_state: &mut MapState,
) {
    let Some(ev_id) = sim.0.events().pending_player_events.first().cloned() else {
        return;
    };
    let Some(ev_def) = sim
        .0
        .events()
        .config
        .as_ref()
        .and_then(|c| c.event(&ev_id))
        .cloned()
    else {
        return;
    };

    let mut chosen = None;
    let frame = egui::Frame::NONE
        .fill(palette::PANEL_BG)
        .stroke(egui::Stroke::new(2.0, palette::COPPER_BRIGHT))
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::same(10));
    egui::Window::new(
        egui::RichText::new(loc.0.t(&ev_def.title_key).to_uppercase())
            .strong()
            .color(palette::COPPER_GLOW),
    )
    .frame(frame)
    .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
    .collapsible(false)
    .resizable(false)
    .default_width(400.0)
    .show(ctx, |ui| {
        theme::telegraph_frame().show(ui, |ui| {
            ui.set_min_width(356.0);
            ui.label(
                egui::RichText::new(loc.0.t("ev-dispatch-header"))
                    .color(palette::COPPER_DIM)
                    .size(9.5)
                    .strong(),
            );
            ui.separator();
            ui.label(
                egui::RichText::new(loc.0.t(&ev_def.title_key).to_uppercase())
                    .color(palette::SEPIA_INK)
                    .strong()
                    .size(16.0),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(loc.0.t(&ev_def.desc_key))
                    .color(palette::SEPIA_INK)
                    .size(12.5),
            );
        });
        ui.add_space(8.0);
        for (idx, opt) in ev_def.options.iter().enumerate() {
            let btn = egui::Button::new(
                egui::RichText::new(loc.0.t(&opt.label_key))
                    .color(palette::CREAM_TEXT)
                    .strong(),
            )
            .fill(palette::HEADER_PLATE)
            .stroke(egui::Stroke::new(1.2, palette::COPPER_MID))
            .min_size(egui::vec2(ui.available_width(), 28.0));
            if ui.add(btn).clicked() {
                chosen = Some(idx);
            }
        }
    });

    if let Some(idx) = chosen {
        sim.0.choose_event_option(&ev_id, idx);
        map_state.dirty_lut = true;
    }
}

fn draw_saves_window(
    ctx: &egui::Context,
    sim: &mut SimResource,
    loc: &LocResource,
    ui_state: &mut UiState,
    map_state: Option<&mut MapState>,
) -> bool {
    if ui_state.save_list_dirty {
        crate::refresh_save_list(ui_state);
    }

    let mut action_save: Option<String> = None;
    let mut action_load: Option<std::path::PathBuf> = None;
    let mut action_delete: Option<std::path::PathBuf> = None;
    let mut action_refresh = false;

    egui::Window::new(loc.0.t("saves-title"))
        .default_pos(egui::pos2(420.0, 120.0))
        .default_width(360.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(loc.0.t("saves-slot-label"));
                ui.add(
                    egui::TextEdit::singleline(&mut ui_state.save_slot_name).desired_width(150.0),
                );
                if ui.button(loc.0.t("saves-save")).clicked() {
                    action_save = Some(ui_state.save_slot_name.clone());
                }
            });

            ui.horizontal(|ui| {
                if ui.button(loc.0.t("saves-quicksave")).clicked() {
                    action_save = Some(crate::QUICKSAVE_SLOT.to_string());
                }
                if ui.button(loc.0.t("saves-quickload")).clicked() {
                    let path = hoc_sim::save_path_for_slot(
                        std::path::Path::new(crate::SAVES_DIR),
                        crate::QUICKSAVE_SLOT,
                    );
                    action_load = Some(path);
                }
                if ui.small_button(loc.0.t("saves-refresh")).clicked() {
                    action_refresh = true;
                }
            });

            ui.checkbox(&mut ui_state.autosave_monthly, loc.0.t("saves-autosave"));
            ui.separator();

            if ui_state.save_list.is_empty() {
                ui.weak(loc.0.t("saves-empty"));
            } else {
                let list_snap = ui_state.save_list.clone();
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        for entry in &list_snap {
                            let kb = entry.size_bytes.div_ceil(1024);
                            ui.horizontal(|ui| {
                                ui.label(format!("{}.hoc", entry.slot));
                                ui.weak(format!("{kb} KB"));
                                if ui.small_button(loc.0.t("saves-load")).clicked() {
                                    action_load = Some(entry.path.clone());
                                }
                                if ui.small_button(loc.0.t("saves-delete")).clicked() {
                                    action_delete = Some(entry.path.clone());
                                }
                            });
                        }
                    });
            }
        });

    if let Some(slot) = action_save {
        crate::save_game_to_slot(&sim.0, loc, ui_state, &slot);
    }
    let mut loaded_ok = false;
    if let Some(path) = action_load {
        let existed = path.exists();
        crate::load_game_from_path(&mut sim.0, loc, ui_state, map_state, &path);
        if existed
            && ui_state
                .last_status
                .as_deref()
                .is_some_and(|s| s.starts_with(&loc.0.t("saves-loaded-msg")))
        {
            loaded_ok = true;
        }
    }
    if let Some(path) = action_delete {
        crate::delete_saved_slot(loc, ui_state, &path);
    }
    if action_refresh {
        crate::refresh_save_list(ui_state);
    }
    loaded_ok
}

fn draw_main_menu(
    ctx: &egui::Context,
    screen: &mut AppScreen,
    sim: &mut SimResource,
    loc: &mut LocResource,
    ui_state: &mut UiState,
    map_state: &mut MapState,
) {
    let latest_save = crate::latest_save_file();

    // Language switch pinned top-right.
    egui::Window::new("menu_lang_pill")
        .title_bar(false)
        .frame(theme::copper_panel_frame())
        .anchor(egui::Align2::RIGHT_TOP, egui::vec2(-16.0, 16.0))
        .resizable(false)
        .show(ctx, |ui| {
            if ui.button(loc.0.t("hud-toggle-lang")).clicked() {
                loc.0.toggle_locale();
            }
        });

    let frame = egui::Frame::NONE
        .fill(egui::Color32::from_rgba_unmultiplied(18, 22, 27, 238))
        .stroke(egui::Stroke::new(2.0, palette::COPPER_BRIGHT))
        .corner_radius(egui::CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(34, 28));

    egui::Window::new("hoc_main_menu")
        .title_bar(false)
        .frame(frame)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .resizable(false)
        .show(ctx, |ui| {
            ui.set_min_width(300.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new(loc.0.t("game-title").to_uppercase())
                        .color(palette::COPPER_GLOW)
                        .strong()
                        .size(28.0),
                );
                ui.label(
                    egui::RichText::new(loc.0.t("menu-subtitle"))
                        .color(palette::MUTED_TEXT)
                        .size(12.0),
                );
                ui.add_space(12.0);
                ui.separator();
                ui.add_space(12.0);

                let btn = |ui: &mut egui::Ui, label: String, highlight: bool| -> egui::Response {
                    let fill = if highlight {
                        egui::Color32::from_rgb(92, 58, 34)
                    } else {
                        palette::HEADER_PLATE
                    };
                    let stroke = if highlight {
                        palette::COPPER_GLOW
                    } else {
                        palette::COPPER_MID
                    };
                    ui.add(
                        egui::Button::new(
                            egui::RichText::new(label)
                                .color(palette::CREAM_TEXT)
                                .strong()
                                .size(15.0),
                        )
                        .fill(fill)
                        .stroke(egui::Stroke::new(1.4, stroke))
                        .min_size(egui::vec2(240.0, 36.0)),
                    )
                };

                if btn(ui, loc.0.t("menu-new-game"), true).clicked() {
                    ui_state.show_saves = false;
                    *screen = AppScreen::CountrySelect;
                }
                ui.add_space(6.0);

                let has_save = latest_save.is_some();
                let cont_resp = ui
                    .add_enabled(
                        has_save,
                        egui::Button::new(
                            egui::RichText::new(loc.0.t("menu-continue"))
                                .color(palette::CREAM_TEXT)
                                .strong()
                                .size(14.5),
                        )
                        .fill(palette::HEADER_PLATE)
                        .stroke(egui::Stroke::new(1.2, palette::COPPER_DIM))
                        .min_size(egui::vec2(240.0, 34.0)),
                    )
                    .on_disabled_hover_text(loc.0.t("menu-no-saves"));
                if cont_resp.clicked()
                    && let Some(meta) = latest_save
                {
                    crate::load_game_from_path(
                        &mut sim.0,
                        loc,
                        ui_state,
                        Some(map_state),
                        &meta.path,
                    );
                    *screen = AppScreen::Playing;
                }
                ui.add_space(6.0);

                if btn(ui, loc.0.t("menu-load-game"), false).clicked() {
                    ui_state.show_saves = !ui_state.show_saves;
                    ui_state.save_list_dirty = true;
                }
                if let Some(meta) = crate::latest_save_file() {
                    ui.add_space(6.0);
                    ui.weak(format!("{}.hoc", meta.slot));
                }
            });
        });

    if ui_state.show_saves && draw_saves_window(ctx, sim, loc, ui_state, Some(map_state)) {
        ui_state.show_saves = false;
        *screen = AppScreen::Playing;
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_country_select(
    ctx: &egui::Context,
    screen: &mut AppScreen,
    sim: &SimResource,
    loc: &mut LocResource,
    ui_state: &mut UiState,
    map_state: &MapState,
    launch_tag: &mut Option<String>,
) {
    // Top banner.
    egui::Window::new("cs_header")
        .title_bar(false)
        .frame(theme::copper_panel_frame())
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 12.0))
        .resizable(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(loc.0.t("cs-title").to_uppercase())
                        .color(palette::COPPER_GLOW)
                        .strong()
                        .size(16.0),
                );
                ui.separator();
                ui.weak(loc.0.t("cs-click-hint"));
                if ui.small_button(loc.0.t("hud-toggle-lang")).clicked() {
                    loc.0.toggle_locale();
                }
            });
        });

    // Bottom quick-pick bar for major powers & China.
    egui::Window::new("cs_quick_pick")
        .title_bar(false)
        .frame(theme::copper_panel_frame())
        .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -14.0))
        .resizable(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.strong(loc.0.t("cs-quick-pick"));
                ui.separator();
                for tag in QUICK_SELECT_TAGS {
                    let selected = ui_state.country_select_tag == tag;
                    if ui.selectable_label(selected, tag).clicked() {
                        ui_state.country_select_tag = tag.to_string();
                    }
                }
            });
        });

    // Right dossier card for the currently picked nation.
    let tag = ui_state.country_select_tag.clone();
    let meta = map_state.data.countries.iter().find(|c| c.tag == tag);
    let cname = meta.map(|c| c.name.as_str()).unwrap_or(tag.as_str());
    let swatch = meta
        .map(|c| egui::Color32::from_rgb(c.color[0], c.color[1], c.color[2]))
        .unwrap_or(palette::COPPER_MID);
    let ideo = sim.0.diplomacy().ideology(&tag);
    let fac_name = sim
        .0
        .diplomacy()
        .country_faction(&tag)
        .and_then(|fid| sim.0.diplomacy().factions.get(fid))
        .map(|f| loc.0.t(&f.name_key))
        .unwrap_or_else(|| loc.0.t("dip-none"));
    let base_ic = sim
        .0
        .economy()
        .countries
        .get(&tag)
        .map(|c| c.base_ic.to_num::<i64>())
        .unwrap_or(0);
    let div_cnt = sim.0.military().divisions_for_country(&tag);
    let prov_cnt = sim
        .0
        .military()
        .controllers
        .values()
        .filter(|c| c.as_str() == tag.as_str())
        .count();
    let gens: Vec<_> = sim
        .0
        .command()
        .generals
        .values()
        .filter(|g| g.country_tag == tag)
        .collect();

    egui::Window::new("cs_dossier")
        .title_bar(false)
        .frame(theme::copper_panel_frame())
        .anchor(egui::Align2::RIGHT_CENTER, egui::vec2(-16.0, 0.0))
        .resizable(false)
        .show(ctx, |ui| {
            ui.set_min_width(250.0);
            ui.horizontal(|ui| {
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(14.0, 26.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 2.0, swatch);
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new(cname)
                            .color(palette::COPPER_GLOW)
                            .strong()
                            .size(16.0),
                    );
                    ui.weak(format!("{tag} · {prov_cnt} prov"));
                });
            });
            ui.separator();
            ui.label(format!(
                "{}: {}",
                loc.0.t("dip-ideology"),
                loc.0.t(ideo.loc_key())
            ));
            ui.label(format!("{}: {fac_name}", loc.0.t("dip-faction")));
            ui.label(format!(
                "{}: {base_ic}  |  {}: {div_cnt}",
                loc.0.t("hud-ic"),
                loc.0.t("hud-divs")
            ));

            if !gens.is_empty() {
                ui.separator();
                ui.strong(loc.0.t("cs-generals"));
                for g in gens.iter().take(4) {
                    ui.small(format!(
                        "{} ({}/{}/{})",
                        g.name, g.attack, g.defense, g.logistics
                    ));
                }
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button(loc.0.t("cs-back")).clicked() {
                    *screen = AppScreen::MainMenu;
                }
                let start_btn = egui::Button::new(
                    egui::RichText::new(loc.0.t("cs-start"))
                        .color(palette::CREAM_TEXT)
                        .strong(),
                )
                .fill(egui::Color32::from_rgb(92, 58, 34))
                .stroke(egui::Stroke::new(1.4, palette::COPPER_GLOW));
                if ui.add(start_btn).clicked() {
                    *launch_tag = Some(tag.clone());
                }
            });
        });
}

fn draw_drag_box_marquee(painter: &egui::Painter, map_state: &MapState) {
    let (Some(a), Some(b)) = (map_state.drag_box_start, map_state.drag_box_current) else {
        return;
    };
    if a.distance(b) <= 8.0 {
        return;
    }
    let rect = egui::Rect::from_two_pos(egui::pos2(a.x, a.y), egui::pos2(b.x, b.y));
    painter.rect_filled(
        rect,
        1.0,
        egui::Color32::from_rgba_unmultiplied(232, 178, 118, 34),
    );
    painter.rect_stroke(
        rect,
        1.0,
        egui::Stroke::new(1.4, palette::GOLD_SELECT),
        egui::StrokeKind::Inside,
    );
}

/// Renders player army frontlines (colored ribbons) and offensive plan arrows with planning `%`.
fn draw_command_overlay(
    painter: &egui::Painter,
    camera: &Camera,
    cam_gtf: &GlobalTransform,
    map_state: &MapState,
    sim: &SimResource,
    ui_state: &UiState,
) {
    let ref_x = cam_gtf.translation().x;
    let to_screen = |pid: u32| -> Option<egui::Pos2> {
        let prov = map_state.data.provinces.get((pid - 1) as usize)?;
        let world = map_state.centroid_to_world(prov.centroid, ref_x);
        let vp = camera.world_to_viewport(cam_gtf, world.extend(0.0)).ok()?;
        Some(egui::pos2(vp.x, vp.y))
    };
    let screen_rect = painter.clip_rect().expand(80.0);

    for army in sim.0.command().armies.values() {
        if army.owner_tag != ui_state.player_tag {
            continue;
        }
        let is_selected = ui_state.selected_army_id == Some(army.id);
        let col = egui::Color32::from_rgb(army.color[0], army.color[1], army.color[2]);
        let ribbon_alpha = if is_selected { 215 } else { 130 };
        let ribbon_col = egui::Color32::from_rgba_unmultiplied(
            army.color[0],
            army.color[1],
            army.color[2],
            ribbon_alpha,
        );

        // Draw subtle army frontline markers on every border province assigned to this army.
        if !army.frontline_provinces.is_empty() {
            let mut sum_x = 0.0f32;
            let mut sum_y = 0.0f32;
            let mut cnt = 0usize;
            for &pid in &army.frontline_provinces {
                if let Some(pt) = to_screen(pid) {
                    if screen_rect.contains(pt) {
                        painter.circle_stroke(
                            pt,
                            if is_selected { 11.0 } else { 8.0 },
                            egui::Stroke::new(if is_selected { 2.6 } else { 1.6 }, ribbon_col),
                        );
                    }
                    sum_x += pt.x;
                    sum_y += pt.y;
                    cnt += 1;
                }
            }
            // Offensive battle plan arrow from frontline center to target province.
            if let Some(goal_pid) = army.offensive_goal
                && cnt > 0
                && let Some(goal_pt) = to_screen(goal_pid)
            {
                let origin = egui::pos2(sum_x / cnt as f32, sum_y / cnt as f32);
                if origin.distance(goal_pt) > 12.0 && origin.distance(goal_pt) < 1200.0 {
                    let width = if army.plan_active { 4.2 } else { 2.8 };
                    let arrow_col = if army.plan_active {
                        palette::GOLD_SELECT
                    } else {
                        col
                    };
                    draw_dashed_line(
                        painter,
                        origin,
                        goal_pt,
                        10.0,
                        6.0,
                        egui::Stroke::new(width, arrow_col),
                    );
                    draw_arrowhead(painter, origin, goal_pt, 12.0, arrow_col);
                    let mid =
                        egui::pos2((origin.x + goal_pt.x) * 0.5, (origin.y + goal_pt.y) * 0.5);
                    let tag_rect = egui::Rect::from_center_size(mid, egui::vec2(38.0, 15.0));
                    painter.rect_filled(tag_rect, 2.0, palette::PANEL_BG_DARK);
                    painter.rect_stroke(
                        tag_rect,
                        2.0,
                        egui::Stroke::new(1.0, arrow_col),
                        egui::StrokeKind::Inside,
                    );
                    painter.text(
                        mid,
                        egui::Align2::CENTER_CENTER,
                        format!("+{}%", army.planning_bonus),
                        egui::FontId::monospace(9.0),
                        palette::CREAM_TEXT,
                    );
                }
            }
        }
    }
}

/// Bottom-center horizontal card bar for armies, generals, hotkeys, frontlines, and battle plans.
fn draw_army_bar(
    ctx: &egui::Context,
    sim: &mut SimResource,
    loc: &LocResource,
    ui_state: &mut UiState,
) {
    let ptag = ui_state.player_tag.clone();
    let armies: Vec<_> = sim
        .0
        .command()
        .armies
        .values()
        .filter(|a| a.owner_tag == ptag)
        .cloned()
        .collect();

    let mut create_from_sel = false;
    let mut select_army: Option<u64> = None;
    let mut toggle_plan: Option<u64> = None;
    let mut cycle_agg: Option<u64> = None;
    let mut delete_army: Option<u64> = None;
    let mut open_gen_picker: Option<u64> = None;
    let mut pick_front: Option<u64> = None;
    let mut pick_goal: Option<u64> = None;

    egui::Window::new("army_bar")
        .title_bar(false)
        .frame(theme::copper_panel_frame())
        .anchor(egui::Align2::CENTER_BOTTOM, egui::vec2(0.0, -10.0))
        .resizable(false)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                for army in &armies {
                    let is_sel = ui_state.selected_army_id == Some(army.id);
                    let border = if is_sel {
                        palette::GOLD_SELECT
                    } else {
                        palette::COPPER_DIM
                    };
                    let card_frame = egui::Frame::NONE
                        .fill(palette::CARD_BG)
                        .stroke(egui::Stroke::new(if is_sel { 1.8 } else { 1.0 }, border))
                        .corner_radius(egui::CornerRadius::same(3))
                        .inner_margin(egui::Margin::symmetric(6, 4));
                    card_frame.show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_min_width(118.0);
                            ui.horizontal(|ui| {
                                let (swatch_rect, _) = ui.allocate_exact_size(
                                    egui::vec2(5.0, 14.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect_filled(
                                    swatch_rect,
                                    1.0,
                                    egui::Color32::from_rgb(
                                        army.color[0],
                                        army.color[1],
                                        army.color[2],
                                    ),
                                );
                                let slot_prefix = army
                                    .group_slot
                                    .map(|s| format!("[{s}] "))
                                    .unwrap_or_default();
                                if ui
                                    .selectable_label(
                                        is_sel,
                                        format!(
                                            "{slot_prefix}{}/{}",
                                            army.division_ids.len(),
                                            MAX_ARMY_DIVISIONS
                                        ),
                                    )
                                    .on_hover_text(&army.name)
                                    .clicked()
                                {
                                    select_army = Some(army.id);
                                }
                                if ui.small_button("x").clicked() {
                                    delete_army = Some(army.id);
                                }
                            });

                            let gen_label = army
                                .general_id
                                .as_deref()
                                .and_then(|gid| sim.0.command().generals.get(gid))
                                .map(|g| {
                                    let last = g.name.split_whitespace().last().unwrap_or(&g.name);
                                    format!("{last} {}/{}/{}", g.attack, g.defense, g.logistics)
                                })
                                .unwrap_or_else(|| loc.0.t("army-no-general"));
                            if ui.small_button(gen_label).clicked() {
                                open_gen_picker = Some(army.id);
                            }

                            let plan_frac =
                                f32::from(army.planning_bonus) / f32::from(MAX_PLANNING_BONUS);
                            theme::copper_progress_bar(
                                ui,
                                plan_frac,
                                if army.plan_active {
                                    palette::GOLD_SELECT
                                } else {
                                    palette::COPPER_MID
                                },
                                &format!(
                                    "{}: +{}%",
                                    loc.0.t("army-plan-bonus"),
                                    army.planning_bonus
                                ),
                            );

                            ui.horizontal(|ui| {
                                let front_on = army.frontline_enemy_tag.is_some();
                                if ui
                                    .selectable_label(
                                        front_on
                                            || ui_state.order_mode
                                                == MapOrderMode::PickFrontline(army.id),
                                        loc.0.t("army-front"),
                                    )
                                    .clicked()
                                {
                                    pick_front = Some(army.id);
                                }
                                let goal_on = army.offensive_goal.is_some();
                                if ui
                                    .selectable_label(
                                        goal_on
                                            || ui_state.order_mode
                                                == MapOrderMode::PickGoal(army.id),
                                        loc.0.t("army-goal"),
                                    )
                                    .clicked()
                                {
                                    pick_goal = Some(army.id);
                                }
                                let exec_lbl = if army.plan_active { "||" } else { ">" };
                                let can_exec = front_on && goal_on;
                                if ui
                                    .add_enabled(can_exec, egui::Button::new(exec_lbl).small())
                                    .clicked()
                                {
                                    toggle_plan = Some(army.id);
                                }
                                if ui
                                    .small_button(army.aggression.short_label())
                                    .on_hover_text(loc.0.t(army.aggression.loc_key()))
                                    .clicked()
                                {
                                    cycle_agg = Some(army.id);
                                }
                            });
                        });
                    });
                }

                let add_resp = ui
                    .add_enabled(
                        !ui_state.selected_divs.is_empty(),
                        egui::Button::new(loc.0.t("army-new")).small(),
                    )
                    .on_hover_text(loc.0.t("army-bar-hint"));
                if add_resp.clicked() {
                    create_from_sel = true;
                }
            });
        });

    if create_from_sel {
        let div_ids = ui_state.selected_divs.clone();
        let aid = sim.0.command_mut().create_army(&ptag, &div_ids, None);
        ui_state.selected_army_id = Some(aid);
    }
    if let Some(aid) = select_army {
        ui_state.selected_army_id = Some(aid);
        if let Some(army) = sim.0.command().armies.get(&aid) {
            ui_state.selected_divs = army.division_ids.iter().copied().collect();
        }
    }
    if let Some(aid) = pick_front {
        ui_state.order_mode = if ui_state.order_mode == MapOrderMode::PickFrontline(aid) {
            MapOrderMode::Normal
        } else {
            MapOrderMode::PickFrontline(aid)
        };
    }
    if let Some(aid) = pick_goal {
        ui_state.order_mode = if ui_state.order_mode == MapOrderMode::PickGoal(aid) {
            MapOrderMode::Normal
        } else {
            MapOrderMode::PickGoal(aid)
        };
    }
    if let Some(aid) = toggle_plan
        && let Some(army) = sim.0.command_mut().armies.get_mut(&aid)
    {
        army.plan_active = !army.plan_active;
    }
    if let Some(aid) = cycle_agg
        && let Some(army) = sim.0.command_mut().armies.get_mut(&aid)
    {
        army.aggression = army.aggression.next();
    }
    if let Some(aid) = delete_army {
        sim.0.command_mut().delete_army(aid);
        if ui_state.selected_army_id == Some(aid) {
            ui_state.selected_army_id = None;
        }
        if ui_state.general_picker_army == Some(aid) {
            ui_state.general_picker_army = None;
        }
    }
    if let Some(aid) = open_gen_picker {
        ui_state.general_picker_army = if ui_state.general_picker_army == Some(aid) {
            None
        } else {
            Some(aid)
        };
    }
}

fn draw_general_picker(
    ctx: &egui::Context,
    sim: &mut SimResource,
    loc: &LocResource,
    ui_state: &mut UiState,
    army_id: u64,
) {
    let Some(army_snap) = sim.0.command().armies.get(&army_id).cloned() else {
        ui_state.general_picker_army = None;
        return;
    };
    let gens: Vec<_> = sim
        .0
        .command()
        .generals
        .values()
        .filter(|g| g.country_tag == army_snap.owner_tag)
        .cloned()
        .collect();

    let mut chosen: Option<Option<String>> = None;
    let mut close = false;
    egui::Window::new(format!(
        "{} — {}",
        loc.0.t("gen-picker-title"),
        army_snap.name
    ))
    .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
    .collapsible(false)
    .default_width(360.0)
    .show(ctx, |ui| {
        if army_snap.general_id.is_some() && ui.button(loc.0.t("gen-unassign")).clicked() {
            chosen = Some(None);
        }
        ui.separator();
        egui::ScrollArea::vertical()
            .max_height(260.0)
            .show(ui, |ui| {
                for g in &gens {
                    let trait_names: Vec<String> =
                        g.traits.iter().map(|t| loc.0.t(t.loc_key())).collect();
                    let active = army_snap.general_id.as_deref() == Some(g.id.as_str());
                    let in_other = g.assigned_army_id.is_some() && !active;
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            let (r, _) = ui
                                .allocate_exact_size(egui::vec2(16.0, 22.0), egui::Sense::hover());
                            ui.painter().rect_filled(
                                r,
                                2.0,
                                egui::Color32::from_rgb(
                                    g.portrait_color[0],
                                    g.portrait_color[1],
                                    g.portrait_color[2],
                                ),
                            );
                            ui.vertical(|ui| {
                                ui.strong(format!(
                                    "{} ({} {})",
                                    g.name,
                                    loc.0.t("gen-lvl"),
                                    g.level
                                ));
                                ui.small(format!(
                                    "{}:{}  {}:{}  {}:{}  |  {}: {}/{}",
                                    loc.0.t("gen-atk"),
                                    g.attack,
                                    loc.0.t("gen-def"),
                                    g.defense,
                                    loc.0.t("gen-log"),
                                    g.logistics,
                                    loc.0.t("gen-xp"),
                                    g.xp,
                                    u32::from(g.level.max(1)) * 100
                                ));
                                if !trait_names.is_empty() {
                                    ui.weak(trait_names.join(", "));
                                }
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let lbl = if active {
                                        loc.0.t("gen-in-use")
                                    } else if in_other {
                                        loc.0.t("dip-join")
                                    } else {
                                        loc.0.t("prov-select-divs")
                                    };
                                    if ui.selectable_label(active, lbl).clicked() {
                                        chosen = Some(Some(g.id.clone()));
                                    }
                                },
                            );
                        });
                    });
                }
            });
        ui.separator();
        if ui.button(loc.0.t("cs-back")).clicked() {
            close = true;
        }
    });

    if let Some(sel) = chosen {
        sim.0.command_mut().assign_general(army_id, sel.as_deref());
        close = true;
    }
    if close {
        ui_state.general_picker_army = None;
    }
}

fn cycle_battalion(
    cur: Option<hoc_data::templates::BattalionKind>,
) -> Option<hoc_data::templates::BattalionKind> {
    use hoc_data::templates::BattalionKind;
    match cur {
        None => Some(BattalionKind::Infantry),
        Some(BattalionKind::Infantry) => Some(BattalionKind::Motorized),
        Some(BattalionKind::Motorized) => Some(BattalionKind::Mechanized),
        Some(BattalionKind::Mechanized) => Some(BattalionKind::LightArmor),
        Some(BattalionKind::LightArmor) => Some(BattalionKind::MediumArmor),
        Some(BattalionKind::MediumArmor) => Some(BattalionKind::HeavyArmor),
        Some(BattalionKind::HeavyArmor) => None,
    }
}

fn cycle_support(
    cur: Option<hoc_data::templates::SupportKind>,
) -> Option<hoc_data::templates::SupportKind> {
    use hoc_data::templates::SupportKind;
    match cur {
        None => Some(SupportKind::Artillery),
        Some(SupportKind::Artillery) => Some(SupportKind::AntiTank),
        Some(SupportKind::AntiTank) => Some(SupportKind::Engineers),
        Some(SupportKind::Engineers) => Some(SupportKind::Recon),
        Some(SupportKind::Recon) => Some(SupportKind::Logistics),
        Some(SupportKind::Logistics) => None,
    }
}

fn draw_template_designer_window(
    ctx: &egui::Context,
    sim: &mut SimResource,
    loc: &LocResource,
    ui_state: &mut UiState,
) {
    let ptag = ui_state.player_tag.clone();
    let xp = sim.0.templates().xp_for(&ptag);
    let tmpl_list = sim
        .0
        .templates()
        .templates
        .get(&ptag)
        .cloned()
        .unwrap_or_default();
    if tmpl_list.is_empty() {
        return;
    }
    if !tmpl_list
        .iter()
        .any(|t| t.id == ui_state.designer_template_id)
    {
        ui_state.designer_template_id = tmpl_list[0].id.clone();
    }
    let active_tmpl = tmpl_list
        .iter()
        .find(|t| t.id == ui_state.designer_template_id)
        .cloned()
        .unwrap_or_else(|| tmpl_list[0].clone());
    let stats = sim.0.templates().compute_stats(&active_tmpl);

    let mut bat_edit: Option<(usize, Option<hoc_data::templates::BattalionKind>)> = None;
    let mut sup_edit: Option<(usize, Option<hoc_data::templates::SupportKind>)> = None;
    let mut create_new: Option<String> = None;

    egui::Window::new(loc.0.t("designer-title"))
        .default_pos(egui::pos2(360.0, 96.0))
        .default_width(390.0)
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(
                    palette::COPPER_GLOW,
                    format!("{}: {xp}", loc.0.t("designer-xp")),
                );
                ui.separator();
                egui::ComboBox::from_id_salt("designer_tmpl_combo")
                    .selected_text(&active_tmpl.name)
                    .show_ui(ui, |ui| {
                        for t in &tmpl_list {
                            ui.selectable_value(
                                &mut ui_state.designer_template_id,
                                t.id.clone(),
                                &t.name,
                            );
                        }
                    });
            });
            ui.horizontal(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut ui_state.designer_new_name)
                        .desired_width(140.0),
                );
                if ui.button(loc.0.t("designer-new")).clicked() {
                    create_new = Some(ui_state.designer_new_name.trim().to_string());
                }
            });
            ui.separator();

            ui.strong(loc.0.t("designer-battalions"));
            egui::Grid::new("designer_3x3_grid")
                .spacing(egui::vec2(6.0, 6.0))
                .show(ui, |ui| {
                    for row in 0..3 {
                        for col in 0..3 {
                            let idx = row * 3 + col;
                            let cur = active_tmpl.battalions[idx];
                            let lbl = cur
                                .map(|b| format!("{} ({})", loc.0.t(b.loc_key()), b.short_code()))
                                .unwrap_or_else(|| loc.0.t("designer-empty-slot"));
                            let btn = egui::Button::new(lbl).min_size(egui::vec2(106.0, 28.0));
                            if ui.add(btn).clicked() {
                                bat_edit = Some((idx, cycle_battalion(cur)));
                            }
                        }
                        ui.end_row();
                    }
                });

            ui.add_space(6.0);
            ui.strong(loc.0.t("designer-support"));
            ui.horizontal(|ui| {
                for (slot, &cur) in active_tmpl.support.iter().enumerate() {
                    let lbl = cur
                        .map(|s| format!("{} ({})", loc.0.t(s.loc_key()), s.short_code()))
                        .unwrap_or_else(|| loc.0.t("designer-empty-slot"));
                    let btn = egui::Button::new(lbl).min_size(egui::vec2(106.0, 26.0));
                    if ui.add(btn).clicked() {
                        sup_edit = Some((slot, cycle_support(cur)));
                    }
                }
            });

            ui.separator();
            ui.label(format!(
                "{}: {}  |  {}: {}  |  {}: {}  |  {}: {}%",
                loc.0.t("designer-soft"),
                stats.soft_attack,
                loc.0.t("designer-hard"),
                stats.hard_attack,
                loc.0.t("designer-def"),
                stats.defense,
                loc.0.t("designer-armor"),
                stats.armor_weight_pct
            ));
            ui.label(format!(
                "{}: {} kph  |  {}: {}  |  {}: {} ICd  |  {}: {}k",
                loc.0.t("designer-spd"),
                stats.speed_kph,
                loc.0.t("army-org"),
                stats.max_org,
                loc.0.t("designer-cost"),
                stats.cost_ic_days,
                loc.0.t("hud-mp"),
                stats.manpower_k
            ));
        });

    if let Some((slot, kind)) = bat_edit {
        match sim
            .0
            .templates_mut()
            .set_battalion(&ptag, &ui_state.designer_template_id, slot, kind)
        {
            Ok(()) => {}
            Err(e) => ui_state.last_status = Some(e.to_string()),
        }
    }
    if let Some((slot, kind)) = sup_edit {
        match sim
            .0
            .templates_mut()
            .set_support(&ptag, &ui_state.designer_template_id, slot, kind)
        {
            Ok(()) => {}
            Err(e) => ui_state.last_status = Some(e.to_string()),
        }
    }
    if let Some(name) = create_new
        && !name.is_empty()
    {
        match sim.0.templates_mut().create_custom_template(&ptag, name) {
            Ok(id) => ui_state.designer_template_id = id,
            Err(e) => ui_state.last_status = Some(e.to_string()),
        }
    }
}

fn draw_decisions_window(
    ctx: &egui::Context,
    sim: &mut SimResource,
    loc: &LocResource,
    ui_state: &mut UiState,
    sfx: &mut SfxQueue,
) {
    let ptag = ui_state.player_tag.clone();
    let date = sim.0.clock().date;
    let day = sim.0.economy().days_simulated;
    let visible = sim.0.decisions().visible_for(&ptag);
    let mut enact_id: Option<String> = None;

    egui::Window::new(loc.0.t("dec-title"))
        .default_width(390.0)
        .default_height(420.0)
        .frame(theme::copper_panel_frame())
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                for dec in &visible {
                    let key = (ptag.clone(), dec.id.clone());
                    let taken = !dec.repeatable && sim.0.decisions().taken_once.contains(&key);
                    let cd = sim.0.decisions().cooldown_remaining(&ptag, &dec.id, day);
                    let ready = sim.0.decisions().can_enact(
                        &ptag,
                        &dec.id,
                        date,
                        day,
                        sim.0.events(),
                        sim.0.diplomacy(),
                        sim.0.military(),
                        sim.0.economy(),
                        sim.0.tech(),
                    );
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.colored_label(palette::COPPER_GLOW, loc.0.t(&dec.name_key));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if taken {
                                        ui.colored_label(palette::MUTED_TEXT, loc.0.t("dec-taken"));
                                    } else if cd > 0 {
                                        ui.colored_label(
                                            palette::STR_AMBER,
                                            format!("{}: {cd}d", loc.0.t("dec-cooldown")),
                                        );
                                    } else if ui
                                        .add_enabled(ready, egui::Button::new(loc.0.t("dec-enact")))
                                        .clicked()
                                    {
                                        enact_id = Some(dec.id.clone());
                                    }
                                },
                            );
                        });
                        ui.small(
                            egui::RichText::new(loc.0.t(&dec.desc_key)).color(palette::CREAM_TEXT),
                        );
                        if dec.cost_supplies > 0 || dec.cost_oil > 0 {
                            let mut parts = Vec::new();
                            if dec.cost_supplies > 0 {
                                parts.push(format!(
                                    "{}: {}",
                                    loc.0.t("dec-cost-sup"),
                                    dec.cost_supplies
                                ));
                            }
                            if dec.cost_oil > 0 {
                                parts.push(format!(
                                    "{}: {}",
                                    loc.0.t("dec-cost-oil"),
                                    dec.cost_oil
                                ));
                            }
                            ui.small(
                                egui::RichText::new(parts.join("  |  ")).color(palette::MUTED_TEXT),
                            );
                        }
                    });
                }
            });
        });

    if let Some(id) = enact_id
        && sim.0.enact_decision(&ptag, &id)
    {
        sfx.play(UiSfx::CopperClick);
        ui_state.last_status = Some(format!("{}: {id}", loc.0.t("dec-title")));
    }
}

fn draw_summary_window(
    ctx: &egui::Context,
    sim: &mut SimResource,
    loc: &LocResource,
    ui_state: &mut UiState,
    screen: &mut AppScreen,
    sfx: &mut SfxQueue,
) {
    let stats = sim.0.stats().clone();
    let mil = sim.0.military();
    let dip = sim.0.diplomacy();

    let mut close = false;
    let mut to_menu = false;

    egui::Window::new(loc.0.t("sum-title"))
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .default_width(500.0)
        .collapsible(false)
        .frame(theme::copper_panel_frame())
        .show(ctx, |ui| {
            if let Some(winner) = &stats.winner_faction {
                let f_name = dip
                    .factions
                    .get(winner)
                    .map(|f| loc.0.t(&f.name_key))
                    .unwrap_or_else(|| winner.clone());
                ui.colored_label(
                    palette::GOLD_SELECT,
                    egui::RichText::new(format!("{}: {f_name}", loc.0.t("sum-winner")))
                        .strong()
                        .size(16.0),
                );
                let reason_key = if stats.endgame_reason.as_deref() == Some("time_limit") {
                    "sum-reason-timeout"
                } else {
                    "sum-reason-victory"
                };
                ui.label(loc.0.t(reason_key));
            } else {
                ui.colored_label(palette::COPPER_GLOW, loc.0.t("sum-ongoing"));
            }

            ui.separator();
            ui.colored_label(palette::COPPER_BRIGHT, loc.0.t("sum-factions"));
            for f in dip.factions.values() {
                let vp = dip.faction_victory_points(&f.id, mil);
                ui.label(format!(
                    "{}: {vp} {}  ({})",
                    loc.0.t(&f.name_key),
                    loc.0.t("sum-vp"),
                    f.members.len()
                ));
            }

            ui.separator();
            ui.colored_label(palette::COPPER_BRIGHT, loc.0.t("sum-nations"));
            let mut tags: Vec<String> = stats
                .peak_ic
                .keys()
                .chain(stats.battles_fought.keys())
                .chain(stats.provinces_captured.keys())
                .cloned()
                .collect();
            tags.sort();
            tags.dedup();
            tags.sort_by_key(|t| {
                std::cmp::Reverse((
                    stats.provinces_captured.get(t).copied().unwrap_or(0),
                    stats.peak_ic.get(t).copied().unwrap_or(0),
                    stats.battles_fought.get(t).copied().unwrap_or(0),
                ))
            });

            egui::Grid::new("summary_nations_grid")
                .striped(true)
                .spacing([12.0, 4.0])
                .show(ui, |ui| {
                    ui.strong("TAG");
                    ui.strong(loc.0.t("sum-peak-ic"));
                    ui.strong(loc.0.t("sum-battles"));
                    ui.strong(loc.0.t("sum-captured"));
                    ui.strong(loc.0.t("sum-losses"));
                    ui.strong(loc.0.t("sum-destroyed"));
                    ui.end_row();

                    for t in tags.iter().take(10) {
                        ui.label(t);
                        ui.label(stats.peak_ic.get(t).copied().unwrap_or(0).to_string());
                        ui.label(
                            stats
                                .battles_fought
                                .get(t)
                                .copied()
                                .unwrap_or(0)
                                .to_string(),
                        );
                        ui.label(
                            stats
                                .provinces_captured
                                .get(t)
                                .copied()
                                .unwrap_or(0)
                                .to_string(),
                        );
                        ui.label(
                            stats
                                .divisions_lost
                                .get(t)
                                .copied()
                                .unwrap_or(0)
                                .to_string(),
                        );
                        ui.label(
                            stats
                                .divisions_destroyed
                                .get(t)
                                .copied()
                                .unwrap_or(0)
                                .to_string(),
                        );
                        ui.end_row();
                    }
                });

            ui.separator();
            ui.horizontal(|ui| {
                if ui.button(loc.0.t("sum-continue")).clicked() {
                    sfx.play(UiSfx::CopperClick);
                    close = true;
                }
                if ui.button(loc.0.t("sum-menu")).clicked() {
                    sfx.play(UiSfx::CopperClick);
                    to_menu = true;
                }
            });
        });

    if close {
        ui_state.show_summary = false;
        sim.0.stats_mut().endgame_acknowledged = true;
    }
    if to_menu {
        ui_state.show_summary = false;
        sim.0.stats_mut().endgame_acknowledged = true;
        sim.0.clock_mut().paused = true;
        *screen = AppScreen::MainMenu;
    }
}

fn draw_air_window(
    ctx: &egui::Context,
    sim: &mut SimResource,
    loc: &LocResource,
    ui_state: &mut UiState,
    map_state: &MapState,
    sfx: &mut SfxQueue,
) {
    let ptag = ui_state.player_tag.clone();
    let selected_pid = map_state.selected;
    let wings: Vec<_> = sim
        .0
        .air()
        .wings
        .values()
        .filter(|w| w.owner_tag == ptag)
        .cloned()
        .collect();
    let total_hits = sim.0.air().total_bombing_hits;
    let total_lost = sim.0.air().total_wings_lost;

    let mut cycle_mission: Option<(u64, hoc_sim::AirMission)> = None;
    let mut assign_target: Option<(u64, u32)> = None;
    let mut queue_item: Option<&'static str> = None;

    egui::Window::new(loc.0.t("air-title"))
        .default_width(430.0)
        .default_height(380.0)
        .frame(theme::copper_panel_frame())
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(
                    palette::COPPER_GLOW,
                    format!("{}: {}", loc.0.t("air-wings"), wings.len()),
                );
                ui.separator();
                ui.small(format!("{}: {total_hits}", loc.0.t("air-hits")));
                ui.small(format!("{}: {total_lost}", loc.0.t("air-lost")));
            });
            ui.horizontal(|ui| {
                for kind in hoc_data::air::AirWingKind::ALL {
                    if ui
                        .small_button(format!("+{}", loc.0.t(kind.loc_key())))
                        .clicked()
                    {
                        queue_item = Some(kind.production_item_id());
                    }
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                if wings.is_empty() {
                    ui.colored_label(palette::MUTED_TEXT, loc.0.t("air-empty"));
                }
                for w in &wings {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.colored_label(
                                palette::COPPER_BRIGHT,
                                format!("{} ({})", w.name, loc.0.t(w.kind.loc_key())),
                            );
                            ui.small(format!(
                                "{} {}  {} {}",
                                loc.0.t("army-str"),
                                w.strength.to_num::<i32>(),
                                loc.0.t("army-org"),
                                w.org.to_num::<i32>()
                            ));
                        });
                        ui.horizontal(|ui| {
                            if ui.small_button(loc.0.t(w.mission.loc_key())).clicked() {
                                cycle_mission = Some((w.id, w.mission.next()));
                            }
                            ui.small(format!("{}: #{}", loc.0.t("air-target"), w.target_province));
                            if let Some(pid) = selected_pid
                                && ui.small_button(loc.0.t("air-assign-here")).clicked()
                            {
                                assign_target = Some((w.id, pid));
                            }
                        });
                    });
                }
            });
        });

    if let Some((id, next_mis)) = cycle_mission {
        sim.0.air_mut().set_mission(id, next_mis, None);
        sfx.play(UiSfx::CopperClick);
    }
    if let Some((id, pid)) = assign_target {
        if let Some(w) = sim.0.air_mut().wings.get_mut(&id) {
            w.target_province = pid;
        }
        sfx.play(UiSfx::CopperClick);
    }
    if let Some(item_id) = queue_item {
        match sim
            .0
            .economy_mut()
            .enqueue_production(&ptag, item_id, selected_pid)
        {
            Ok(id) => {
                sfx.play(UiSfx::CopperClick);
                ui_state.last_status = Some(format!("{} #{id}", loc.0.t("status-queued")));
            }
            Err(e) => ui_state.last_status = Some(e.to_string()),
        }
    }
}

fn draw_navy_window(
    ctx: &egui::Context,
    sim: &mut SimResource,
    loc: &LocResource,
    ui_state: &mut UiState,
    map_state: &MapState,
    sfx: &mut SfxQueue,
) {
    let ptag = ui_state.player_tag.clone();
    let selected_sea = map_state.selected.filter(|&pid| {
        map_state
            .data
            .provinces
            .get((pid - 1) as usize)
            .is_some_and(|p| p.kind == ProvinceKind::Sea)
    });
    let ships: Vec<_> = sim
        .0
        .naval()
        .ships
        .values()
        .filter(|s| s.owner_tag == ptag)
        .cloned()
        .collect();
    let battles = sim.0.naval().total_naval_battles;
    let raids = sim.0.naval().total_convoy_raids;
    let sunk = sim.0.naval().ships_sunk.get(&ptag).copied().unwrap_or(0);

    let mut cycle_mis: Option<(u64, hoc_sim::NavalMission)> = None;
    let mut move_zone: Option<(u64, u32)> = None;
    let mut queue_item: Option<&'static str> = None;

    egui::Window::new(loc.0.t("nav-title"))
        .default_width(440.0)
        .default_height(380.0)
        .frame(theme::copper_panel_frame())
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(
                    palette::COPPER_GLOW,
                    format!("{}: {}", loc.0.t("nav-fleet"), ships.len()),
                );
                ui.separator();
                ui.small(format!("{}: {battles}", loc.0.t("nav-battles")));
                ui.small(format!("{}: {raids}", loc.0.t("nav-raids")));
                ui.small(format!("{}: {sunk}", loc.0.t("nav-sunk")));
            });
            ui.horizontal(|ui| {
                for kind in hoc_data::naval::ShipKind::ALL {
                    if ui
                        .small_button(format!("+{}", loc.0.t(kind.loc_key())))
                        .clicked()
                    {
                        queue_item = Some(kind.production_item_id());
                    }
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                if ships.is_empty() {
                    ui.colored_label(palette::MUTED_TEXT, loc.0.t("nav-empty"));
                }
                for s in &ships {
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.colored_label(
                                palette::COPPER_BRIGHT,
                                format!("{} ({})", s.name, loc.0.t(s.kind.loc_key())),
                            );
                            ui.small(format!(
                                "HP {}  {} {}",
                                s.hp.to_num::<i32>(),
                                loc.0.t("army-org"),
                                s.org.to_num::<i32>()
                            ));
                        });
                        ui.horizontal(|ui| {
                            if ui.small_button(loc.0.t(s.mission.loc_key())).clicked() {
                                cycle_mis = Some((s.id, s.mission.next()));
                            }
                            ui.small(format!("{}: #{}", loc.0.t("nav-zone"), s.sea_zone));
                            if let Some(z) = selected_sea
                                && ui.small_button(loc.0.t("nav-move-here")).clicked()
                            {
                                move_zone = Some((s.id, z));
                            }
                        });
                    });
                }
            });
        });

    if let Some((id, next_mis)) = cycle_mis {
        sim.0.naval_mut().set_mission(id, next_mis, None);
        sfx.play(UiSfx::CopperClick);
    }
    if let Some((id, z)) = move_zone {
        if let Some(s) = sim.0.naval_mut().ships.get_mut(&id) {
            s.sea_zone = z;
        }
        sfx.play(UiSfx::CopperClick);
    }
    if let Some(item_id) = queue_item {
        match sim.0.economy_mut().enqueue_production(&ptag, item_id, None) {
            Ok(id) => {
                sfx.play(UiSfx::CopperClick);
                ui_state.last_status = Some(format!("{} #{id}", loc.0.t("status-queued")));
            }
            Err(e) => ui_state.last_status = Some(e.to_string()),
        }
    }
}

fn draw_ledger_window(
    ctx: &egui::Context,
    sim: &SimResource,
    loc: &LocResource,
    ui_state: &mut UiState,
    sfx: &mut SfxQueue,
) {
    let econ = sim.0.economy();
    let mil = sim.0.military();
    let air = sim.0.air();
    let naval = sim.0.naval();
    let dip = sim.0.diplomacy();
    let stats = sim.0.stats();

    let mut rows: Vec<(String, i64, u32, u32, u32, u32, u32)> = econ
        .countries
        .iter()
        .map(|(tag, ce)| {
            let ic = ce.effective_ic.to_num::<i64>();
            let divs = mil.divisions_for_country(tag) as u32;
            let wings = air.wings_for_country(tag);
            let ships = naval.ships_for_country(tag);
            let losses = stats.divisions_lost.get(tag).copied().unwrap_or(0);
            let vp: u32 = dip
                .victory_points
                .iter()
                .filter(|(pid, _)| mil.controllers.get(pid).map(String::as_str) == Some(tag))
                .map(|(_, &v)| u32::from(v))
                .sum();
            (tag.clone(), ic, divs, wings, ships, vp, losses)
        })
        .collect();

    match ui_state.ledger_sort_col {
        1 => rows.sort_by_key(|r| (std::cmp::Reverse(r.2), r.0.clone())),
        2 => rows.sort_by_key(|r| (std::cmp::Reverse(r.3), r.0.clone())),
        3 => rows.sort_by_key(|r| (std::cmp::Reverse(r.4), r.0.clone())),
        4 => rows.sort_by_key(|r| (std::cmp::Reverse(r.5), r.0.clone())),
        5 => rows.sort_by_key(|r| (std::cmp::Reverse(r.6), r.0.clone())),
        _ => rows.sort_by_key(|r| (std::cmp::Reverse(r.1), r.0.clone())),
    }

    egui::Window::new(loc.0.t("ldg-title"))
        .default_width(540.0)
        .default_height(400.0)
        .frame(theme::copper_panel_frame())
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                let cols = [
                    (0u8, "hud-ic"),
                    (1u8, "hud-divs"),
                    (2u8, "air-wings"),
                    (3u8, "nav-fleet"),
                    (4u8, "sum-vp"),
                    (5u8, "sum-losses"),
                ];
                for (idx, key) in cols {
                    if ui
                        .selectable_label(ui_state.ledger_sort_col == idx, loc.0.t(key))
                        .clicked()
                    {
                        ui_state.ledger_sort_col = idx;
                        sfx.play(UiSfx::CopperClick);
                    }
                }
            });
            ui.separator();
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("war_ledger_grid")
                    .striped(true)
                    .spacing([14.0, 4.0])
                    .show(ui, |ui| {
                        ui.strong("TAG");
                        ui.strong(loc.0.t("hud-ic"));
                        ui.strong(loc.0.t("hud-divs"));
                        ui.strong(loc.0.t("air-wings"));
                        ui.strong(loc.0.t("nav-fleet"));
                        ui.strong(loc.0.t("sum-vp"));
                        ui.strong(loc.0.t("sum-losses"));
                        ui.end_row();
                        for (tag, ic, divs, wings, ships, vp, losses) in rows.iter().take(24) {
                            ui.label(tag);
                            ui.label(ic.to_string());
                            ui.label(divs.to_string());
                            ui.label(wings.to_string());
                            ui.label(ships.to_string());
                            ui.label(vp.to_string());
                            ui.label(losses.to_string());
                            ui.end_row();
                        }
                    });
            });
        });
}
