use std::collections::BTreeMap;

use bevy_ecs::prelude::Resource;
use hoc_data::air::{AirConfig, AirWingKind};
use serde::{Deserialize, Serialize};

use crate::economy::EconomyState;
use crate::math::SimFixed;
use crate::military::MilitaryState;

/// Operational mission assigned to an air wing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AirMission {
    Standby,
    AirSuperiority,
    GroundSupport,
    StrategicBombing,
}

impl AirMission {
    pub const ALL: [AirMission; 4] = [
        AirMission::Standby,
        AirMission::AirSuperiority,
        AirMission::GroundSupport,
        AirMission::StrategicBombing,
    ];

    pub fn loc_key(self) -> &'static str {
        match self {
            AirMission::Standby => "air-mis-standby",
            AirMission::AirSuperiority => "air-mis-superiority",
            AirMission::GroundSupport => "air-mis-cas",
            AirMission::StrategicBombing => "air-mis-strat",
        }
    }

    pub fn next(self) -> Self {
        match self {
            AirMission::Standby => AirMission::AirSuperiority,
            AirMission::AirSuperiority => AirMission::GroundSupport,
            AirMission::GroundSupport => AirMission::StrategicBombing,
            AirMission::StrategicBombing => AirMission::Standby,
        }
    }
}

/// One deterministic air wing stationed at `base_province` and operating over `target_province`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AirWing {
    pub id: u64,
    pub owner_tag: String,
    pub kind: AirWingKind,
    pub name: String,
    pub base_province: u32,
    pub target_province: u32,
    pub mission: AirMission,
    pub strength: SimFixed,
    pub org: SimFixed,
}

/// Authoritative deterministic aviation state stored in the ECS world.
#[derive(Debug, Clone, PartialEq, Eq, Default, Resource, Serialize, Deserialize)]
pub struct AirState {
    pub config: Option<AirConfig>,
    pub wings: BTreeMap<u64, AirWing>,
    pub next_wing_id: u64,
    /// Air superiority owner and net score per province `(tag, score 0..=100)`.
    pub superiority: BTreeMap<u32, (String, u16)>,
    pub total_bombing_hits: u64,
    pub total_wings_lost: u64,
}

impl AirState {
    pub fn initialize_from_map(config: &AirConfig, military: &MilitaryState) -> Self {
        let mut state = Self {
            config: Some(config.clone()),
            wings: BTreeMap::new(),
            next_wing_id: 1,
            superiority: BTreeMap::new(),
            total_bombing_hits: 0,
            total_wings_lost: 0,
        };
        for (tag, list) in &config.starting_wings {
            let base = military
                .capitals
                .get(tag)
                .copied()
                .or_else(|| {
                    military
                        .controllers
                        .iter()
                        .find(|(_, c)| c.as_str() == tag.as_str())
                        .map(|(&pid, _)| pid)
                })
                .unwrap_or(1);
            for &(kind, count) in list {
                for _ in 0..count {
                    state.spawn_wing(tag, kind, base);
                }
            }
        }
        state
    }

    pub fn spawn_wing(&mut self, owner_tag: &str, kind: AirWingKind, base_province: u32) -> u64 {
        let max_str = self
            .config
            .as_ref()
            .and_then(|c| c.wing_def(kind))
            .map(|d| d.max_strength)
            .unwrap_or(100);
        let id = self.next_wing_id.max(1);
        self.next_wing_id = id + 1;
        let short = match kind {
            AirWingKind::Fighter => "JG",
            AirWingKind::Cas => "StG",
            AirWingKind::TacticalBomber => "KG",
            AirWingKind::StrategicBomber => "SG",
        };
        let mission = match kind {
            AirWingKind::Fighter => AirMission::AirSuperiority,
            AirWingKind::Cas => AirMission::GroundSupport,
            AirWingKind::TacticalBomber => AirMission::GroundSupport,
            AirWingKind::StrategicBomber => AirMission::StrategicBombing,
        };
        self.wings.insert(
            id,
            AirWing {
                id,
                owner_tag: owner_tag.to_string(),
                kind,
                name: format!("{short} {id}"),
                base_province,
                target_province: base_province,
                mission,
                strength: SimFixed::from_num(max_str),
                org: SimFixed::from_num(60),
            },
        );
        id
    }

    pub fn wings_for_country(&self, tag: &str) -> u32 {
        self.wings.values().filter(|w| w.owner_tag == tag).count() as u32
    }

    pub fn set_mission(
        &mut self,
        wing_id: u64,
        mission: AirMission,
        target_province: Option<u32>,
    ) -> bool {
        let Some(w) = self.wings.get_mut(&wing_id) else {
            return false;
        };
        w.mission = mission;
        if let Some(pid) = target_province {
            w.target_province = pid;
        }
        true
    }

