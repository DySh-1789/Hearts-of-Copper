use std::collections::{BTreeMap, BTreeSet, VecDeque};

use bevy_ecs::prelude::{Res, ResMut, Resource};
use hoc_data::map::{ProvinceKind, TerrainType, WorldMapData};
use hoc_data::military::{MilitaryConfig, SpawnAnchor};
use pathfinding::prelude::astar;
use serde::{Deserialize, Serialize};

use crate::clock::SimClock;
use crate::economy::EconomyState;
use crate::graph::{ProvinceGraph, ProvinceId};
use crate::math::{SimFixed, SimRng};

/// Static terrain and maritime metadata cached per province inside the headless simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvinceNavInfo {
    pub kind: ProvinceKind,
    pub terrain: TerrainType,
    pub is_coastal: bool,
}

/// A land division that can march over land, embark across sea zones, fight, and occupy territory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Division {
    pub id: u64,
    pub name: String,
    pub owner_tag: String,
    pub unit_type: String,
    pub province_id: u32,
    pub strength: SimFixed,
    pub org: SimFixed,
    pub in_supply: bool,
    pub is_embarked: bool,
    pub path: Vec<u32>,
    pub move_progress_hours: SimFixed,
    pub move_required_hours: SimFixed,
    pub in_combat: bool,
    pub entrenchment: SimFixed,
}

/// Active land battle (or amphibious landing) occurring on `province_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Battle {
    pub province_id: u32,
    pub attacker_tag: String,
    pub defender_tag: String,
    pub attacker_ids: Vec<u64>,
    pub defender_ids: Vec<u64>,
    pub is_amphibious: bool,
    pub hours_elapsed: u32,
}

/// Authoritative deterministic military state stored in the ECS world.
#[derive(Debug, Clone, PartialEq, Eq, Default, Resource, Serialize, Deserialize)]
pub struct MilitaryState {
    pub config: Option<MilitaryConfig>,
    pub province_nav: BTreeMap<u32, ProvinceNavInfo>,
    pub controllers: BTreeMap<u32, String>,
    pub capitals: BTreeMap<String, u32>,
    pub dockyards: BTreeMap<String, u32>,
    pub supplied_provinces: BTreeSet<u32>,
    pub at_war: BTreeSet<(String, String)>,
    pub divisions: BTreeMap<u64, Division>,
    pub battles: BTreeMap<u32, Battle>,
    pub next_div_id: u64,
    /// Monotonic counter bumped whenever province control, supply, or war state changes.
    pub control_revision: u64,
    /// Cached control_revision and per-country positive-supply flags from the last BFS pass.
    pub last_supply_rev: u64,
    pub last_supply_flags: BTreeMap<String, bool>,
}

impl MilitaryState {
    /// Initializes province navigation, controllers, capitals, dockyards, starting OOB, and supply.
    pub fn initialize_from_map(
        map: &WorldMapData,
        config: &MilitaryConfig,
        graph: &ProvinceGraph,
        economy: &EconomyState,
    ) -> Self {
        let mut province_nav = BTreeMap::new();
        let mut controllers = BTreeMap::new();
        for prov in &map.provinces {
            province_nav.insert(
                prov.id,
                ProvinceNavInfo {
                    kind: prov.kind,
                    terrain: prov.terrain,
                    is_coastal: prov.is_coastal,
                },
            );
            if prov.kind == ProvinceKind::Land
                && let Some(owner) = &prov.owner_tag
            {
                controllers.insert(prov.id, owner.clone());
            }
        }

        let mut capitals = BTreeMap::new();
        for c in &map.countries {
            if let Some(cap) = c.capital_province {
                capitals.insert(c.tag.clone(), cap);
            }
        }

        let mut state = Self {
            config: Some(config.clone()),
            province_nav,
            controllers,
            capitals,
            dockyards: BTreeMap::new(),
            supplied_provinces: BTreeSet::new(),
            at_war: BTreeSet::new(),
            divisions: BTreeMap::new(),
            battles: BTreeMap::new(),
            next_div_id: 1,
            control_revision: 1,
            last_supply_rev: 0,
            last_supply_flags: BTreeMap::new(),
        };
        state.recompute_dockyards();

        for (tag, entries) in &config.starting_armies {
            let capital_pid =
                state.capitals.get(tag).copied().filter(|pid| {
                    state.controllers.get(pid).map(String::as_str) == Some(tag.as_str())
                });
            let first_owned = state
                .controllers
                .iter()
                .find(|(_, owner)| owner.as_str() == tag.as_str())
                .map(|(&pid, _)| pid);
            let first_coastal = state
                .controllers
                .iter()
                .find(|(pid, owner)| {
                    owner.as_str() == tag.as_str()
                        && state.province_nav.get(pid).is_some_and(|n| n.is_coastal)
                })
                .map(|(&pid, _)| pid);

            for entry in entries {
                let target = match entry.spawn {
                    SpawnAnchor::Capital => capital_pid.or(first_owned),
                    SpawnAnchor::Coastal => first_coastal.or(capital_pid).or(first_owned),
                };
                if let Some(pid) = target {
                    for _ in 0..entry.count {
                        state.spawn_division(tag, &entry.unit_type, Some(pid));
                    }
                }
            }
        }

        state.recompute_supply(graph, economy);
        state
    }

    /// Returns a canonical lexicographically ordered pair of country tags.
    pub fn war_pair(a: &str, b: &str) -> (String, String) {
        if a <= b {
            (a.to_string(), b.to_string())
        } else {
            (b.to_string(), a.to_string())
        }
    }

    pub fn are_at_war(&self, a: &str, b: &str) -> bool {
        if a == b {
            return false;
        }
        self.at_war.contains(&Self::war_pair(a, b))
    }

    pub fn wars_for(&self, tag: &str) -> Vec<String> {
        let mut enemies = Vec::new();
        for (a, b) in &self.at_war {
            if a == tag {
                enemies.push(b.clone());
            } else if b == tag {
                enemies.push(a.clone());
            }
        }
        enemies
    }

    pub fn active_wars_for(&self, tag: &str) -> usize {
        self.at_war
            .iter()
            .filter(|(a, b)| a == tag || b == tag)
            .count()
    }

    pub fn declare_war(&mut self, a: &str, b: &str) -> bool {
        if a == b {
            return false;
        }
        let inserted = self.at_war.insert(Self::war_pair(a, b));
        if inserted {
            self.control_revision = self.control_revision.saturating_add(1);
        }
        inserted
    }

    pub fn make_peace(&mut self, a: &str, b: &str) -> bool {
        if a == b {
            return false;
        }
        let removed = self.at_war.remove(&Self::war_pair(a, b));
        if removed {
            // End active battles between `a` and `b` and cancel orders entering the former enemy's territory.
            let ended_battles: Vec<u32> = self
                .battles
                .iter()
                .filter(|(_, battle)| {
                    (battle.attacker_tag == a && battle.defender_tag == b)
                        || (battle.attacker_tag == b && battle.defender_tag == a)
                })
                .map(|(&pid, _)| pid)
                .collect();
            for pid in ended_battles {
                if let Some(battle) = self.battles.remove(&pid) {
                    for id in battle.attacker_ids.into_iter().chain(battle.defender_ids) {
                        if let Some(div) = self.divisions.get_mut(&id) {
                            div.in_combat = false;
                            if div.path.first().copied() == Some(pid) {
                                div.path.clear();
                                div.move_progress_hours = SimFixed::ZERO;
                                div.move_required_hours = SimFixed::ZERO;
                            }
                        }
                    }
                }
            }
            for div in self.divisions.values_mut() {
                if let Some(&next_pid) = div.path.first()
                    && let Some(ctrl) = self.controllers.get(&next_pid)
                    && ((div.owner_tag == a && ctrl == b) || (div.owner_tag == b && ctrl == a))
                {
                    div.path.clear();
                    div.move_progress_hours = SimFixed::ZERO;
                    div.move_required_hours = SimFixed::ZERO;
                }
            }
            self.control_revision = self.control_revision.saturating_add(1);
        }
        removed
    }

