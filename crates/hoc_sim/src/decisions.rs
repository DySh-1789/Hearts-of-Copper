use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::Resource;
use hoc_data::decisions::{DecisionDef, DecisionsConfig};
use serde::{Deserialize, Serialize};

use crate::clock::GameDate;
use crate::diplomacy::DiplomacyState;
use crate::economy::EconomyState;
use crate::events::EventsState;
use crate::graph::ProvinceGraph;
use crate::math::SimFixed;
use crate::military::MilitaryState;
use crate::tech::TechState;
use crate::templates::TemplateState;

/// Authoritative deterministic national decisions state (per-country cooldowns and history).
#[derive(Debug, Clone, PartialEq, Eq, Default, Resource, Serialize, Deserialize)]
pub struct DecisionsState {
    pub config: Option<DecisionsConfig>,
    /// One-shot decisions already enacted, keyed by `(tag, decision_id)`.
    pub taken_once: BTreeSet<(String, String)>,
    /// Earliest `day_index` when a repeatable decision may be enacted again, keyed by `(tag, decision_id)`.
    pub cooldown_until_day: BTreeMap<(String, String), u64>,
    /// Recent enacted decision log entries `(date_str, tag, decision_id)`.
    pub log: Vec<(String, String, String)>,
}

impl DecisionsState {
    pub fn initialize(config: &DecisionsConfig) -> Self {
        Self {
            config: Some(config.clone()),
            taken_once: BTreeSet::new(),
            cooldown_until_day: BTreeMap::new(),
            log: Vec::new(),
        }
    }

    pub fn is_allowed_for(&self, dec: &DecisionDef, tag: &str) -> bool {
        dec.allowed_tags.is_empty() || dec.allowed_tags.iter().any(|t| t == tag)
    }

    /// Remaining cooldown days (`0` if ready or one-shot not yet taken).
    pub fn cooldown_remaining(&self, tag: &str, decision_id: &str, current_day: u64) -> u64 {
        let key = (tag.to_string(), decision_id.to_string());
        self.cooldown_until_day
            .get(&key)
            .copied()
            .map(|until| until.saturating_sub(current_day))
            .unwrap_or(0)
    }

    /// Checks whether `tag` can enact `decision_id` on `date`/`current_day`.
    #[allow(clippy::too_many_arguments)]
    pub fn can_enact(
        &self,
        tag: &str,
        decision_id: &str,
        date: GameDate,
        current_day: u64,
        events: &EventsState,
        diplomacy: &DiplomacyState,
        military: &MilitaryState,
        economy: &EconomyState,
        tech: &TechState,
    ) -> bool {
        let Some(cfg) = self.config.as_ref() else {
            return false;
        };
        let Some(dec) = cfg.decision(decision_id) else {
            return false;
        };
        self.can_enact_def(
            tag,
            dec,
            date,
            current_day,
            events,
            diplomacy,
            military,
            economy,
            tech,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn can_enact_def(
        &self,
        tag: &str,
        dec: &DecisionDef,
        date: GameDate,
        current_day: u64,
        events: &EventsState,
        diplomacy: &DiplomacyState,
        military: &MilitaryState,
        economy: &EconomyState,
        tech: &TechState,
    ) -> bool {
        if !self.is_allowed_for(dec, tag) {
            return false;
        }
        let key = (tag.to_string(), dec.id.clone());
        if !dec.repeatable && self.taken_once.contains(&key) {
            return false;
        }
        if let Some(&until) = self.cooldown_until_day.get(&key)
            && current_day < until
        {
            return false;
        }
        let Some(ce) = economy.countries.get(tag) else {
            return false;
        };
        if ce.stockpile.supplies < SimFixed::from_num(dec.cost_supplies) {
            return false;
        }
        if ce.stockpile.oil < SimFixed::from_num(dec.cost_oil) {
            return false;
        }
        events.eval_trigger_for_actor(&dec.trigger, tag, date, diplomacy, military, tech)
    }

    /// Enacts a decision for `tag`, charging costs, recording cooldowns, and applying effects.
    #[allow(clippy::too_many_arguments)]
    pub fn enact(
        &mut self,
        tag: &str,
        decision_id: &str,
        date: GameDate,
        current_day: u64,
        events: &mut EventsState,
        diplomacy: &mut DiplomacyState,
        military: &mut MilitaryState,
        economy: &mut EconomyState,
        tech: &mut TechState,
        templates: &mut TemplateState,
        graph: &ProvinceGraph,
    ) -> bool {
        let Some(dec) = self
            .config
            .as_ref()
            .and_then(|c| c.decision(decision_id))
            .cloned()
        else {
            return false;
        };
        if !self.can_enact_def(
            tag,
            &dec,
            date,
            current_day,
            events,
            diplomacy,
            military,
            economy,
            tech,
        ) {
            return false;
        }
        if let Some(ce) = economy.countries.get_mut(tag) {
            ce.stockpile.supplies =
                (ce.stockpile.supplies - SimFixed::from_num(dec.cost_supplies)).max(SimFixed::ZERO);
            ce.stockpile.oil =
                (ce.stockpile.oil - SimFixed::from_num(dec.cost_oil)).max(SimFixed::ZERO);
        }
        let key = (tag.to_string(), dec.id.clone());
        if !dec.repeatable {
            self.taken_once.insert(key);
        } else if dec.cooldown_days > 0 {
            self.cooldown_until_day.insert(
                key,
                current_day.saturating_add(u64::from(dec.cooldown_days)),
            );
        }

        let date_str = format!("{:04}-{:02}-{:02}", date.year, date.month, date.day);
        self.log.push((date_str, tag.to_string(), dec.id.clone()));
        if self.log.len() > 40 {
            self.log.remove(0);
        }

        events.apply_effects_list(
            &dec.effects,
            Some(tag),
            diplomacy,
            military,
            economy,
            tech,
            Some(templates),
            graph,
        );
        true
    }

    /// Lists all decisions visible to `tag` in deterministic RON order.
    pub fn visible_for(&self, tag: &str) -> Vec<DecisionDef> {
        let Some(cfg) = self.config.as_ref() else {
            return Vec::new();
        };
        cfg.decisions
            .iter()
            .filter(|d| self.is_allowed_for(d, tag))
            .cloned()
            .collect()
    }
}