    pub fn rebase_wing(&mut self, wing_id: u64, new_base: u32) -> bool {
        let Some(w) = self.wings.get_mut(&wing_id) else {
            return false;
        };
        w.base_province = new_base;
        w.target_province = new_base;
        true
    }

    /// Ground support bonus percentage (`0..=30`) contributed by friendly CAS/TAC wings on `pid`.
    pub fn ground_support_bonus_pct(&self, pid: u32, tag: &str) -> u16 {
        let Some(cfg) = self.config.as_ref() else {
            return 0;
        };
        let mut total = 0u32;
        for w in self.wings.values() {
            if w.owner_tag != tag
                || w.target_province != pid
                || w.mission != AirMission::GroundSupport
                || w.org < SimFixed::from_num(10)
            {
                continue;
            }
            if let Some(def) = cfg.wing_def(w.kind) {
                let ratio = (w.strength / SimFixed::from_num(def.max_strength))
                    .clamp(SimFixed::ZERO, SimFixed::from_num(1));
                let scaled = (SimFixed::from_num(def.ground_support_pct) * ratio).to_num::<u32>();
                total += scaled;
            }
        }
        total.min(30) as u16
    }

    /// Deterministically dispatches AI air wings to active battlefields or enemy capitals.
    pub fn assign_ai_missions(&mut self, player_tag: &str, military: &MilitaryState) {
        let wing_ids: Vec<u64> = self.wings.keys().copied().collect();
        for id in wing_ids {
            let Some((owner, kind)) = self.wings.get(&id).map(|w| (w.owner_tag.clone(), w.kind))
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
            let battle_pid = military
                .battles
                .iter()
                .find(|(_, b)| b.attacker_tag == owner || b.defender_tag == owner)
                .map(|(&pid, _)| pid);
            let enemy_cap = enemies
                .iter()
                .find_map(|e| military.capitals.get(e).copied());

            if let Some(w) = self.wings.get_mut(&id) {
                match kind {
                    AirWingKind::Fighter => {
                        w.mission = AirMission::AirSuperiority;
                        if let Some(pid) = battle_pid.or(enemy_cap) {
                            w.target_province = pid;
                        }
                    }
                    AirWingKind::Cas | AirWingKind::TacticalBomber => {
                        w.mission = AirMission::GroundSupport;
                        if let Some(pid) = battle_pid.or(enemy_cap) {
                            w.target_province = pid;
                        }
                    }
                    AirWingKind::StrategicBomber => {
                        w.mission = AirMission::StrategicBombing;
                        if let Some(pid) = enemy_cap.or(battle_pid) {
                            w.target_province = pid;
                        }
                    }
                }
            }
        }
    }