    /// Recomputes abstract dockyard totals (controlled coastal provinces + port levels + RON bonus).
    pub fn recompute_dockyards(&mut self) {
        self.recompute_dockyards_with_ports(None);
    }

    pub fn recompute_dockyards_with_ports(&mut self, economy: Option<&EconomyState>) {
        let mut counts: BTreeMap<String, u32> = BTreeMap::new();
        for (pid, owner) in &self.controllers {
            if self.province_nav.get(pid).is_some_and(|n| n.is_coastal) {
                let port_bonus = economy
                    .and_then(|e| e.provinces.get(pid))
                    .map(|p| u32::from(p.port_level))
                    .unwrap_or(1);
                *counts.entry(owner.clone()).or_default() += port_bonus.max(1);
            }
        }
        if let Some(cfg) = &self.config {
            for (tag, &bonus) in &cfg.dockyard_bonus {
                *counts.entry(tag.clone()).or_default() += bonus;
            }
        }
        self.dockyards = counts;
    }

    /// Abstract HoI1/MVP sea control: true if not outmatched > 2:1 in dockyards by any active enemy.
    pub fn has_sea_control(&self, tag: &str) -> bool {
        let ours = self.dockyards.get(tag).copied().unwrap_or(0);
        let max_enemy = self
            .wars_for(tag)
            .into_iter()
            .filter_map(|e| self.dockyards.get(&e).copied())
            .max()
            .unwrap_or(0);
        max_enemy == 0 || ours.saturating_mul(2) >= max_enemy
    }

    /// Spawns a new division at `target_province` if controlled by `owner_tag`, else capital/owned land.
    pub fn spawn_division(
        &mut self,
        owner_tag: &str,
        unit_type: &str,
        target_province: Option<u32>,
    ) -> Option<u64> {
        let ut = self.config.as_ref()?.unit_type(unit_type)?.clone();

        let is_valid_owned_land = |pid: u32| {
            self.province_nav
                .get(&pid)
                .is_some_and(|n| n.kind == ProvinceKind::Land)
                && self.controllers.get(&pid).map(String::as_str) == Some(owner_tag)
        };

        let spawn_pid = target_province
            .filter(|&pid| is_valid_owned_land(pid))
            .or_else(|| {
                self.capitals
                    .get(owner_tag)
                    .copied()
                    .filter(|&pid| is_valid_owned_land(pid))
            })
            .or_else(|| {
                self.controllers
                    .iter()
                    .find(|(pid, owner)| owner.as_str() == owner_tag && is_valid_owned_land(**pid))
                    .map(|(&pid, _)| pid)
            })?;

        let id = self.next_div_id.max(1);
        self.next_div_id = id.saturating_add(1);
        let in_supply = self.supplied_provinces.contains(&spawn_pid);
        self.divisions.insert(
            id,
            Division {
                id,
                name: format!("{id}. {owner_tag} {}", ut.short_code),
                owner_tag: owner_tag.to_string(),
                unit_type: ut.id,
                province_id: spawn_pid,
                strength: SimFixed::from_num(ut.max_strength),
                org: SimFixed::from_num(ut.max_org),
                in_supply,
                is_embarked: false,
                path: Vec::new(),
                move_progress_hours: SimFixed::ZERO,
                move_required_hours: SimFixed::ZERO,
                in_combat: false,
                entrenchment: SimFixed::ZERO,
            },
        );
        Some(id)
    }

    pub fn divisions_in_province(&self, province_id: u32) -> Vec<&Division> {
        self.divisions
            .values()
            .filter(|d| d.province_id == province_id)
            .collect()
    }

    pub fn divisions_for_country(&self, tag: &str) -> usize {
        self.divisions
            .values()
            .filter(|d| d.owner_tag == tag)
            .count()
    }

    fn is_passable_for_with_dip(
        &self,
        owner_tag: &str,
        province_id: u32,
        diplomacy: Option<&crate::diplomacy::DiplomacyState>,
    ) -> bool {
        let Some(nav) = self.province_nav.get(&province_id) else {
            return false;
        };
        match nav.kind {
            ProvinceKind::Sea => true,
            ProvinceKind::Land => match self.controllers.get(&province_id) {
                Some(ctrl) if ctrl == owner_tag => true,
                Some(ctrl) => {
                    self.are_at_war(owner_tag, ctrl)
                        || diplomacy.is_some_and(|d| d.has_access(ctrl, owner_tag))
                }
                None => false,
            },
        }
    }

    fn move_hours_for_step_with_tech(
        &self,
        next_pid: u32,
        unit_type: &str,
        speed_bonus_pct: u16,
    ) -> SimFixed {
        let Some(cfg) = &self.config else {
            return SimFixed::from_num(24);
        };
        let Some(nav) = self.province_nav.get(&next_pid) else {
            return SimFixed::from_num(24);
        };
        let tmod = cfg.terrain_mod(nav.terrain);
        let base = u64::from(cfg.base_move_hours);
        let tpct = u64::from(tmod.move_cost_pct);
        if nav.kind == ProvinceKind::Sea {
            let hours = (base * tpct).div_ceil(100).max(1);
            return SimFixed::from_num(hours);
        }
        let speed = cfg
            .unit_type(unit_type)
            .map(|u| u64::from(u.speed_kph.max(1)))
            .unwrap_or(4);
        let tech_speed_mult = u64::from(100u16.saturating_add(speed_bonus_pct));
        // Scale against infantry speed (4 kph) and doctrine/armor speed bonuses.
        let hours = (base * tpct * 4 * 100)
            .div_ceil(speed * tech_speed_mult * 100)
            .max(1);
        SimFixed::from_num(hours)
    }

    /// Computes and assigns deterministic weighted A* paths (with automatic sea transport).
    /// Returns the number of divisions that received a valid path.
    pub fn order_move(
        &mut self,
        div_ids: &[u64],
        goal_province: u32,
        graph: &ProvinceGraph,
    ) -> usize {
        self.order_move_with_context(div_ids, goal_province, graph, None, &BTreeMap::new())
    }

    /// Weighted A* pathfinding respecting diplomatic military access, faction alliances, and tech speed.
    pub fn order_move_with_context(
        &mut self,
        div_ids: &[u64],
        goal_province: u32,
        graph: &ProvinceGraph,
        diplomacy: Option<&crate::diplomacy::DiplomacyState>,
        tech_mods: &BTreeMap<String, crate::tech::TechModifiers>,
    ) -> usize {
        if !self.province_nav.contains_key(&goal_province) {
            return 0;
        }
        let mut ordered = 0usize;
        for &div_id in div_ids {
            let Some((owner_tag, start_pid, unit_type, in_combat)) =
                self.divisions.get(&div_id).map(|d| {
                    (
                        d.owner_tag.clone(),
                        d.province_id,
                        d.unit_type.clone(),
                        d.in_combat,
                    )
                })
            else {
                continue;
            };
            if start_pid == goal_province {
                self.cancel_move(&[div_id]);
                continue;
            }
            if !self.is_passable_for_with_dip(&owner_tag, goal_province, diplomacy) {
                continue;
            }
            // Defenders pinned in combat cannot simply march out via normal move order.
            if in_combat && self.is_defender_in_battle(div_id) {
                continue;
            }
            let speed_bonus = tech_mods
                .get(&owner_tag)
                .map(|m| m.speed_bonus_pct)
                .unwrap_or(0);

            let start = ProvinceId(start_pid);
            let goal = ProvinceId(goal_province);
            let result = astar(
                &start,
                |&node| {
                    let mut edges = Vec::new();
                    for &nb in graph.neighbors(node) {
                        if self.is_passable_for_with_dip(&owner_tag, nb.0, diplomacy) {
                            let cost = match self.province_nav.get(&nb.0).map(|n| n.kind) {
                                Some(ProvinceKind::Sea) => 140u32,
                                _ => self
                                    .move_hours_for_step_with_tech(nb.0, &unit_type, speed_bonus)
                                    .to_num::<u32>()
                                    .max(1),
                            };
                            edges.push((nb, cost));
                        }
                    }
                    edges
                },
                |_| 0u32,
                |&node| node == goal,
            );

            if let Some((full_path, _)) = result
                && full_path.len() >= 2
            {
                if in_combat {
                    self.detach_from_battle(div_id);
                }
                let next_steps: Vec<u32> = full_path[1..].iter().map(|p| p.0).collect();
                let req =
                    self.move_hours_for_step_with_tech(next_steps[0], &unit_type, speed_bonus);
                if let Some(div) = self.divisions.get_mut(&div_id) {
                    div.path = next_steps;
                    div.move_progress_hours = SimFixed::ZERO;
                    div.move_required_hours = req;
                    div.in_combat = false;
                }
                ordered += 1;
            }
        }
        ordered
    }

