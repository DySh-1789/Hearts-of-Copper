use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::Resource;
use hoc_data::economy::EconomyConfig;
use hoc_data::map::WorldMapData;
use hoc_data::tech::{TechConfig, TechEffect};
use serde::{Deserialize, Serialize};

use crate::economy::EconomyState;
use crate::math::SimFixed;

/// Aggregated passive bonuses from a country's completed technologies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct TechModifiers {
    pub attack_bonus_pct: u16,
    pub defense_bonus_pct: u16,
    pub speed_bonus_pct: u16,
    pub org_bonus_flat: u16,
    pub ic_efficiency_pct: u16,
    pub supply_output_pct: u16,
    pub manpower_growth_pct: u16,
}

/// Active research progress inside one parallel research slot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveResearch {
    pub tech_id: String,
    pub progress_days: SimFixed,
    pub cost_days: SimFixed,
}

/// Per-country research state.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CountryTech {
    pub completed: BTreeSet<String>,
    pub slots: Vec<ActiveResearch>,
}

/// Authoritative deterministic technology tree state stored in the ECS world.
#[derive(Debug, Clone, PartialEq, Eq, Default, Resource, Serialize, Deserialize)]
pub struct TechState {
    pub config: Option<TechConfig>,
    pub countries: BTreeMap<String, CountryTech>,
    /// Recent completion log entries `(tag, tech_id)`.
    pub recent_completions: Vec<(String, String)>,
}

impl TechState {
    pub fn initialize_from_map(map: &WorldMapData, config: &TechConfig) -> Self {
        let mut countries = BTreeMap::new();
        for c in &map.countries {
            countries.insert(c.tag.clone(), CountryTech::default());
        }
        Self {
            config: Some(config.clone()),
            countries,
            recent_completions: Vec::new(),
        }
    }

    pub fn has_tech(&self, tag: &str, tech_id: &str) -> bool {
        self.countries
            .get(tag)
            .is_some_and(|c| c.completed.contains(tech_id))
    }