    /// Drains newly built air wings, consumes oil, resolves air-to-air dogfights, AA fire, and bombing.
    pub fn step_daily(&mut self, economy: &mut EconomyState, military: &MilitaryState) {
        let Some(cfg) = self.config.clone() else {
            return;
        };

        let pending = std::mem::take(&mut economy.pending_air_spawns);
        for (owner, item_id, target) in pending {
            if let Some(kind) = AirWingKind::from_production_item(&item_id) {
                let base = target
                    .or_else(|| military.capitals.get(&owner).copied())
                    .or_else(|| {
                        military
                            .controllers
                            .iter()
                            .find(|(_, c)| c.as_str() == owner.as_str())
                            .map(|(&p, _)| p)
                    })
                    .unwrap_or(1);
                self.spawn_wing(&owner, kind, base);
            }
        }

        // Daily oil consumption & gradual repair/reorg.
        let mut oil_used: BTreeMap<String, SimFixed> = BTreeMap::new();
        let wing_ids: Vec<u64> = self.wings.keys().copied().collect();
        for id in &wing_ids {
            if let Some(w) = self.wings.get(id)
                && let Some(def) = cfg.wing_def(w.kind)
                && w.mission != AirMission::Standby
            {
                *oil_used.entry(w.owner_tag.clone()).or_default() +=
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
        for w in self.wings.values_mut() {
            let max_str = cfg
                .wing_def(w.kind)
                .map(|d| SimFixed::from_num(d.max_strength))
                .unwrap_or(SimFixed::from_num(100));
            let fueled = has_oil.get(&w.owner_tag).copied().unwrap_or(true);
            if fueled {
                w.strength = (w.strength + SimFixed::from_num(2)).min(max_str);
                w.org = (w.org + SimFixed::from_num(4)).min(SimFixed::from_num(100));
            } else {
                w.org = (w.org - SimFixed::from_num(2)).max(SimFixed::ZERO);
            }
        }

        // Group active wings by target province for superiority, dogfights, and bombing.
        let mut by_prov: BTreeMap<u32, Vec<u64>> = BTreeMap::new();
        for w in self.wings.values() {
            if w.mission != AirMission::Standby && w.org >= SimFixed::from_num(5) {
                by_prov.entry(w.target_province).or_default().push(w.id);
            }
        }

        self.superiority.clear();
        let mut destroyed = Vec::new();
        for (pid, ids) in by_prov {
            let mut power_by_tag: BTreeMap<String, u32> = BTreeMap::new();
            for &id in &ids {
                if let Some(w) = self.wings.get(&id)
                    && let Some(def) = cfg.wing_def(w.kind)
                {
                    let ratio = (w.strength / SimFixed::from_num(def.max_strength))
                        .clamp(SimFixed::ZERO, SimFixed::from_num(1));
                    let p = (SimFixed::from_num(def.air_attack) * ratio).to_num::<u32>();
                    *power_by_tag.entry(w.owner_tag.clone()).or_default() += p;
                }
            }
            if let Some((best_tag, best_pow)) = power_by_tag
                .iter()
                .max_by_key(|(t, p)| (**p, std::cmp::Reverse(t.as_str())))
            {
                let total_pow: u32 = power_by_tag.values().sum();
                let share = best_pow
                    .saturating_mul(100)
                    .checked_div(total_pow)
                    .unwrap_or(0)
                    .min(100) as u16;
                self.superiority.insert(pid, (best_tag.clone(), share));
            }

            // Air-to-air dogfights when warring tags share the airspace.
            let mut dmg_to_wing: BTreeMap<u64, SimFixed> = BTreeMap::new();
            let prov_ctrl = military.controllers.get(&pid).map(String::as_str);
            let aa_lvl = economy.provinces.get(&pid).map(|p| p.aa_level).unwrap_or(0);

            for &id in &ids {
                let Some(w) = self.wings.get(&id) else {
                    continue;
                };
                let enemy_air_atk: u32 = power_by_tag
                    .iter()
                    .filter(|(other, _)| military.are_at_war(&w.owner_tag, other))
                    .map(|(_, p)| *p)
                    .sum();
                if enemy_air_atk > 0 {
                    let air_def = cfg
                        .wing_def(w.kind)
                        .map(|d| u32::from(d.air_defense))
                        .unwrap_or(10)
                        .max(1);
                    let raw = (enemy_air_atk / 4).saturating_mul(10) / air_def;
                    *dmg_to_wing.entry(id).or_default() += SimFixed::from_num(raw.clamp(1, 14));
                }
                // Provincial Anti-Air engages hostile wings operating over this province.
                if aa_lvl > 0
                    && let Some(ctrl) = prov_ctrl
                    && military.are_at_war(&w.owner_tag, ctrl)
                {
                    let aa_dmg = u32::from(aa_lvl) * u32::from(cfg.aa_damage_per_lvl);
                    *dmg_to_wing.entry(id).or_default() += SimFixed::from_num(aa_dmg);

                    if w.mission == AirMission::StrategicBombing
                        && let Some(def) = cfg.wing_def(w.kind)
                        && def.strat_bombing > 0
                    {
                        let mit_pct =
                            (u32::from(aa_lvl) * u32::from(cfg.aa_mitigation_per_lvl_pct)).min(75);
                        let eff = (u32::from(def.strat_bombing) * (100 - mit_pct)) / 100;
                        if eff > 0
                            && let Some(ce) = economy.countries.get_mut(ctrl)
                        {
                            ce.stockpile.supplies = (ce.stockpile.supplies
                                - SimFixed::from_num(eff / 2 + 1))
                            .max(SimFixed::ZERO);
                            self.total_bombing_hits = self.total_bombing_hits.saturating_add(1);
                        }
                    }
                } else if w.mission == AirMission::StrategicBombing
                    && let Some(ctrl) = prov_ctrl
                    && military.are_at_war(&w.owner_tag, ctrl)
                    && let Some(def) = cfg.wing_def(w.kind)
                    && def.strat_bombing > 0
                    && let Some(ce) = economy.countries.get_mut(ctrl)
                {
                    ce.stockpile.supplies = (ce.stockpile.supplies
                        - SimFixed::from_num(def.strat_bombing / 2 + 1))
                    .max(SimFixed::ZERO);
                    self.total_bombing_hits = self.total_bombing_hits.saturating_add(1);
                }
            }

            for (id, dmg) in dmg_to_wing {
                if let Some(w) = self.wings.get_mut(&id) {
                    w.strength = (w.strength - dmg).max(SimFixed::ZERO);
                    w.org = (w.org - dmg / 2).max(SimFixed::ZERO);
                    if w.strength <= SimFixed::ZERO {
                        destroyed.push(id);
                    }
                }
            }
        }

        for id in destroyed {
            if self.wings.remove(&id).is_some() {
                self.total_wings_lost = self.total_wings_lost.saturating_add(1);
            }
        }
    }
}
