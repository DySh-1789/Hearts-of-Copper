use std::collections::{BTreeMap, BTreeSet, VecDeque};

use bevy_ecs::prelude::Resource;
use hoc_data::ai::AiConfig;
use hoc_data::map::ProvinceKind;
use serde::{Deserialize, Serialize};

use crate::diplomacy::DiplomacyState;
use crate::economy::EconomyState;
use crate::graph::{ProvinceGraph, ProvinceId};
use crate::math::SimFixed;
use crate::military::MilitaryState;
use crate::tech::TechState;

/// Deterministic utility AI state driving non-player countries' economy, production,
/// research, peacetime frontier garrisons, and wartime frontline operations.
#[derive(Debug, Clone, PartialEq, Eq, Default, Resource, Serialize, Deserialize)]
pub struct AiState {
    pub enabled: bool,
    pub config: Option<AiConfig>,
    pub last_eval_day: u64,
    pub decisions_made: u64,
    /// Optional explicit country tags excluded from AI control (in addition to `SimPlayerTag`).
    pub disabled_tags: BTreeSet<String>,
}

impl AiState {
    pub fn initialize(config: &AiConfig) -> Self {
        Self {
            enabled: true,
            config: Some(config.clone()),
            last_eval_day: u64::MAX,
            decisions_made: 0,
            disabled_tags: BTreeSet::new(),
        }
    }

    /// Runs deterministic daily utility AI passes across all active non-player countries.
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_day(
        &mut self,
        day_index: u64,
        player_tag: &str,
        economy: &mut EconomyState,
        military: &mut MilitaryState,
        diplomacy: &DiplomacyState,
        tech: &mut TechState,
        graph: &ProvinceGraph,
    ) {
        self.evaluate_day_full(
            day_index, player_tag, economy, military, diplomacy, tech, None, graph,
        );
    }

    /// Extended Stage 9 daily AI pass including Army XP template upgrades and naval landings.
    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_day_full(
        &mut self,
        day_index: u64,
        player_tag: &str,
        economy: &mut EconomyState,
        military: &mut MilitaryState,
        diplomacy: &DiplomacyState,
        tech: &mut TechState,
        mut templates: Option<&mut crate::templates::TemplateState>,
        graph: &ProvinceGraph,
    ) {
        if !self.enabled {
            return;
        }
        let Some(cfg) = self.config.clone() else {
            return;
        };
        let is_periodic_day = self.last_eval_day == u64::MAX
            || day_index
                >= self
                    .last_eval_day
                    .saturating_add(u64::from(cfg.eval_interval_days));

        // Gather existing tags deterministically from economy/controllers.
        let mut active_tags: BTreeSet<String> = military.controllers.values().cloned().collect();
        active_tags.remove(player_tag);
        for dtag in &self.disabled_tags {
            active_tags.remove(dtag);
        }

        // Precompute division counts per province and per country once per day.
        let mut div_counts_by_tag: BTreeMap<String, u32> = BTreeMap::new();
        let mut prov_div_map: BTreeMap<u32, BTreeMap<String, u32>> = BTreeMap::new();
        for div in military.divisions.values() {
            *div_counts_by_tag.entry(div.owner_tag.clone()).or_default() += 1;
            *prov_div_map
                .entry(div.province_id)
                .or_default()
                .entry(div.owner_tag.clone())
                .or_default() += 1;
        }

        let tech_mods = if is_periodic_day || !military.at_war.is_empty() {
            tech.all_modifiers()
        } else {
            BTreeMap::new()
        };

        for tag in active_tags {
            let at_war = military.active_wars_for(&tag) > 0;
            if is_periodic_day {
                self.eval_economy(&tag, at_war, &cfg, economy);
                self.eval_production(
                    &tag,
                    at_war,
                    div_counts_by_tag.get(&tag).copied().unwrap_or(0),
                    &cfg,
                    economy,
                    military,
                    tech,
                );
                self.eval_research(&tag, at_war, &cfg, tech);
                if let Some(ts) = templates.as_deref_mut() {
                    self.eval_templates(&tag, ts);
                }
            }
            if at_war {
                self.eval_wartime_military(
                    &tag,
                    &cfg,
                    military,
                    diplomacy,
                    graph,
                    &prov_div_map,
                    &tech_mods,
                );
                if is_periodic_day && military.has_sea_control(&tag) {
                    self.eval_amphibious_invasion(
                        &tag,
                        economy,
                        military,
                        diplomacy,
                        graph,
                        &prov_div_map,
                        &tech_mods,
                    );
                }
            } else if is_periodic_day && div_counts_by_tag.get(&tag).copied().unwrap_or(0) >= 3 {
                self.eval_peacetime_garrison(&tag, military, diplomacy, graph, &tech_mods);
            }
        }

        if is_periodic_day {
            self.last_eval_day = day_index;
        }
    }