    pub fn can_research(&self, tag: &str, tech_id: &str) -> Result<(), &'static str> {
        let Some(cfg) = &self.config else {
            return Err("no tech config");
        };
        let Some(node) = cfg.tech(tech_id) else {
            return Err("unknown tech");
        };
        let Some(ct) = self.countries.get(tag) else {
            return Err("unknown country");
        };
        if ct.completed.contains(tech_id) {
            return Err("already completed");
        }
        if ct.slots.iter().any(|s| s.tech_id == tech_id) {
            return Err("already researching");
        }
        if ct.slots.len() >= cfg.max_slots {
            return Err("all research slots busy");
        }
        for pre in &node.prerequisites {
            if !ct.completed.contains(pre) {
                return Err("missing prerequisite");
            }
        }
        Ok(())
    }

    pub fn start_research(&mut self, tag: &str, tech_id: &str) -> Result<(), &'static str> {
        self.can_research(tag, tech_id)?;
        let cost_days = self
            .config
            .as_ref()
            .and_then(|c| c.tech(tech_id))
            .map(|n| SimFixed::from_num(n.cost_days))
            .ok_or("unknown tech")?;
        let ct = self.countries.entry(tag.to_string()).or_default();
        ct.slots.push(ActiveResearch {
            tech_id: tech_id.to_string(),
            progress_days: SimFixed::ZERO,
            cost_days,
        });
        Ok(())
    }

    pub fn cancel_research(&mut self, tag: &str, tech_id: &str) -> bool {
        let Some(ct) = self.countries.get_mut(tag) else {
            return false;
        };
        if let Some(pos) = ct.slots.iter().position(|s| s.tech_id == tech_id) {
            ct.slots.remove(pos);
            return true;
        }
        false
    }

    pub fn grant_tech(&mut self, tag: &str, tech_id: &str) -> bool {
        let valid = self
            .config
            .as_ref()
            .is_some_and(|c| c.tech(tech_id).is_some());
        if !valid {
            return false;
        }
        let ct = self.countries.entry(tag.to_string()).or_default();
        ct.slots.retain(|s| s.tech_id != tech_id);
        let inserted = ct.completed.insert(tech_id.to_string());
        if inserted {
            self.recent_completions
                .push((tag.to_string(), tech_id.to_string()));
            if self.recent_completions.len() > 30 {
                self.recent_completions.remove(0);
            }
        }
        inserted
    }

    pub fn is_item_unlocked(&self, tag: &str, item_id: &str, econ_cfg: &EconomyConfig) -> bool {
        let Some(item) = econ_cfg.item(item_id) else {
            return false;
        };
        match &item.requires_tech {
            None => true,
            Some(tech_id) => self.has_tech(tag, tech_id),
        }
    }

    pub fn modifiers_for(&self, tag: &str) -> TechModifiers {
        let Some(cfg) = &self.config else {
            return TechModifiers::default();
        };
        let Some(ct) = self.countries.get(tag) else {
            return TechModifiers::default();
        };
        let mut mods = TechModifiers::default();
        for tid in &ct.completed {
            if let Some(node) = cfg.tech(tid) {
                for eff in &node.effects {
                    match eff {
                        TechEffect::AttackBonusPct(v) => {
                            mods.attack_bonus_pct = mods.attack_bonus_pct.saturating_add(*v);
                        }
                        TechEffect::DefenseBonusPct(v) => {
                            mods.defense_bonus_pct = mods.defense_bonus_pct.saturating_add(*v);
                        }
                        TechEffect::SpeedBonusPct(v) => {
                            mods.speed_bonus_pct = mods.speed_bonus_pct.saturating_add(*v);
                        }
                        TechEffect::OrgBonusFlat(v) => {
                            mods.org_bonus_flat = mods.org_bonus_flat.saturating_add(*v);
                        }
                        TechEffect::IcEfficiencyPct(v) => {
                            mods.ic_efficiency_pct = mods.ic_efficiency_pct.saturating_add(*v);
                        }
                        TechEffect::SupplyOutputPct(v) => {
                            mods.supply_output_pct = mods.supply_output_pct.saturating_add(*v);
                        }
                        TechEffect::ManpowerGrowthPct(v) => {
                            mods.manpower_growth_pct = mods.manpower_growth_pct.saturating_add(*v);
                        }
                        TechEffect::UnlockUnit(_) => {}
                    }
                }
            }
        }
        mods
    }

    /// Returns a precomputed map of `tag -> TechModifiers` for fast daily/hourly lookups.
    pub fn all_modifiers(&self) -> BTreeMap<String, TechModifiers> {
        let mut out = BTreeMap::new();
        for (tag, ct) in &self.countries {
            if ct.completed.is_empty() {
                continue;
            }
            let m = self.modifiers_for(tag);
            if m != TechModifiers::default() {
                out.insert(tag.clone(), m);
            }
        }
        out
    }

    /// Advances all active research slots once per day at `00:00`, scaled by available IC.
    pub fn step_day(&mut self, economy: &EconomyState) {
        let Some(cfg) = self.config.clone() else {
            return;
        };
        let mut completed_now = Vec::new();
        for (tag, ct) in &mut self.countries {
            if ct.slots.is_empty() {
                continue;
            }
            let ic_demand: u32 = ct
                .slots
                .iter()
                .filter_map(|s| cfg.tech(&s.tech_id))
                .map(|n| u32::from(n.ic_per_slot))
                .sum();
            let eff_ic = economy
                .countries
                .get(tag)
                .map(|c| c.effective_ic)
                .unwrap_or(SimFixed::from_num(1));

            // Speed factor ranges from 0.50x (underfunded minor) to 1.25x (well-funded major).
            let speed = if ic_demand == 0 {
                SimFixed::from_num(1)
            } else {
                (eff_ic / SimFixed::from_num(ic_demand))
                    .clamp(SimFixed::from_num(1) / 2, SimFixed::from_num(5) / 4)
            };

            let mut idx = 0usize;
            while idx < ct.slots.len() {
                ct.slots[idx].progress_days += speed;
                if ct.slots[idx].progress_days >= ct.slots[idx].cost_days {
                    let finished = ct.slots.remove(idx);
                    ct.completed.insert(finished.tech_id.clone());
                    completed_now.push((tag.clone(), finished.tech_id));
                } else {
                    idx += 1;
                }
            }
        }

        for entry in completed_now {
            self.recent_completions.push(entry);
            if self.recent_completions.len() > 30 {
                self.recent_completions.remove(0);
            }
        }
    }
}
