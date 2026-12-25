use std::collections::{BTreeMap, HashMap};

use bevy::prelude::*;
use bevy_egui::{EguiContexts, egui};
use hoc_data::map::ProvinceKind;
use hoc_sim::{Division, GameSpeed, PopStratum, ResourceKind};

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

/// Draws map-space unit counters and movement arrows, top HUD bar, management windows,
/// map mode selector, and province info card via `bevy_egui`.
#[allow(clippy::too_many_arguments)]
pub fn draw_hud_system(
    mut contexts: EguiContexts,
    mut sim: ResMut<SimResource>,
    mut loc: ResMut<LocResource>,
    mut inspector: ResMut<InspectorOpen>,
    mut ui_state: ResMut<UiState>,
    mut map_state: Option<ResMut<MapState>>,
    mut camera_q: Query<(&Camera, &GlobalTransform, &mut Transform), With<Camera2d>>,
) -> Result {
    let ctx = contexts.ctx_mut()?;
    let mut viewport_ui = egui::Ui::new(
        ctx.clone(),
        "hoc_viewport".into(),
        egui::UiBuilder::new()
            .layer_id(egui::LayerId::background())
            .max_rect(ctx.viewport_rect()),
    );

    // Sync slider drafts and clear stale selections whenever the active player country switches.
    if ui_state.synced_tag != ui_state.player_tag
        && let Some(ce) = sim.0.economy().countries.get(&ui_state.player_tag)
    {
        ui_state.draft_consumer = ce.consumer_share_pct;
        ui_state.draft_production = ce.production_share_pct;
        ui_state.draft_supplies = ce.supplies_share_pct;
        ui_state.selected_divs.clear();
        ui_state.synced_tag = ui_state.player_tag.clone();
    }

    // Draw movement arrows and division counters beneath floating HUD panels.
    if let Some(state) = map_state.as_deref()
        && let Ok((camera, cam_gtf, _)) = camera_q.single()
    {
        let painter = viewport_ui.painter();
        draw_military_map_overlay(painter, camera, cam_gtf, state, &sim, &ui_state);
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
            ui.toggle_value(&mut ui_state.show_army, loc.0.t("hud-panel-army"));
            ui.separator();
            let mil = sim.0.military();
            let div_cnt = mil.divisions_for_country(&ui_state.player_tag);
            let docks = mil
                .dockyards
                .get(&ui_state.player_tag)
                .copied()
                .unwrap_or(0);
            let wars = mil.active_wars_for(&ui_state.player_tag);
            ui.label(format!("{}: {div_cnt}", loc.0.t("hud-divs")));
            ui.label(format!("{}: {docks}", loc.0.t("hud-dockyards")));
            if wars > 0 {
                ui.colored_label(
                    egui::Color32::from_rgb(245, 110, 96),
                    format!("{}: {wars}", loc.0.t("hud-wars")),
                );
            } else {
                ui.label(format!("{}: 0", loc.0.t("hud-wars")));
            }
            if !ui_state.selected_divs.is_empty() {
                ui.separator();
                ui.colored_label(
                    egui::Color32::from_rgb(250, 214, 96),
                    format!(
                        "{}: {}",
                        loc.0.t("army-selected"),
                        ui_state.selected_divs.len()
                    ),
                );
            }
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

    // Army & Selected Divisions Window.
    if ui_state.show_army {
        let mut focus_pid = None;
        draw_army_window(ctx, &mut sim, &loc, &mut ui_state, state, &mut focus_pid);
        if let Some(pid) = focus_pid
            && let Some(prov) = state.data.provinces.get((pid - 1) as usize)
        {
            state.selected = Some(pid);
            let target = state.centroid_to_world(prov.centroid, 0.0);
            if let Ok((_, _, mut cam_tf)) = camera_q.single_mut() {
                cam_tf.translation.x = target.x;
                cam_tf.translation.y = target.y;
            }
        }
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
                    if *ctrl != ui_state.player_tag && prov.kind == ProvinceKind::Land {
                        let at_war = sim.0.military().are_at_war(&ui_state.player_tag, ctrl);
                        let ptag = ui_state.player_tag.clone();
                        if at_war {
                            if ui
                                .button(format!("{} ({ctrl})", loc.0.t("prov-make-peace")))
                                .clicked()
                            {
                                sim.0.military_mut().make_peace(&ptag, ctrl);
                                state.dirty_lut = true;
                                ui_state.last_status = Some(format!("Peace: {ptag} - {ctrl}"));
                            }
                        } else if ui
                            .button(format!("{} ({ctrl})", loc.0.t("prov-declare-war")))
                            .clicked()
                        {
                            sim.0.military_mut().declare_war(&ptag, ctrl);
                            state.dirty_lut = true;
                            ui_state.last_status = Some(format!("War: {ptag} vs {ctrl}"));
                        }
                    }
                }

                ui.label(format!("{}: {:?}", loc.0.t("prov-terrain"), prov.terrain));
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
                    let tag_amphib = if battle.is_amphibious { " [SEA]" } else { "" };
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

fn draw_military_map_overlay(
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
                    egui::Color32::from_rgba_unmultiplied(92, 224, 245, 220)
                } else if is_sel {
                    egui::Color32::from_rgba_unmultiplied(96, 238, 128, 240)
                } else {
                    egui::Color32::from_rgba_unmultiplied(122, 198, 118, 190)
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

    // 2. Group divisions per province into compact HoI-style stack counters.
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
        let h = if any_selected { 29.0 } else { 26.0 };
        let rect = egui::Rect::from_center_size(center, egui::vec2(w, h));
        let base_color = country_colors
            .get(first.owner_tag.as_str())
            .copied()
            .unwrap_or(egui::Color32::from_rgb(132, 132, 132));

        let border_color = if any_selected {
            egui::Color32::from_rgb(255, 224, 92)
        } else if any_combat {
            egui::Color32::from_rgb(245, 76, 62)
        } else {
            egui::Color32::from_rgb(18, 20, 24)
        };
        let border_w = if any_selected || any_combat { 2.2 } else { 1.2 };

        // Drop shadow for legibility against terrain and borders.
        painter.rect_filled(
            rect.translate(egui::vec2(1.5, 1.5)),
            3.0,
            egui::Color32::from_black_alpha(120),
        );
        painter.rect_filled(rect, 3.0, base_color);
        painter.rect_stroke(
            rect,
            3.0,
            egui::Stroke::new(border_w, border_color),
            egui::StrokeKind::Outside,
        );

        // Label: unit short code + count if stacked.
        let code = cfg
            .and_then(|c| c.unit_type(&first.unit_type))
            .map(|u| u.short_code.as_str())
            .unwrap_or("DIV");
        let text = if divs.len() > 1 {
            format!("{code} x{}", divs.len())
        } else {
            code.to_string()
        };
        let lum = 0.299 * f32::from(base_color.r())
            + 0.587 * f32::from(base_color.g())
            + 0.114 * f32::from(base_color.b());
        let fg = if lum > 145.0 {
            egui::Color32::from_rgb(18, 20, 24)
        } else {
            egui::Color32::from_rgb(246, 246, 242)
        };
        painter.text(
            center - egui::vec2(0.0, 3.0),
            egui::Align2::CENTER_CENTER,
            text,
            egui::FontId::monospace(if divs.len() > 1 { 9.0 } else { 10.0 }),
            fg,
        );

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

        let bar_w = w - 6.0;
        let bx = rect.left() + 3.0;
        let str_rect =
            egui::Rect::from_min_size(egui::pos2(bx, rect.bottom() - 8.5), egui::vec2(bar_w, 3.0));
        let org_rect =
            egui::Rect::from_min_size(egui::pos2(bx, rect.bottom() - 4.5), egui::vec2(bar_w, 3.0));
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
        let label = if battle.is_amphibious { "AMP" } else { "BAT" };
        painter.text(
            badge,
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::monospace(8.5),
            egui::Color32::from_rgb(255, 244, 216),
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
                        flags.push_str(" [SEA]");
                    }
                    if div.in_combat {
                        flags.push_str(" [BAT]");
                    }
                    ui.group(|ui| {
                        ui.horizontal(|ui| {
                            ui.strong(&div.name);
                            ui.label(format!("@ {pname}{flags}"));
                        });
                        ui.label(format!(
                            "STR: {} | ORG: {} | {sup_str}",
                            div.strength.to_num::<i64>(),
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