    fn eval_economy(
        &mut self,
        tag: &str,
        at_war: bool,
        cfg: &AiConfig,
        economy: &mut EconomyState,
    ) {
        let Some(ce) = economy.countries.get_mut(tag) else {
            return;
        };
        let sat = ce.avg_satisfaction().to_num::<i64>();
        let mut cons = ce
            .consumer_demand_pct
            .saturating_add(cfg.consumer_buffer_pct);
        if sat < 55 {
            cons = cons.saturating_add(6);
        } else if sat >= 85 {
            cons = cons.saturating_sub(2);
        }
        cons = cons.clamp(10, 50);

        let sup_target = SimFixed::from_num(if at_war {
            cfg.peacetime_supply_target.saturating_mul(2)
        } else {
            cfg.peacetime_supply_target
        });
        let mut sup: u8 = if ce.stockpile.supplies < sup_target {
            if at_war { 34 } else { 26 }
        } else if ce.daily_delta.supplies < SimFixed::ZERO {
            24
        } else {
            16
        };
        if at_war && sup < 22 {
            sup = 22;
        }
        let prod = 100u8.saturating_sub(cons).saturating_sub(sup).max(20);

        if ce.consumer_share_pct != cons
            || ce.production_share_pct != prod
            || ce.supplies_share_pct != sup
        {
            ce.set_ic_shares(cons, prod, sup);
            self.decisions_made = self.decisions_made.saturating_add(1);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_production(
        &mut self,
        tag: &str,
        at_war: bool,
        current_divs: u32,
        cfg: &AiConfig,
        economy: &mut EconomyState,
        military: &MilitaryState,
        tech: &TechState,
    ) {
        let Some(econ_cfg) = economy.config.clone() else {
            return;
        };
        let Some(ce_snap) = economy.countries.get(tag).cloned() else {
            return;
        };
        if ce_snap.queue.len() >= cfg.max_queue_len {
            return;
        }

        let base_ic = ce_snap.base_ic.to_num::<u32>();
        let oil = ce_snap.stockpile.oil.to_num::<i64>();
        let mp_k = ce_snap.manpower_pool_k.to_num::<i64>().max(0) as u64;
        let target_divs = (base_ic / 4).clamp(4, 28);
        let sup_healthy =
            ce_snap.stockpile.supplies >= SimFixed::from_num(cfg.peacetime_supply_target / 2);

        // Handle provincial buildings cleanly rather than falling through to unit weights.
        let mut best: Option<(u32, String, Option<hoc_data::economy::BuildingKind>)> = None;
        for item in &econ_cfg.production_items {
            if !tech.is_item_unlocked(tag, &item.id, &econ_cfg) {
                continue;
            }
            if mp_k < u64::from(item.manpower_thousands) {
                continue;
            }
            let bldg = item.adds_building.or_else(|| {
                (item.adds_province_ic > 0).then_some(hoc_data::economy::BuildingKind::Factory)
            });
            let score = if let Some(bk) = bldg {
                match bk {
                    hoc_data::economy::BuildingKind::Factory => {
                        if at_war || !sup_healthy || base_ic >= 100 {
                            20
                        } else {
                            cfg.weight_factory + u32::from(base_ic < 25) * 18
                        }
                    }
                    hoc_data::economy::BuildingKind::Infrastructure => {
                        if !at_war && base_ic >= 15 && ce_snap.queue.is_empty() {
                            52
                        } else {
                            22
                        }
                    }
                    hoc_data::economy::BuildingKind::LandFort => {
                        if at_war && base_ic >= 15 {
                            48
                        } else {
                            18
                        }
                    }
                    hoc_data::economy::BuildingKind::Port => {
                        if !at_war
                            && base_ic >= 25
                            && military.dockyards.get(tag).copied().unwrap_or(0) < 4
                        {
                            40
                        } else {
                            12
                        }
                    }
                    hoc_data::economy::BuildingKind::AntiAir => {
                        if at_war && base_ic >= 20 {
                            46
                        } else {
                            14
                        }
                    }
                }
            } else {
                let army_urgency = if at_war {
                    45
                } else if current_divs < target_divs {
                    30
                } else {
                    0
                };
                let base_w = match item.id.as_str() {
                    "infantry_div" => cfg.weight_infantry,
                    "motorized_div" => {
                        if base_ic >= 18 && oil >= 80 {
                            cfg.weight_motorized
                        } else {
                            10
                        }
                    }
                    "armor_div" => {
                        if base_ic >= 24 && oil >= 120 {
                            cfg.weight_armor
                        } else {
                            5
                        }
                    }
                    "mech_infantry_div" => {
                        if base_ic >= 20 && oil >= 100 {
                            cfg.weight_mech_inf
                        } else {
                            10
                        }
                    }
                    "heavy_armor_div" => {
                        if base_ic >= 30 && oil >= 160 {
                            cfg.weight_heavy_armor
                        } else {
                            5
                        }
                    }
                    "fighter_wing" => {
                        if base_ic >= 22 && oil >= 100 {
                            38
                        } else {
                            6
                        }
                    }
                    "cas_wing" => {
                        if at_war && base_ic >= 24 && oil >= 120 {
                            34
                        } else {
                            4
                        }
                    }
                    "tac_bomber_wing" => {
                        if at_war && base_ic >= 28 && oil >= 140 {
                            28
                        } else {
                            4
                        }
                    }
                    "strat_bomber_wing" => {
                        if at_war && base_ic >= 45 && oil >= 200 {
                            22
                        } else {
                            2
                        }
                    }
                    "destroyer_ship" => {
                        if military.dockyards.get(tag).copied().unwrap_or(0) >= 3 && oil >= 120 {
                            30
                        } else {
                            3
                        }
                    }
                    "cruiser_ship" => {
                        if military.dockyards.get(tag).copied().unwrap_or(0) >= 4 && oil >= 150 {
                            26
                        } else {
                            2
                        }
                    }
                    "submarine_ship" => {
                        if at_war
                            && military.dockyards.get(tag).copied().unwrap_or(0) >= 3
                            && oil >= 100
                        {
                            32
                        } else {
                            4
                        }
                    }
                    "battleship_ship" | "carrier_ship" => {
                        if base_ic >= 45
                            && military.dockyards.get(tag).copied().unwrap_or(0) >= 6
                            && oil >= 240
                        {
                            20
                        } else {
                            1
                        }
                    }
                    _ => 40,
                };
                base_w.saturating_add(army_urgency)
            };

            if score >= 35
                && best
                    .as_ref()
                    .is_none_or(|(best_score, _, _)| score > *best_score)
            {
                best = Some((score, item.id.clone(), bldg));
            }
        }

        if let Some((_, item_id, bldg)) = best {
            let target_prov = if let Some(bk) = bldg {
                match bk {
                    hoc_data::economy::BuildingKind::Port => military
                        .controllers
                        .iter()
                        .find(|(pid, ctrl)| {
                            ctrl.as_str() == tag
                                && military.province_nav.get(pid).is_some_and(|n| n.is_coastal)
                                && economy.provinces.get(pid).is_some_and(|p| p.port_level < 3)
                        })
                        .map(|(&pid, _)| pid),
                    _ => military
                        .capitals
                        .get(tag)
                        .copied()
                        .filter(|p| military.controllers.get(p).map(String::as_str) == Some(tag))
                        .or_else(|| {
                            military
                                .controllers
                                .iter()
                                .find(|(_, ctrl)| ctrl.as_str() == tag)
                                .map(|(&pid, _)| pid)
                        }),
                }
            } else {
                military.capitals.get(tag).copied()
            };
            if economy
                .enqueue_production(tag, &item_id, target_prov)
                .is_ok()
            {
                self.decisions_made = self.decisions_made.saturating_add(1);
            }
        }
    }

    fn eval_research(&mut self, tag: &str, at_war: bool, cfg: &AiConfig, tech: &mut TechState) {
        let Some(tech_cfg) = tech.config.clone() else {
            return;
        };
        let active_slots = tech
            .countries
            .get(tag)
            .map(|c| c.slots.len())
            .unwrap_or(tech_cfg.max_slots);
        if active_slots >= tech_cfg.max_slots {
            return;
        }

        let mut best: Option<(u32, String)> = None;
        for node in &tech_cfg.technologies {
            if tech.can_research(tag, &node.id).is_err() {
                continue;
            }
            let mut score = cfg.branch_weight(node.branch);
            if at_war {
                match node.branch {
                    hoc_data::tech::TechBranch::Infantry
                    | hoc_data::tech::TechBranch::Armor
                    | hoc_data::tech::TechBranch::Doctrine
                    | hoc_data::tech::TechBranch::Air => score += 20,
                    hoc_data::tech::TechBranch::Naval => score += 12,
                    hoc_data::tech::TechBranch::Industry => {}
                }
            } else if node.branch == hoc_data::tech::TechBranch::Industry {
                score += 18;
            }
            // Prefer earlier-year foundational techs first.
            let year_bonus = (2000 - node.year).max(0) as u32 / 2;
            score = score.saturating_add(year_bonus);

            if best.as_ref().is_none_or(|(bs, _)| score > *bs) {
                best = Some((score, node.id.clone()));
            }
        }

        if let Some((_, tech_id)) = best
            && tech.start_research(tag, &tech_id).is_ok()
        {
            self.decisions_made = self.decisions_made.saturating_add(1);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_wartime_military(
        &mut self,
        tag: &str,
        cfg: &AiConfig,
        military: &mut MilitaryState,
        diplomacy: &DiplomacyState,
        graph: &ProvinceGraph,
        prov_div_map: &BTreeMap<u32, BTreeMap<String, u32>>,
        tech_mods: &BTreeMap<String, crate::tech::TechModifiers>,
    ) {
        // Identify all owned border provinces adjacent to at least one hostile land province.
        let mut border_provs: Vec<u32> = Vec::new();
        for (&pid, ctrl) in &military.controllers {
            if ctrl != tag {
                continue;
            }
            let touches_enemy = graph.neighbors(ProvinceId(pid)).iter().any(|nb| {
                military
                    .province_nav
                    .get(&nb.0)
                    .is_some_and(|n| n.kind == ProvinceKind::Land)
                    && military
                        .controllers
                        .get(&nb.0)
                        .is_some_and(|nc| military.are_at_war(tag, nc))
            });
            if touches_enemy {
                border_provs.push(pid);
            }
        }
        if border_provs.is_empty() {
            return;
        }
        let border_set: BTreeSet<u32> = border_provs.iter().copied().collect();

        // Collect idle land divisions owned by `tag`.
        let mut idle_by_prov: BTreeMap<u32, Vec<u64>> = BTreeMap::new();
        for div in military.divisions.values() {
            if div.owner_tag == tag && div.path.is_empty() && !div.in_combat && !div.is_embarked {
                idle_by_prov
                    .entry(div.province_id)
                    .or_default()
                    .push(div.id);
            }
        }
        if idle_by_prov.is_empty() {
            return;
        }

        // BFS distance field inward from border provinces across friendly land to reinforce fronts fast.
        let mut dist_to_border: BTreeMap<u32, u32> = BTreeMap::new();
        let mut nearest_border: BTreeMap<u32, u32> = BTreeMap::new();
        let mut queue = VecDeque::new();
        for &bp in &border_provs {
            dist_to_border.insert(bp, 0);
            nearest_border.insert(bp, bp);
            queue.push_back(bp);
        }
        while let Some(cur) = queue.pop_front() {
            let d = dist_to_border[&cur];
            let target_bp = nearest_border[&cur];
            for &nb in graph.neighbors(ProvinceId(cur)) {
                if military.controllers.get(&nb.0).map(String::as_str) == Some(tag)
                    && !dist_to_border.contains_key(&nb.0)
                {
                    dist_to_border.insert(nb.0, d + 1);
                    nearest_border.insert(nb.0, target_bp);
                    queue.push_back(nb.0);
                }
            }
        }

        let min_ratio = u32::from(cfg.min_attack_power_ratio_pct);
        let max_orders_per_day = 8usize;
        let mut orders_sent = 0usize;

        for (pid, div_ids) in idle_by_prov {
            if orders_sent >= max_orders_per_day {
                break;
            }
            if border_set.contains(&pid) {
                // Evaluate adjacent hostile land provinces for undefended gaps or weak stacks.
                let friendly_cnt = prov_div_map
                    .get(&pid)
                    .and_then(|m| m.get(tag))
                    .copied()
                    .unwrap_or(0);
                let mut enemy_neighbors: Vec<(u32, u32, u32)> = Vec::new(); // (score, target_pid, enemy_cnt)
                for &nb in graph.neighbors(ProvinceId(pid)) {
                    if !military
                        .province_nav
                        .get(&nb.0)
                        .is_some_and(|n| n.kind == ProvinceKind::Land)
                    {
                        continue;
                    }
                    let Some(nb_ctrl) = military.controllers.get(&nb.0) else {
                        continue;
                    };
                    if !military.are_at_war(tag, nb_ctrl) {
                        continue;
                    }
                    let enemy_cnt: u32 = prov_div_map
                        .get(&nb.0)
                        .map(|m| {
                            m.iter()
                                .filter(|(dt, _)| military.are_at_war(tag, dt))
                                .map(|(_, c)| *c)
                                .sum()
                        })
                        .unwrap_or(0);
                    let vp = u32::from(diplomacy.victory_points.get(&nb.0).copied().unwrap_or(0));
                    let is_enemy_cap = military.capitals.get(nb_ctrl).copied() == Some(nb.0);
                    let cap_bonus = u32::from(is_enemy_cap) * 250;

                    if enemy_cnt == 0 {
                        enemy_neighbors.push((1000 + vp * 40 + cap_bonus, nb.0, 0));
                    } else if friendly_cnt * 100 >= enemy_cnt * min_ratio {
                        let adv = (friendly_cnt * 100) / enemy_cnt.max(1);
                        enemy_neighbors.push((500 + adv + vp * 25 + cap_bonus, nb.0, enemy_cnt));
                    }
                }
                enemy_neighbors.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));

                if let Some(&(_, target_pid, enemy_cnt)) = enemy_neighbors.first() {
                    // Keep 1 garrison behind if multiple enemy neighbors exist and we have spare units.
                    let send_max =
                        if enemy_neighbors.len() >= 2 && div_ids.len() >= 2 && enemy_cnt == 0 {
                            div_ids.len() - 1
                        } else if enemy_cnt == 0 {
                            div_ids.len().min(2)
                        } else {
                            div_ids.len()
                        };
                    let ready: Vec<u64> = div_ids
                        .into_iter()
                        .filter(|id| {
                            military
                                .divisions
                                .get(id)
                                .is_some_and(|d| d.in_supply && d.org >= SimFixed::from_num(18))
                        })
                        .take(send_max)
                        .collect();
                    if !ready.is_empty()
                        && military.order_move_with_context(
                            &ready,
                            target_pid,
                            graph,
                            Some(diplomacy),
                            tech_mods,
                        ) > 0
                    {
                        self.decisions_made = self.decisions_made.saturating_add(1);
                        orders_sent += 1;
                    }
                }
            } else if let Some(&front_pid) = nearest_border.get(&pid)
                && front_pid != pid
            {
                let send: Vec<u64> = div_ids.into_iter().take(2).collect();
                if military.order_move_with_context(
                    &send,
                    front_pid,
                    graph,
                    Some(diplomacy),
                    tech_mods,
                ) > 0
                {
                    self.decisions_made = self.decisions_made.saturating_add(1);
                    orders_sent += 1;
                }
            }
        }
    }

    fn eval_peacetime_garrison(
        &mut self,
        tag: &str,
        military: &mut MilitaryState,
        diplomacy: &DiplomacyState,
        graph: &ProvinceGraph,
        tech_mods: &BTreeMap<String, crate::tech::TechModifiers>,
    ) {
        let Some(&cap_pid) = military.capitals.get(tag) else {
            return;
        };
        let cap_idle: Vec<u64> = military
            .divisions
            .values()
            .filter(|d| {
                d.owner_tag == tag
                    && d.province_id == cap_pid
                    && d.path.is_empty()
                    && !d.in_combat
                    && !d.is_embarked
            })
            .map(|d| d.id)
            .collect();
        // Only fan out excess capital stacks when at least 4 idle divisions sit on the capital.
        if cap_idle.len() < 4 {
            return;
        }
        let target = graph
            .neighbors(ProvinceId(cap_pid))
            .iter()
            .map(|n| n.0)
            .find(|&nb| {
                military.controllers.get(&nb).map(String::as_str) == Some(tag)
                    && !military.divisions.values().any(|d| d.province_id == nb)
            });
        if let Some(dest) = target
            && military.order_move_with_context(
                &[cap_idle[0]],
                dest,
                graph,
                Some(diplomacy),
                tech_mods,
            ) > 0
        {
            self.decisions_made = self.decisions_made.saturating_add(1);
        }
    }

    fn eval_templates(&mut self, tag: &str, templates: &mut crate::templates::TemplateState) {
        if templates.xp_for(tag) < 15 {
            return;
        }
        let Some(tmpl) = templates.find_template(tag, "infantry_div").cloned() else {
            return;
        };
        let desired = [
            hoc_data::templates::SupportKind::Engineers,
            hoc_data::templates::SupportKind::AntiTank,
            hoc_data::templates::SupportKind::Logistics,
        ];
        for (slot_idx, kind) in desired.into_iter().enumerate() {
            if slot_idx < 3
                && tmpl.support[slot_idx].is_none()
                && !tmpl.support.contains(&Some(kind))
                && templates
                    .set_support(tag, "infantry_div", slot_idx, Some(kind))
                    .is_ok()
            {
                self.decisions_made = self.decisions_made.saturating_add(1);
                return;
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_amphibious_invasion(
        &mut self,
        tag: &str,
        economy: &EconomyState,
        military: &mut MilitaryState,
        diplomacy: &DiplomacyState,
        graph: &ProvinceGraph,
        prov_div_map: &BTreeMap<u32, BTreeMap<String, u32>>,
        tech_mods: &BTreeMap<String, crate::tech::TechModifiers>,
    ) {
        // Find one idle supplied division standing on a controlled coastal port.
        let staging_div = military
            .divisions
            .values()
            .find(|d| {
                d.owner_tag == tag
                    && d.path.is_empty()
                    && !d.in_combat
                    && !d.is_embarked
                    && d.in_supply
                    && economy
                        .provinces
                        .get(&d.province_id)
                        .is_some_and(|p| p.port_level >= 1)
                    && military
                        .province_nav
                        .get(&d.province_id)
                        .is_some_and(|n| n.is_coastal)
            })
            .map(|d| d.id);
        let Some(div_id) = staging_div else {
            return;
        };

        // Pick an undefended enemy coastal province (preferring ports).
        let target = military
            .controllers
            .iter()
            .filter(|(pid, ctrl)| {
                military.are_at_war(tag, ctrl)
                    && military
                        .province_nav
                        .get(pid)
                        .is_some_and(|n| n.is_coastal && n.kind == ProvinceKind::Land)
                    && prov_div_map
                        .get(pid)
                        .is_none_or(|m| m.values().sum::<u32>() == 0)
            })
            .max_by_key(|(pid, _)| {
                let port = economy
                    .provinces
                    .get(pid)
                    .map(|p| p.port_level)
                    .unwrap_or(0);
                (port, u32::MAX - **pid)
            })
            .map(|(&pid, _)| pid);

        if let Some(dest) = target
            && military.order_move_with_context(&[div_id], dest, graph, Some(diplomacy), tech_mods)
                > 0
        {
            self.decisions_made = self.decisions_made.saturating_add(1);
        }
    }
}