    pub fn cancel_move(&mut self, div_ids: &[u64]) {
        for &div_id in div_ids {
            if let Some(div) = self.divisions.get_mut(&div_id) {
                div.path.clear();
                div.move_progress_hours = SimFixed::ZERO;
                div.move_required_hours = SimFixed::ZERO;
            }
        }
    }

    fn is_defender_in_battle(&self, div_id: u64) -> bool {
        self.battles
            .values()
            .any(|b| b.defender_ids.contains(&div_id))
    }

    fn detach_from_battle(&mut self, div_id: u64) {
        let mut empty_battles = Vec::new();
        for (&pid, battle) in &mut self.battles {
            battle.attacker_ids.retain(|&id| id != div_id);
            battle.defender_ids.retain(|&id| id != div_id);
            if battle.attacker_ids.is_empty() || battle.defender_ids.is_empty() {
                empty_battles.push(pid);
            }
        }
        for pid in empty_battles {
            if let Some(battle) = self.battles.remove(&pid) {
                for id in battle.attacker_ids.into_iter().chain(battle.defender_ids) {
                    if let Some(div) = self.divisions.get_mut(&id) {
                        div.in_combat = false;
                    }
                }
            }
        }
    }

    /// Recomputes supplied land provinces via deterministic BFS from capitals and sea-linked ports.
    pub fn recompute_supply(&mut self, graph: &ProvinceGraph, economy: &EconomyState) {
        let mut tags: BTreeSet<String> = self.capitals.keys().cloned().collect();
        for ctrl in self.controllers.values() {
            tags.insert(ctrl.clone());
        }

        let mut new_supplied = BTreeSet::new();

        for tag in tags {
            let has_supplies = economy
                .countries
                .get(&tag)
                .is_some_and(|c| c.stockpile.supplies > SimFixed::ZERO);
            if !has_supplies {
                continue;
            }

            let mut visited_land = BTreeSet::new();
            let mut queue = VecDeque::new();
            let mut sea_seeds = VecDeque::new();
            let mut visited_sea = BTreeSet::new();

            if let Some(&cap_pid) = self.capitals.get(&tag)
                && self.controllers.get(&cap_pid).map(String::as_str) == Some(tag.as_str())
                && self
                    .province_nav
                    .get(&cap_pid)
                    .is_some_and(|n| n.kind == ProvinceKind::Land)
            {
                visited_land.insert(cap_pid);
                queue.push_back(cap_pid);
            }

            // 1. Expand land supply outward from the controlled capital.
            while let Some(pid) = queue.pop_front() {
                if self.province_nav.get(&pid).is_some_and(|n| n.is_coastal)
                    && self.has_sea_control(&tag)
                {
                    for &nb in graph.neighbors(ProvinceId(pid)) {
                        if self
                            .province_nav
                            .get(&nb.0)
                            .is_some_and(|n| n.kind == ProvinceKind::Sea)
                            && visited_sea.insert(nb.0)
                        {
                            sea_seeds.push_back(nb.0);
                        }
                    }
                }
                for &nb in graph.neighbors(ProvinceId(pid)) {
                    if self.controllers.get(&nb.0).map(String::as_str) == Some(tag.as_str())
                        && self
                            .province_nav
                            .get(&nb.0)
                            .is_some_and(|n| n.kind == ProvinceKind::Land)
                        && visited_land.insert(nb.0)
                    {
                        queue.push_back(nb.0);
                    }
                }
            }

            // 2. If sea control holds, propagate supply through sea zones to overseas controlled ports.
            if !sea_seeds.is_empty() {
                while let Some(sea_pid) = sea_seeds.pop_front() {
                    for &nb in graph.neighbors(ProvinceId(sea_pid)) {
                        let Some(nav) = self.province_nav.get(&nb.0) else {
                            continue;
                        };
                        match nav.kind {
                            ProvinceKind::Sea => {
                                if visited_sea.insert(nb.0) {
                                    sea_seeds.push_back(nb.0);
                                }
                            }
                            ProvinceKind::Land => {
                                if self.controllers.get(&nb.0).map(String::as_str)
                                    == Some(tag.as_str())
                                    && visited_land.insert(nb.0)
                                {
                                    queue.push_back(nb.0);
                                }
                            }
                        }
                    }
                }

                // 3. Expand land supply inland from overseas supplied coastal ports.
                while let Some(pid) = queue.pop_front() {
                    for &nb in graph.neighbors(ProvinceId(pid)) {
                        if self.controllers.get(&nb.0).map(String::as_str) == Some(tag.as_str())
                            && self
                                .province_nav
                                .get(&nb.0)
                                .is_some_and(|n| n.kind == ProvinceKind::Land)
                            && visited_land.insert(nb.0)
                        {
                            queue.push_back(nb.0);
                        }
                    }
                }
            }

            new_supplied.extend(visited_land);
        }

        if new_supplied != self.supplied_provinces {
            self.supplied_provinces = new_supplied;
            self.control_revision = self.control_revision.saturating_add(1);
        }

        // Refresh every division's cached supply status and cache supply flags/revision.
        let mut supply_flags: BTreeMap<String, bool> = BTreeMap::new();
        for (tag, ce) in &economy.countries {
            supply_flags.insert(tag.clone(), ce.stockpile.supplies > SimFixed::ZERO);
        }
        self.last_supply_rev = self.control_revision;
        self.last_supply_flags = supply_flags;

        let sea_control_cache: BTreeMap<String, bool> = self
            .divisions
            .values()
            .map(|d| d.owner_tag.clone())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .map(|tag| {
                let has_sup = self.last_supply_flags.get(&tag).copied().unwrap_or(false);
                (tag.clone(), has_sup && self.has_sea_control(&tag))
            })
            .collect();

        for div in self.divisions.values_mut() {
            div.in_supply = if div.is_embarked {
                sea_control_cache
                    .get(&div.owner_tag)
                    .copied()
                    .unwrap_or(false)
            } else {
                self.supplied_provinces.contains(&div.province_id)
            };
        }
    }

    /// Runs one deterministic hourly military tick: spawns, daily upkeep/attrition, movement, battles.
    pub fn step_hour(
        &mut self,
        clock: &SimClock,
        graph: &ProvinceGraph,
        economy: &mut EconomyState,
        rng: &mut SimRng,
    ) {
        self.step_hour_with_context(clock, graph, economy, rng, None, &BTreeMap::new());
    }

