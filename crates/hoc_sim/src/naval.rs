use std::collections::BTreeMap;

use bevy_ecs::prelude::Resource;
use hoc_data::map::ProvinceKind;
use hoc_data::naval::{NavalConfig, ShipKind};
use serde::{Deserialize, Serialize};

use crate::economy::EconomyState;
use crate::graph::{ProvinceGraph, ProvinceId};
use crate::math::SimFixed;
use crate::military::MilitaryState;

/// Operational mission assigned to a naval warship.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NavalMission {
    Dock,
    Patrol,
    Strike,
    ConvoyRaid,
}

impl NavalMission {
    pub const ALL: [NavalMission; 4] = [
        NavalMission::Dock,
        NavalMission::Patrol,
        NavalMission::Strike,
        NavalMission::ConvoyRaid,
    ];

    pub fn loc_key(self) -> &'static str {
        match self {
            NavalMission::Dock => "nav-mis-dock",
            NavalMission::Patrol => "nav-mis-patrol",
            NavalMission::Strike => "nav-mis-strike",
            NavalMission::ConvoyRaid => "nav-mis-raid",
        }
    }

    pub fn next(self) -> Self {
        match self {
            NavalMission::Dock => NavalMission::Patrol,
            NavalMission::Patrol => NavalMission::Strike,
            NavalMission::Strike => NavalMission::ConvoyRaid,
            NavalMission::ConvoyRaid => NavalMission::Dock,
        }
    }
}

/// One deterministic warship stationed or operating in a sea zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipState {
    pub id: u64,
    pub owner_tag: String,
    pub kind: ShipKind,
    pub name: String,
    pub sea_zone: u32,
    pub mission: NavalMission,
    pub hp: SimFixed,
    pub org: SimFixed,
}

/// Authoritative deterministic naval warfare state stored in the ECS world.
#[derive(Debug, Clone, PartialEq, Eq, Default, Resource, Serialize, Deserialize)]
pub struct NavalState {
    pub config: Option<NavalConfig>,
    pub ships: BTreeMap<u64, ShipState>,
    pub next_ship_id: u64,
    /// Dominant sea-zone control `(owner_tag, power_share_pct)`.
    pub sea_control: BTreeMap<u32, (String, u16)>,
    pub ships_sunk: BTreeMap<String, u32>,
    pub total_naval_battles: u64,
    pub total_convoy_raids: u64,
}

impl NavalState {
    pub fn initialize_from_map(
        config: &NavalConfig,
        military: &MilitaryState,
        graph: &ProvinceGraph,
    ) -> Self {
        let mut state = Self {
            config: Some(config.clone()),
            ships: BTreeMap::new(),
            next_ship_id: 1,
            sea_control: BTreeMap::new(),
            ships_sunk: BTreeMap::new(),
            total_naval_battles: 0,
            total_convoy_raids: 0,
        };
        let fallback_sea = military
            .province_nav
            .iter()
            .find(|(_, info)| info.kind == ProvinceKind::Sea)
            .map(|(&pid, _)| pid)
            .unwrap_or(1);

        for (tag, list) in &config.starting_fleets {
            let home_sea = find_home_sea_zone(tag, military, graph).unwrap_or(fallback_sea);
            for &(kind, count) in list {
                for _ in 0..count {
                    state.spawn_ship(tag, kind, home_sea);
                }
            }
        }
        state
    }

    pub fn spawn_ship(&mut self, owner_tag: &str, kind: ShipKind, sea_zone: u32) -> u64 {
        let max_hp = self
            .config
            .as_ref()
            .and_then(|c| c.ship_def(kind))
            .map(|d| d.max_hp)
            .unwrap_or(80);
        let id = self.next_ship_id.max(1);
        self.next_ship_id = id + 1;
        let mission = match kind {
            ShipKind::Submarine => NavalMission::ConvoyRaid,
            ShipKind::Destroyer | ShipKind::Cruiser => NavalMission::Patrol,
            ShipKind::Battleship | ShipKind::Carrier => NavalMission::Strike,
        };
        self.ships.insert(
            id,
            ShipState {
                id,
                owner_tag: owner_tag.to_string(),
                kind,
                name: format!("{} {id}", kind.short_code()),
                sea_zone,
                mission,
                hp: SimFixed::from_num(max_hp),
                org: SimFixed::from_num(70),
            },
        );
        id
    }