    pub fn step_hour_with_context(
        &mut self,
        clock: &SimClock,
        graph: &ProvinceGraph,
        economy: &mut EconomyState,
        rng: &mut SimRng,
        diplomacy: Option<&crate::diplomacy::DiplomacyState>,
        tech_mods: &BTreeMap<String, crate::tech::TechModifiers>,
    ) {
        let empty = BTreeMap::new();
        let mut ignored = BTreeSet::new();
        self.step_hour_with_command(
            clock,
            graph,
            economy,
            rng,
            diplomacy,
            tech_mods,
            &empty,
            &mut ignored,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step_hour_with_command(
        &mut self,
        clock: &SimClock,
        graph: &ProvinceGraph,
        economy: &mut EconomyState,
        rng: &mut SimRng,
        diplomacy: Option<&crate::diplomacy::DiplomacyState>,
        tech_mods: &BTreeMap<String, crate::tech::TechModifiers>,
        cmd_bonuses: &BTreeMap<u64, crate::command::DivisionCommandBonus>,
        active_battle_divs: &mut BTreeSet<u64>,
    ) {
        self.step_hour_full(
            clock,
            graph,
            economy,
            rng,
            diplomacy,
            tech_mods,
            cmd_bonuses,
            None,
            active_battle_divs,
            None,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn step_hour_full(
        &mut self,
        clock: &SimClock,
        graph: &ProvinceGraph,
        economy: &mut EconomyState,
        rng: &mut SimRng,
        diplomacy: Option<&crate::diplomacy::DiplomacyState>,
        tech_mods: &BTreeMap<String, crate::tech::TechModifiers>,
        cmd_bonuses: &BTreeMap<u64, crate::command::DivisionCommandBonus>,
        templates: Option<&crate::templates::TemplateState>,
        active_battle_divs: &mut BTreeSet<u64>,
        mut stats: Option<&mut crate::stats::CampaignStats>,
        air: Option<&crate::air::AirState>,
    ) {
        let Some(cfg) = self.config.clone() else {
            return;
        };

        // 1. Drain completed unit orders and naval port upgrades from production queue.
        let pending = std::mem::take(&mut economy.pending_spawns);
        for (owner, unit_type, target) in pending {
            self.spawn_division(&owner, &unit_type, target);
        }

        let mut need_supply_recompute = false;
        let mut need_dockyard_recompute = std::mem::take(&mut economy.pending_port_recompute);

        // 2. Daily upkeep, dirty-checked supply recalculation, and out-of-supply attrition at 00:00.
        if clock.date.hour == 0 {
            let mut sup_cost: BTreeMap<String, SimFixed> = BTreeMap::new();
            let mut oil_cost: BTreeMap<String, SimFixed> = BTreeMap::new();
            for div in self.divisions.values() {
                if let Some(ts) =
                    templates.and_then(|t| t.effective_stats_for(&div.owner_tag, &div.unit_type))
                {
                    *sup_cost.entry(div.owner_tag.clone()).or_default() +=
                        SimFixed::from_num(ts.supply_per_day_tenths) / 10;
                    *oil_cost.entry(div.owner_tag.clone()).or_default() +=
                        SimFixed::from_num(ts.oil_per_day_tenths) / 10;
                } else if let Some(ut) = cfg.unit_type(&div.unit_type) {
                    *sup_cost.entry(div.owner_tag.clone()).or_default() +=
                        SimFixed::from_num(ut.supply_per_day_tenths) / 10;
                    *oil_cost.entry(div.owner_tag.clone()).or_default() +=
                        SimFixed::from_num(ut.oil_per_day_tenths) / 10;
                }
            }
            for (tag, cost) in sup_cost {
                if let Some(ce) = economy.countries.get_mut(&tag) {
                    ce.stockpile.supplies = (ce.stockpile.supplies - cost).max(SimFixed::ZERO);
                }
            }
            for (tag, cost) in oil_cost {
                if let Some(ce) = economy.countries.get_mut(&tag) {
                    ce.stockpile.oil = (ce.stockpile.oil - cost).max(SimFixed::ZERO);
                }
            }

            let supply_dirty = self.last_supply_rev != self.control_revision
                || economy.countries.len() != self.last_supply_flags.len()
                || economy.countries.iter().any(|(tag, ce)| {
                    self.last_supply_flags.get(tag).copied()
                        != Some(ce.stockpile.supplies > SimFixed::ZERO)
                });
            if supply_dirty {
                self.recompute_supply(graph, economy);
            }

            let attr = SimFixed::from_num(cfg.out_of_supply_attrition_tenths) / 10;
            let mut destroyed = Vec::new();
            for div in self.divisions.values_mut() {
                if !div.in_supply {
                    div.strength = (div.strength - attr).max(SimFixed::ZERO);
                    if div.strength <= SimFixed::ZERO {
                        destroyed.push(div.id);
                    }
                }
            }
            for id in destroyed {
                self.remove_division(id);
            }
        }

        // 3. Advance idle divisions (org recovery and entrenchment) and moving divisions.
        let org_regen = SimFixed::from_num(cfg.org_regen_per_hour_tenths) / 10;
        let div_ids: Vec<u64> = self.divisions.keys().copied().collect();

        for div_id in div_ids {
            let Some(div_snap) = self.divisions.get(&div_id).cloned() else {
                continue;
            };
            if div_snap.in_combat {
                continue;
            }
            let Some(ut) = cfg.unit_type(&div_snap.unit_type) else {
                continue;
            };

            let div_tech = tech_mods
                .get(&div_snap.owner_tag)
                .copied()
                .unwrap_or_default();
            if div_snap.path.is_empty() {
                let max_org = SimFixed::from_num(ut.max_org + u32::from(div_tech.org_bonus_flat));
                if let Some(div) = self.divisions.get_mut(&div_id) {
                    if div.in_supply {
                        div.org = (div.org + org_regen).min(max_org);
                    }
                    if !div.is_embarked {
                        div.entrenchment = (div.entrenchment + SimFixed::from_num(1) / 10)
                            .min(SimFixed::from_num(10));
                    }
                }
                continue;
            }

            let next_pid = div_snap.path[0];
            if !self.is_passable_for_with_dip(&div_snap.owner_tag, next_pid, diplomacy) {
                self.cancel_move(&[div_id]);
                continue;
            }

            let next_kind = self
                .province_nav
                .get(&next_pid)
                .map(|n| n.kind)
                .unwrap_or(ProvinceKind::Land);
            let next_ctrl = self.controllers.get(&next_pid).cloned();
            let is_enemy_land = next_kind == ProvinceKind::Land
                && next_ctrl
                    .as_deref()
                    .is_some_and(|c| self.are_at_war(&div_snap.owner_tag, c));

            // Check if entering defended enemy land triggers or joins a battle.
            if is_enemy_land {
                let defender_tag = next_ctrl.unwrap_or_default();
                let defender_ids: Vec<u64> = self
                    .divisions
                    .values()
                    .filter(|d| {
                        d.province_id == next_pid
                            && self.are_at_war(&div_snap.owner_tag, &d.owner_tag)
                    })
                    .map(|d| d.id)
                    .collect();

                if !defender_ids.is_empty() {
                    let is_amphib = div_snap.is_embarked;
                    let joined = match self.battles.get_mut(&next_pid) {
                        Some(battle)
                            if battle.attacker_tag == div_snap.owner_tag
                                && battle.defender_tag == defender_tag =>
                        {
                            if !battle.attacker_ids.contains(&div_id) {
                                battle.attacker_ids.push(div_id);
                            }
                            for &did in &defender_ids {
                                if !battle.defender_ids.contains(&did) {
                                    battle.defender_ids.push(did);
                                }
                            }
                            battle.is_amphibious |= is_amphib;
                            true
                        }
                        None => {
                            if let Some(st) = stats.as_deref_mut() {
                                st.record_battle_start(&div_snap.owner_tag, &defender_tag);
                            }
                            self.battles.insert(
                                next_pid,
                                Battle {
                                    province_id: next_pid,
                                    attacker_tag: div_snap.owner_tag.clone(),
                                    defender_tag,
                                    attacker_ids: vec![div_id],
                                    defender_ids: defender_ids.clone(),
                                    is_amphibious: is_amphib,
                                    hours_elapsed: 0,
                                },
                            );
                            true
                        }
                        Some(_) => false,
                    };
                    if joined {
                        if let Some(d) = self.divisions.get_mut(&div_id) {
                            d.in_combat = true;
                        }
                        for did in defender_ids {
                            if let Some(d) = self.divisions.get_mut(&did) {
                                d.in_combat = true;
                            }
                        }
                    }
                    continue;
                }
            }

            // Advance movement progress toward `next_pid`.
            let step_progress = if div_snap.in_supply {
                SimFixed::from_num(1)
            } else {
                SimFixed::from_num(1) / 2
            };
            let cmd_spd = cmd_bonuses.get(&div_id).map(|b| b.speed_pct).unwrap_or(0);
            let tmpl_spd = templates
                .and_then(|t| t.effective_stats_for(&div_snap.owner_tag, &div_snap.unit_type))
                .map(|s| s.speed_pct_bonus)
                .unwrap_or(0);
            let infra_spd = economy
                .provinces
                .get(&next_pid)
                .map(|p| u16::from(p.infra_level) * 8)
                .unwrap_or(0);
            let total_spd = div_tech
                .speed_bonus_pct
                .saturating_add(cmd_spd)
                .saturating_add(tmpl_spd)
                .saturating_add(infra_spd);
            let req = if div_snap.move_required_hours > SimFixed::ZERO {
                div_snap.move_required_hours
            } else {
                self.move_hours_for_step_with_tech(next_pid, &div_snap.unit_type, total_spd)
            };
            let new_progress = div_snap.move_progress_hours + step_progress;

            if new_progress >= req {
                let next_step_req = div_snap
                    .path
                    .get(1)
                    .map(|&p| {
                        let next_infra = economy
                            .provinces
                            .get(&p)
                            .map(|pr| u16::from(pr.infra_level) * 8)
                            .unwrap_or(0);
                        let next_spd = div_tech
                            .speed_bonus_pct
                            .saturating_add(cmd_spd)
                            .saturating_add(tmpl_spd)
                            .saturating_add(next_infra);
                        self.move_hours_for_step_with_tech(p, &div_snap.unit_type, next_spd)
                    })
                    .unwrap_or(SimFixed::ZERO);

                let embarked = next_kind == ProvinceKind::Sea;
                let has_sup = self
                    .last_supply_flags
                    .get(&div_snap.owner_tag)
                    .copied()
                    .unwrap_or(true);
                let now_in_supply = if embarked {
                    has_sup && self.has_sea_control(&div_snap.owner_tag)
                } else {
                    self.supplied_provinces.contains(&next_pid)
                };
                if let Some(div) = self.divisions.get_mut(&div_id) {
                    div.province_id = next_pid;
                    div.path.remove(0);
                    div.move_progress_hours = SimFixed::ZERO;
                    div.move_required_hours = next_step_req;
                    div.entrenchment = SimFixed::ZERO;
                    div.is_embarked = embarked;
                    div.in_supply = now_in_supply;
                }

                if is_enemy_land {
                    self.capture_province(next_pid, &div_snap.owner_tag);
                    if let Some(st) = stats.as_deref_mut() {
                        st.record_province_captured(&div_snap.owner_tag);
                    }
                    need_supply_recompute = true;
                    if self
                        .province_nav
                        .get(&next_pid)
                        .is_some_and(|n| n.is_coastal)
                    {
                        need_dockyard_recompute = true;
                    }
                }
            } else if let Some(div) = self.divisions.get_mut(&div_id) {
                div.move_progress_hours = new_progress;
                div.move_required_hours = req;
            }
        }

        // 4. Resolve active battles deterministically in ascending province_id order.
        let battle_pids: Vec<u32> = self.battles.keys().copied().collect();
        for pid in battle_pids {
            let fort_level = economy
                .provinces
                .get(&pid)
                .map(|p| p.fort_level)
                .unwrap_or(0);
            let (captured, coastal) = self.resolve_battle_hour(
                pid,
                &cfg,
                graph,
                rng,
                tech_mods,
                cmd_bonuses,
                templates,
                fort_level,
                active_battle_divs,
                stats.as_deref_mut(),
                air,
            );
            if captured {
                need_supply_recompute = true;
                if coastal {
                    need_dockyard_recompute = true;
                }
            }
        }

        if need_dockyard_recompute {
            self.recompute_dockyards_with_ports(Some(economy));
        }
        if need_supply_recompute {
            self.recompute_supply(graph, economy);
        }
    }

    fn capture_province(&mut self, pid: u32, new_controller: &str) {
        let changed = self.controllers.get(&pid).map(String::as_str) != Some(new_controller);
        if changed {
            self.controllers.insert(pid, new_controller.to_string());
            self.control_revision = self.control_revision.saturating_add(1);
        }
    }

    fn remove_division(&mut self, div_id: u64) {
        self.divisions.remove(&div_id);
        for battle in self.battles.values_mut() {
            battle.attacker_ids.retain(|&id| id != div_id);
            battle.defender_ids.retain(|&id| id != div_id);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn resolve_battle_hour(
        &mut self,
        pid: u32,
        cfg: &MilitaryConfig,
        graph: &ProvinceGraph,
        rng: &mut SimRng,
        tech_mods: &BTreeMap<String, crate::tech::TechModifiers>,
        cmd_bonuses: &BTreeMap<u64, crate::command::DivisionCommandBonus>,
        templates: Option<&crate::templates::TemplateState>,
        fort_level: u8,
        active_battle_divs: &mut BTreeSet<u64>,
        mut stats: Option<&mut crate::stats::CampaignStats>,
        air: Option<&crate::air::AirState>,
    ) -> (bool, bool) {
        let Some(mut battle) = self.battles.remove(&pid) else {
            return (false, false);
        };
        battle
            .attacker_ids
            .retain(|id| self.divisions.contains_key(id));
        battle
            .defender_ids
            .retain(|id| self.divisions.contains_key(id));

        if battle.attacker_ids.is_empty() {
            for id in &battle.defender_ids {
                if let Some(d) = self.divisions.get_mut(id) {
                    d.in_combat = false;
                }
            }
            return (false, false);
        }
        if battle.defender_ids.is_empty() {
            return self.complete_attacker_victory(battle, stats);
        }

        let nav = self
            .province_nav
            .get(&pid)
            .copied()
            .unwrap_or(ProvinceNavInfo {
                kind: ProvinceKind::Land,
                terrain: TerrainType::Plains,
                is_coastal: false,
            });
        let tmod = cfg.terrain_mod(nav.terrain);

        let avg_armor_pct = |ids: &[u64], divisions: &BTreeMap<u64, Division>| -> u32 {
            let mut sum = 0u32;
            let mut cnt = 0u32;
            for id in ids {
                if let Some(d) = divisions.get(id) {
                    let aw = templates
                        .and_then(|t| t.effective_stats_for(&d.owner_tag, &d.unit_type))
                        .map(|s| s.armor_weight_pct)
                        .or_else(|| {
                            cfg.unit_type(&d.unit_type)
                                .map(|ut| u32::from(ut.armor_weight_pct))
                        });
                    if let Some(w) = aw {
                        sum += w;
                        cnt += 1;
                    }
                }
            }
            sum.checked_div(cnt).unwrap_or(0)
        };

        let def_armor_pct = avg_armor_pct(&battle.defender_ids, &self.divisions);
        let atk_armor_pct = avg_armor_pct(&battle.attacker_ids, &self.divisions);
        let fort_mult = 100u32.saturating_sub(u32::from(fort_level) * 8).max(55);

        let mut total_atk = SimFixed::ZERO;
        for &id in &battle.attacker_ids {
            active_battle_divs.insert(id);
            if let Some(d) = self.divisions.get(&id) {
                let ut_opt = cfg.unit_type(&d.unit_type);
                let tmpl_opt =
                    templates.and_then(|t| t.effective_stats_for(&d.owner_tag, &d.unit_type));
                let max_str = ut_opt.map(|u| u.max_strength).unwrap_or(100);
                let (soft, hard) = if let Some(ts) = tmpl_opt {
                    (ts.soft_attack, ts.hard_attack)
                } else if let Some(ut) = ut_opt {
                    (ut.soft_attack, ut.hard_attack)
                } else {
                    continue;
                };
                let str_ratio = (d.strength / SimFixed::from_num(max_str))
                    .clamp(SimFixed::ZERO, SimFixed::from_num(1));
                let blended = (SimFixed::from_num(soft) * SimFixed::from_num(100 - def_armor_pct)
                    + SimFixed::from_num(hard) * SimFixed::from_num(def_armor_pct))
                    / 100;
                let tm = tech_mods.get(&d.owner_tag).copied().unwrap_or_default();
                let cb = cmd_bonuses.get(&id).copied().unwrap_or_default();
                let mut power = blended * str_ratio * SimFixed::from_num(tmod.attack_pct) / 100;
                let air_bonus = air
                    .map(|a| a.ground_support_bonus_pct(pid, &d.owner_tag))
                    .unwrap_or(0);
                let atk_bonus_pct = 100u32
                    + u32::from(tm.attack_bonus_pct)
                    + u32::from(cb.attack_pct)
                    + u32::from(cb.planning_pct)
                    + u32::from(air_bonus);
                power = power * SimFixed::from_num(atk_bonus_pct) / 100;
                if fort_level > 0 {
                    power = power * SimFixed::from_num(fort_mult) / 100;
                }
                if battle.is_amphibious {
                    power = power * SimFixed::from_num(cfg.amphibious_attack_pct) / 100;
                }
                if !d.in_supply {
                    power = power * SimFixed::from_num(cfg.out_of_supply_combat_pct) / 100;
                }
                total_atk += power;
            }
        }

        let mut total_def = SimFixed::ZERO;
        for &id in &battle.defender_ids {
            active_battle_divs.insert(id);
            if let Some(d) = self.divisions.get(&id) {
                let ut_opt = cfg.unit_type(&d.unit_type);
                let tmpl_opt =
                    templates.and_then(|t| t.effective_stats_for(&d.owner_tag, &d.unit_type));
                let max_str = ut_opt.map(|u| u.max_strength).unwrap_or(100);
                let (def_val, entr_extra) = if let Some(ts) = tmpl_opt {
                    (ts.defense, u32::from(ts.entrench_defense_bonus))
                } else if let Some(ut) = ut_opt {
                    (ut.defense, 0)
                } else {
                    continue;
                };
                let str_ratio = (d.strength / SimFixed::from_num(max_str))
                    .clamp(SimFixed::ZERO, SimFixed::from_num(1));
                // Defenders use their defense rating blended with anti-armor firepower pressure.
                let armor_pressure =
                    SimFixed::from_num(100) - SimFixed::from_num(atk_armor_pct / 4);
                let tm = tech_mods.get(&d.owner_tag).copied().unwrap_or_default();
                let cb = cmd_bonuses.get(&id).copied().unwrap_or_default();
                let mut power =
                    SimFixed::from_num(def_val) * str_ratio * SimFixed::from_num(tmod.defense_pct)
                        / 100;
                let def_bonus_pct = 100u32
                    + u32::from(tm.defense_bonus_pct)
                    + u32::from(cb.defense_pct)
                    + entr_extra;
                power = power * SimFixed::from_num(def_bonus_pct) / 100;
                power = power * armor_pressure / 100;
                let entr_mult = SimFixed::from_num(100) + d.entrenchment * 3;
                power = power * entr_mult / 100;
                if !d.in_supply {
                    power = power * SimFixed::from_num(cfg.out_of_supply_combat_pct) / 100;
                }
                total_def += power;
            }
        }

        let atk_roll = 80 + rng.next_bounded_u32(41); // 80..=120%
        let def_roll = 80 + rng.next_bounded_u32(41);
        let atk_fire = total_atk * SimFixed::from_num(atk_roll) / 100;
        let def_fire = total_def * SimFixed::from_num(def_roll) / 100;

        let def_cnt = SimFixed::from_num(battle.defender_ids.len() as u32);
        let atk_cnt = SimFixed::from_num(battle.attacker_ids.len() as u32);
        let min_dmg = SimFixed::from_num(1) / 4;

        let org_dmg_to_def = (atk_fire / (def_cnt * 12)).max(min_dmg);
        let str_dmg_to_def = org_dmg_to_def / 6;
        let org_dmg_to_atk = (def_fire / (atk_cnt * 14)).max(min_dmg);
        let str_dmg_to_atk = org_dmg_to_atk / 6;

        let mut destroyed = Vec::new();
        let mut retreating_defs = Vec::new();
        for &id in &battle.defender_ids {
            if let Some(d) = self.divisions.get_mut(&id) {
                d.org = (d.org - org_dmg_to_def).max(SimFixed::ZERO);
                d.strength = (d.strength - str_dmg_to_def).max(SimFixed::ZERO);
                if d.strength <= SimFixed::ZERO {
                    destroyed.push(id);
                } else if d.org <= SimFixed::ZERO {
                    retreating_defs.push(id);
                }
            }
        }

        let mut broken_atks = Vec::new();
        for &id in &battle.attacker_ids {
            if let Some(d) = self.divisions.get_mut(&id) {
                d.org = (d.org - org_dmg_to_atk).max(SimFixed::ZERO);
                d.strength = (d.strength - str_dmg_to_atk).max(SimFixed::ZERO);
                if d.strength <= SimFixed::ZERO {
                    destroyed.push(id);
                } else if d.org <= SimFixed::ZERO {
                    broken_atks.push(id);
                }
            }
        }

        battle.hours_elapsed = battle.hours_elapsed.saturating_add(1);

        for id in destroyed {
            if let Some(d) = self.divisions.remove(&id)
                && let Some(st) = stats.as_deref_mut()
            {
                let killer = if battle.attacker_ids.contains(&id) {
                    Some(battle.defender_tag.as_str())
                } else {
                    Some(battle.attacker_tag.as_str())
                };
                st.record_division_lost(&d.owner_tag, killer);
            }
            battle.attacker_ids.retain(|&x| x != id);
            battle.defender_ids.retain(|&x| x != id);
        }

        for id in broken_atks {
            battle.attacker_ids.retain(|&x| x != id);
            if let Some(d) = self.divisions.get_mut(&id) {
                d.in_combat = false;
                d.path.clear();
                d.move_progress_hours = SimFixed::ZERO;
                d.move_required_hours = SimFixed::ZERO;
            }
        }

        for id in retreating_defs {
            battle.defender_ids.retain(|&x| x != id);
            let owner = self
                .divisions
                .get(&id)
                .map(|d| d.owner_tag.clone())
                .unwrap_or_default();
            // Lowest-ID adjacent friendly land province without hostile divisions.
            let retreat_pid = graph
                .neighbors(ProvinceId(pid))
                .iter()
                .map(|n| n.0)
                .find(|&nb| {
                    self.province_nav
                        .get(&nb)
                        .is_some_and(|n| n.kind == ProvinceKind::Land)
                        && self.controllers.get(&nb).map(String::as_str) == Some(owner.as_str())
                        && !self
                            .divisions
                            .values()
                            .any(|d| d.province_id == nb && self.are_at_war(&owner, &d.owner_tag))
                });
            if let Some(dest) = retreat_pid {
                if let Some(d) = self.divisions.get_mut(&id) {
                    d.province_id = dest;
                    d.path.clear();
                    d.move_progress_hours = SimFixed::ZERO;
                    d.move_required_hours = SimFixed::ZERO;
                    d.in_combat = false;
                    d.entrenchment = SimFixed::ZERO;
                    d.org = SimFixed::from_num(1);
                }
            } else {
                // Encircled: no safe friendly adjacent land province, division surrenders/destroyed.
                if let Some(d) = self.divisions.remove(&id)
                    && let Some(st) = stats.as_deref_mut()
                {
                    st.record_division_lost(&d.owner_tag, Some(battle.attacker_tag.as_str()));
                }
            }
        }

        if battle.defender_ids.is_empty() && !battle.attacker_ids.is_empty() {
            return self.complete_attacker_victory(battle, stats);
        }
        if battle.attacker_ids.is_empty() {
            for id in battle.defender_ids {
                if let Some(d) = self.divisions.get_mut(&id) {
                    d.in_combat = false;
                }
            }
            return (false, false);
        }

        self.battles.insert(pid, battle);
        (false, false)
    }

    fn complete_attacker_victory(
        &mut self,
        battle: Battle,
        stats: Option<&mut crate::stats::CampaignStats>,
    ) -> (bool, bool) {
        let pid = battle.province_id;
        self.capture_province(pid, &battle.attacker_tag);
        if let Some(st) = stats {
            st.record_province_captured(&battle.attacker_tag);
        }
        let coastal = self.province_nav.get(&pid).is_some_and(|n| n.is_coastal);

        for id in battle.attacker_ids {
            if let Some(d) = self.divisions.get_mut(&id) {
                d.province_id = pid;
                d.is_embarked = false;
                d.in_combat = false;
                d.entrenchment = SimFixed::ZERO;
                d.move_progress_hours = SimFixed::ZERO;
                if d.path.first().copied() == Some(pid) {
                    d.path.remove(0);
                }
                // Recomputed lazily on the next hour with active tech speed bonuses.
                d.move_required_hours = SimFixed::ZERO;
            }
        }
        (true, coastal)
    }
}

/// Fixed-order ECS system running every simulation hour after `daily_economy_system`.
#[allow(clippy::too_many_arguments)]
pub fn hourly_military_system(
    clock: Res<SimClock>,
    graph: Res<ProvinceGraph>,
    diplomacy: Res<crate::diplomacy::DiplomacyState>,
    tech: Res<crate::tech::TechState>,
    air: Res<crate::air::AirState>,
    mut command: ResMut<crate::command::CommandState>,
    mut templates: ResMut<crate::templates::TemplateState>,
    mut stats: ResMut<crate::stats::CampaignStats>,
    mut economy: ResMut<EconomyState>,
    mut military: ResMut<MilitaryState>,
    mut rng: ResMut<SimRng>,
) {
    let mods = tech.all_modifiers();
    let cmd_bonuses = command.build_division_bonuses(&military);
    let mut active_battle_divs = BTreeSet::new();
    military.step_hour_full(
        &clock,
        &graph,
        &mut economy,
        &mut rng,
        Some(&diplomacy),
        &mods,
        &cmd_bonuses,
        Some(&templates),
        &mut active_battle_divs,
        Some(&mut stats),
        Some(&air),
    );
    command.award_battle_xp(&active_battle_divs, 2);
    if !active_battle_divs.is_empty() {
        let active_tags: BTreeSet<String> = active_battle_divs
            .iter()
            .filter_map(|id| military.divisions.get(id).map(|d| d.owner_tag.clone()))
            .collect();
        templates.grant_army_xp(&active_tags, 1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoc_data::config::GameConfig;
    use hoc_data::economy::EconomyConfig;
    use hoc_data::map::{CountryMeta, ProvinceMeta};

    use crate::SimWorld;

    fn make_mini_world() -> (WorldMapData, EconomyConfig, MilitaryConfig) {
        let map = WorldMapData {
            map_width: 64,
            map_height: 32,
            projection: "miller".to_string(),
            countries: vec![
                CountryMeta {
                    tag: "AAA".to_string(),
                    name: "Alpha".to_string(),
                    color: [180, 60, 60],
                    capital_province: Some(1),
                    is_major: true,
                },
                CountryMeta {
                    tag: "BBB".to_string(),
                    name: "Beta".to_string(),
                    color: [60, 60, 180],
                    capital_province: Some(4),
                    is_major: false,
                },
            ],
            provinces: vec![
                ProvinceMeta {
                    id: 1,
                    rgb: [1, 0, 0],
                    name: "Alpha Capital".to_string(),
                    kind: ProvinceKind::Land,
                    terrain: TerrainType::Plains,
                    owner_tag: Some("AAA".to_string()),
                    centroid: [10, 16],
                    pixel_count: 50,
                    is_coastal: true,
                    is_capital: true,
                    victory_points: 10,
                    neighbors: vec![2, 5],
                },
                ProvinceMeta {
                    id: 2,
                    rgb: [2, 0, 0],
                    name: "Alpha Border".to_string(),
                    kind: ProvinceKind::Land,
                    terrain: TerrainType::Plains,
                    owner_tag: Some("AAA".to_string()),
                    centroid: [20, 16],
                    pixel_count: 50,
                    is_coastal: false,
                    is_capital: false,
                    victory_points: 0,
                    neighbors: vec![1, 3],
                },
                ProvinceMeta {
                    id: 3,
                    rgb: [3, 0, 0],
                    name: "Beta Border".to_string(),
                    kind: ProvinceKind::Land,
                    terrain: TerrainType::Plains,
                    owner_tag: Some("BBB".to_string()),
                    centroid: [30, 16],
                    pixel_count: 50,
                    is_coastal: false,
                    is_capital: false,
                    victory_points: 0,
                    neighbors: vec![2, 4],
                },
                ProvinceMeta {
                    id: 4,
                    rgb: [4, 0, 0],
                    name: "Beta Capital".to_string(),
                    kind: ProvinceKind::Land,
                    terrain: TerrainType::Plains,
                    owner_tag: Some("BBB".to_string()),
                    centroid: [40, 16],
                    pixel_count: 50,
                    is_coastal: true,
                    is_capital: true,
                    victory_points: 5,
                    neighbors: vec![3, 5],
                },
                ProvinceMeta {
                    id: 5,
                    rgb: [5, 0, 0],
                    name: "Narrow Sea".to_string(),
                    kind: ProvinceKind::Sea,
                    terrain: TerrainType::Ocean,
                    owner_tag: None,
                    centroid: [25, 24],
                    pixel_count: 100,
                    is_coastal: false,
                    is_capital: false,
                    victory_points: 0,
                    neighbors: vec![1, 4],
                },
            ],
        };
        let econ_cfg =
            EconomyConfig::from_ron_str(include_str!("../../../assets/data/economy_config.ron"))
                .expect("valid economy_config.ron");
        let mil_cfg =
            MilitaryConfig::from_ron_str(include_str!("../../../assets/data/military_config.ron"))
                .expect("valid military_config.ron");
        (map, econ_cfg, mil_cfg)
    }

    #[test]
    fn initializes_starting_oob_on_world_map() {
        let map = WorldMapData::from_ron_str(include_str!("../../../assets/map/world_map.ron"))
            .expect("valid world_map.ron");
        let econ_cfg =
            EconomyConfig::from_ron_str(include_str!("../../../assets/data/economy_config.ron"))
                .expect("valid economy_config.ron");
        let mil_cfg =
            MilitaryConfig::from_ron_str(include_str!("../../../assets/data/military_config.ron"))
                .expect("valid military_config.ron");

        let graph = ProvinceGraph::from_world_map(&map);
        let econ = EconomyState::initialize_from_map(&map, &econ_cfg);
        let mil = MilitaryState::initialize_from_map(&map, &mil_cfg, &graph, &econ);

        assert_eq!(mil.divisions_for_country("GER"), 14);
        assert_eq!(mil.divisions_for_country("POL"), 7);
        assert_eq!(mil.divisions_for_country("MAN"), 3);
        assert_eq!(mil.divisions_for_country("MEN"), 1);
        assert!(mil.supplied_provinces.len() > 100);
        assert!(mil.divisions.values().all(|d| d.in_supply));
    }

    #[test]
    fn land_movement_and_undefended_capture() {
        let game_cfg =
            GameConfig::from_ron_str(include_str!("../../../assets/data/game_config.ron"))
                .expect("valid game_config.ron");
        let (map, econ_cfg, mil_cfg) = make_mini_world();
        let mut sim = SimWorld::new(&game_cfg, 100);
        sim.initialize_world(&map, &econ_cfg, &mil_cfg);

        let div_id = sim
            .military_mut()
            .spawn_division("AAA", "infantry_div", Some(2))
            .expect("spawn AAA");
        // Cannot enter foreign land during peace.
        let ordered_peace = {
            let graph = sim.province_graph().clone();
            sim.military_mut().order_move(&[div_id], 3, &graph)
        };
        assert_eq!(ordered_peace, 0);

        // Declare war and march into undefended province 3.
        sim.military_mut().declare_war("AAA", "BBB");
        let ordered_war = {
            let graph = sim.province_graph().clone();
            sim.military_mut().order_move(&[div_id], 3, &graph)
        };
        assert_eq!(ordered_war, 1);

        sim.step_hours(40);
        assert_eq!(sim.military().divisions[&div_id].province_id, 3);
        assert_eq!(sim.military().controllers[&3], "AAA");
    }

    #[test]
    fn combat_defeats_and_destroys_encircled_defender() {
        let game_cfg =
            GameConfig::from_ron_str(include_str!("../../../assets/data/game_config.ron"))
                .expect("valid game_config.ron");
        let (mut map, econ_cfg, mil_cfg) = make_mini_world();
        // Disconnect province 3 from 4 so defender on 3 is completely encircled.
        map.provinces[2].neighbors = vec![2];
        map.provinces[3].neighbors = vec![5];

        let mut sim = SimWorld::new(&game_cfg, 777);
        sim.initialize_world(&map, &econ_cfg, &mil_cfg);
        sim.military_mut().declare_war("AAA", "BBB");

        let atk1 = sim
            .military_mut()
            .spawn_division("AAA", "armor_div", Some(2))
            .unwrap();
        let atk2 = sim
            .military_mut()
            .spawn_division("AAA", "armor_div", Some(2))
            .unwrap();
        let atk3 = sim
            .military_mut()
            .spawn_division("AAA", "infantry_div", Some(2))
            .unwrap();
        let def = sim
            .military_mut()
            .spawn_division("BBB", "infantry_div", Some(3))
            .unwrap();

        let graph = sim.province_graph().clone();
        sim.military_mut()
            .order_move(&[atk1, atk2, atk3], 3, &graph);

        sim.step_hours(120);
        assert!(
            !sim.military().divisions.contains_key(&def),
            "encircled defeated defender must be destroyed"
        );
        assert_eq!(sim.military().controllers[&3], "AAA");
    }

    #[test]
    fn sea_transport_and_amphibious_penalty() {
        let game_cfg =
            GameConfig::from_ron_str(include_str!("../../../assets/data/game_config.ron"))
                .expect("valid game_config.ron");
        let (mut map, econ_cfg, mil_cfg) = make_mini_world();
        // Force sea-only route between 1 and 4 by cutting land link 2-3.
        map.provinces[1].neighbors = vec![1];
        map.provinces[2].neighbors = vec![4];

        let mut sim = SimWorld::new(&game_cfg, 202);
        sim.initialize_world(&map, &econ_cfg, &mil_cfg);
        sim.military_mut().declare_war("AAA", "BBB");

        let atk = sim
            .military_mut()
            .spawn_division("AAA", "infantry_div", Some(1))
            .unwrap();
        let _def = sim
            .military_mut()
            .spawn_division("BBB", "infantry_div", Some(4))
            .unwrap();

        let graph = sim.province_graph().clone();
        assert_eq!(sim.military_mut().order_move(&[atk], 4, &graph), 1);

        // Advance until embarked in sea zone 5.
        sim.step_hours(35);
        assert_eq!(sim.military().divisions[&atk].province_id, 5);
        assert!(sim.military().divisions[&atk].is_embarked);

        // Advance until amphibious battle starts on province 4 (immediately upon peeking next enemy land).
        sim.step_hours(1);
        let battle = sim
            .military()
            .battles
            .get(&4)
            .expect("amphibious battle must start on province 4");
        assert!(battle.is_amphibious);

        // Amphibious penalty (45%) ensures a single attacker cannot dislodge an equal defender.
        sim.step_hours(60);
        assert_eq!(sim.military().controllers[&4], "BBB");
    }

    #[test]
    fn supply_cutoff_causes_attrition() {
        let game_cfg =
            GameConfig::from_ron_str(include_str!("../../../assets/data/game_config.ron"))
                .expect("valid game_config.ron");
        let (mut map, econ_cfg, mil_cfg) = make_mini_world();
        // Isolate province 3 from Beta's capital (4) and sea.
        map.provinces[2].neighbors = vec![2];
        map.provinces[3].neighbors = vec![5];

        let mut sim = SimWorld::new(&game_cfg, 55);
        sim.initialize_world(&map, &econ_cfg, &mil_cfg);
        let def = sim
            .military_mut()
            .spawn_division("BBB", "infantry_div", Some(3))
            .unwrap();

        let graph = sim.province_graph().clone();
        let econ = sim.economy().clone();
        sim.military_mut().recompute_supply(&graph, &econ);
        assert!(!sim.military().divisions[&def].in_supply);

        let before = sim.military().divisions[&def].strength;
        sim.step_hours(72); // 3 daily ticks
        let after = sim.military().divisions[&def].strength;
        assert!(after < before, "out-of-supply unit must suffer attrition");
    }

    #[test]
    fn production_completion_spawns_real_division() {
        let game_cfg =
            GameConfig::from_ron_str(include_str!("../../../assets/data/game_config.ron"))
                .expect("valid game_config.ron");
        let (map, econ_cfg, mil_cfg) = make_mini_world();
        let mut sim = SimWorld::new(&game_cfg, 999);
        sim.initialize_world(&map, &econ_cfg, &mil_cfg);
        if let Some(ce) = sim.economy_mut().countries.get_mut("AAA") {
            ce.ic_bonus = 20;
            ce.resource_bonus.energy = SimFixed::from_num(200);
            ce.resource_bonus.metal = SimFixed::from_num(100);
            ce.resource_bonus.rares = SimFixed::from_num(50);
            ce.set_ic_shares(10, 80, 10);
        }
        sim.economy_mut()
            .enqueue_production("AAA", "infantry_div", Some(1))
            .expect("enqueue infantry");
        assert_eq!(sim.military().divisions_for_country("AAA"), 0);

        sim.step_hours(24 * 30);
        assert!(
            sim.military().divisions_for_country("AAA") >= 1,
            "completed production must spawn a real division"
        );
    }
}