    pub fn ships_for_country(&self, tag: &str) -> u32 {
        self.ships.values().filter(|s| s.owner_tag == tag).count() as u32
    }

    pub fn set_mission(
        &mut self,
        ship_id: u64,
        mission: NavalMission,
        sea_zone: Option<u32>,
    ) -> bool {
        let Some(s) = self.ships.get_mut(&ship_id) else {
            return false;
        };
        s.mission = mission;
        if let Some(z) = sea_zone {
            s.sea_zone = z;
        }
        true
    }

    /// Deterministically assigns AI fleets to patrol or contest enemy sea zones.
    pub fn assign_ai_missions(
        &mut self,
        player_tag: &str,
        military: &MilitaryState,
        graph: &ProvinceGraph,
    ) {
        let ship_ids: Vec<u64> = self.ships.keys().copied().collect();
        for id in ship_ids {
            let Some((owner, kind)) = self.ships.get(&id).map(|s| (s.owner_tag.clone(), s.kind))
            else {
                continue;
            };
            if owner == player_tag {
                continue;
            }
            let enemies = military.wars_for(&owner);
            if enemies.is_empty() {
                continue;
            }
            let target_sea = enemies
                .iter()
                .find_map(|e| find_home_sea_zone(e, military, graph));
            if let Some(s) = self.ships.get_mut(&id) {
                s.mission = match kind {
                    ShipKind::Submarine => NavalMission::ConvoyRaid,
                    ShipKind::Destroyer => NavalMission::Patrol,
                    ShipKind::Cruiser | ShipKind::Battleship | ShipKind::Carrier => {
                        NavalMission::Strike
                    }
                };
                if let Some(z) = target_sea {
                    s.sea_zone = z;
                }
            }
        }
    }

    /// Drains newly built ships, consumes fuel, resolves sea-zone engagements and convoy raids.
    pub fn step_daily(
        &mut self,
        economy: &mut EconomyState,
        military: &MilitaryState,
        graph: &ProvinceGraph,
    ) {
        let Some(cfg) = self.config.clone() else {
            return;
        };
        let fallback_sea = military
            .province_nav
            .iter()
            .find(|(_, info)| info.kind == ProvinceKind::Sea)
            .map(|(&pid, _)| pid)
            .unwrap_or(1);

        let pending = std::mem::take(&mut economy.pending_naval_spawns);
        for (owner, item_id, _) in pending {
            if let Some(kind) = ShipKind::from_production_item(&item_id) {
                let home = find_home_sea_zone(&owner, military, graph).unwrap_or(fallback_sea);
                self.spawn_ship(&owner, kind, home);
            }
        }

        // Fuel consumption & dock repair/reorg.
        let mut oil_used: BTreeMap<String, SimFixed> = BTreeMap::new();
        for s in self.ships.values() {
            if s.mission != NavalMission::Dock
                && let Some(def) = cfg.ship_def(s.kind)
            {
                *oil_used.entry(s.owner_tag.clone()).or_default() +=
                    SimFixed::from_num(def.oil_per_day);
            }
        }
        let mut has_oil: BTreeMap<String, bool> = BTreeMap::new();
        for (tag, cost) in oil_used {
            if let Some(ce) = economy.countries.get_mut(&tag) {
                let enough = ce.stockpile.oil >= cost;
                has_oil.insert(tag, enough);
                ce.stockpile.oil = (ce.stockpile.oil - cost).max(SimFixed::ZERO);
            }
        }
        for s in self.ships.values_mut() {
            let max_hp = cfg
                .ship_def(s.kind)
                .map(|d| SimFixed::from_num(d.max_hp))
                .unwrap_or(SimFixed::from_num(80));
            let fueled = has_oil.get(&s.owner_tag).copied().unwrap_or(true);
            if s.mission == NavalMission::Dock {
                s.hp = (s.hp + SimFixed::from_num(4)).min(max_hp);
                s.org = (s.org + SimFixed::from_num(6)).min(SimFixed::from_num(100));
            } else if fueled {
                s.org = (s.org + SimFixed::from_num(2)).min(SimFixed::from_num(100));
            } else {
                s.org = (s.org - SimFixed::from_num(3)).max(SimFixed::ZERO);
            }
        }

        // Group active warships by sea zone.
        let mut by_zone: BTreeMap<u32, Vec<u64>> = BTreeMap::new();
        for s in self.ships.values() {
            if s.mission != NavalMission::Dock && s.org >= SimFixed::from_num(5) {
                by_zone.entry(s.sea_zone).or_default().push(s.id);
            }
        }

        self.sea_control.clear();
        let mut sunk = Vec::new();
        for (zone, ids) in by_zone {
            let mut pow_by_tag: BTreeMap<String, u32> = BTreeMap::new();
            for &id in &ids {
                if let Some(s) = self.ships.get(&id)
                    && let Some(def) = cfg.ship_def(s.kind)
                {
                    let ratio = (s.hp / SimFixed::from_num(def.max_hp))
                        .clamp(SimFixed::ZERO, SimFixed::from_num(1));
                    let p = (SimFixed::from_num(def.surface_attack + def.torpedo_attack) * ratio)
                        .to_num::<u32>();
                    *pow_by_tag.entry(s.owner_tag.clone()).or_default() += p;
                }
            }
            if let Some((best_tag, best_pow)) = pow_by_tag
                .iter()
                .max_by_key(|(t, p)| (**p, std::cmp::Reverse(t.as_str())))
            {
                let total_pow: u32 = pow_by_tag.values().sum();
                let share = best_pow
                    .saturating_mul(100)
                    .checked_div(total_pow)
                    .unwrap_or(0)
                    .min(100) as u16;
                self.sea_control.insert(zone, (best_tag.clone(), share));
            }

            let mut zone_had_battle = false;
            let mut dmg_to_ship: BTreeMap<u64, SimFixed> = BTreeMap::new();
            for &id in &ids {
                let Some(s) = self.ships.get(&id) else {
                    continue;
                };
                let enemy_atk: u32 = pow_by_tag
                    .iter()
                    .filter(|(other, _)| military.are_at_war(&s.owner_tag, other))
                    .map(|(_, p)| *p)
                    .sum();
                if enemy_atk > 0 {
                    zone_had_battle = true;
                    let armor = cfg
                        .ship_def(s.kind)
                        .map(|d| u32::from(d.armor))
                        .unwrap_or(6)
                        .max(1);
                    let raw = (enemy_atk / 3).saturating_mul(8) / armor;
                    *dmg_to_ship.entry(id).or_default() += SimFixed::from_num(raw.clamp(2, 24));
                }

                // Convoy raiding hits enemy supplies and oil stocks.
                if s.mission == NavalMission::ConvoyRaid
                    && let Some(def) = cfg.ship_def(s.kind)
                    && def.convoy_raid > 0
                {
                    let enemies = military.wars_for(&s.owner_tag);
                    if let Some(target_tag) = enemies.first()
                        && let Some(ce) = economy.countries.get_mut(target_tag)
                    {
                        ce.stockpile.supplies = (ce.stockpile.supplies
                            - SimFixed::from_num(def.convoy_raid / 2 + 1))
                        .max(SimFixed::ZERO);
                        ce.stockpile.oil = (ce.stockpile.oil
                            - SimFixed::from_num(def.convoy_raid / 4 + 1))
                        .max(SimFixed::ZERO);
                        self.total_convoy_raids = self.total_convoy_raids.saturating_add(1);
                    }
                }
            }
            if zone_had_battle {
                self.total_naval_battles = self.total_naval_battles.saturating_add(1);
            }

            for (id, dmg) in dmg_to_ship {
                if let Some(s) = self.ships.get_mut(&id) {
                    s.hp = (s.hp - dmg).max(SimFixed::ZERO);
                    s.org = (s.org - dmg / 2).max(SimFixed::ZERO);
                    if s.hp <= SimFixed::ZERO {
                        sunk.push(id);
                    }
                }
            }
        }

        for id in sunk {
            if let Some(s) = self.ships.remove(&id) {
                *self.ships_sunk.entry(s.owner_tag).or_default() += 1;
            }
        }
    }
}

fn find_home_sea_zone(tag: &str, military: &MilitaryState, graph: &ProvinceGraph) -> Option<u32> {
    for (&pid, ctrl) in &military.controllers {
        if ctrl != tag {
            continue;
        }
        if !military
            .province_nav
            .get(&pid)
            .is_some_and(|n| n.is_coastal)
        {
            continue;
        }
        for nb in graph.neighbors(ProvinceId(pid)) {
            if military
                .province_nav
                .get(&nb.0)
                .is_some_and(|n| n.kind == ProvinceKind::Sea)
            {
                return Some(nb.0);
            }
        }
    }
    None
}
