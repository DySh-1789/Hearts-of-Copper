use std::collections::BTreeSet;

use bevy_ecs::prelude::Resource;
use hoc_data::events::{Effect, EventsConfig, GameEventDef, Trigger};
use serde::{Deserialize, Serialize};

use crate::clock::GameDate;
use crate::diplomacy::DiplomacyState;
use crate::economy::EconomyState;
use crate::graph::ProvinceGraph;
use crate::math::SimFixed;
use crate::military::MilitaryState;
use crate::tech::TechState;

/// Authoritative deterministic events engine stored in the ECS world.
#[derive(Debug, Clone, PartialEq, Eq, Default, Resource, Serialize, Deserialize)]
pub struct EventsState {
    pub config: Option<EventsConfig>,
    pub flags: BTreeSet<String>,
    pub fired_events: BTreeSet<String>,
    /// Event IDs currently waiting for the player to pick an option in the UI popup.
    pub pending_player_events: Vec<String>,
    /// Recent event history entries `(date_str, event_id, option_idx)`.
    pub history: Vec<(String, String, usize)>,
}

impl EventsState {
    pub fn initialize(config: &EventsConfig) -> Self {
        Self {
            config: Some(config.clone()),
            flags: BTreeSet::new(),
            fired_events: BTreeSet::new(),
            pending_player_events: Vec::new(),
            history: Vec::new(),
        }
    }

    pub fn eval_trigger(
        &self,
        trigger: &Trigger,
        date: GameDate,
        diplomacy: &DiplomacyState,
        military: &MilitaryState,
        tech: &TechState,
    ) -> bool {
        let existing: BTreeSet<&str> = military.controllers.values().map(String::as_str).collect();
        self.eval_trigger_with_existing(trigger, date, diplomacy, military, tech, &existing)
    }

    fn eval_trigger_with_existing(
        &self,
        trigger: &Trigger,
        date: GameDate,
        diplomacy: &DiplomacyState,
        military: &MilitaryState,
        tech: &TechState,
        existing: &BTreeSet<&str>,
    ) -> bool {
        match trigger {
            Trigger::Always => true,
            Trigger::DateAtLeast { year, month, day } => {
                (date.year, date.month, date.day) >= (*year, *month, *day)
            }
            Trigger::WorldTensionAtLeast(min) => diplomacy.world_tension >= *min,
            Trigger::CountryExists(tag) => existing.contains(tag.as_str()),
            Trigger::AtWar(a, b) => military.are_at_war(a, b),
            Trigger::InFaction { tag, faction_id } => {
                diplomacy.country_faction(tag) == Some(faction_id.as_str())
            }
            Trigger::NotInFaction(tag) => diplomacy.country_faction(tag).is_none(),
            Trigger::HasIdeology { tag, ideology } => diplomacy.ideology(tag) == *ideology,
            Trigger::FlagSet(flag) => self.flags.contains(flag),
            Trigger::HasTech { tag, tech_id } => tech.has_tech(tag, tech_id),
            Trigger::Not(inner) => {
                !self.eval_trigger_with_existing(inner, date, diplomacy, military, tech, existing)
            }
            Trigger::All(list) => list.iter().all(|t| {
                self.eval_trigger_with_existing(t, date, diplomacy, military, tech, existing)
            }),
            Trigger::Any(list) => list.iter().any(|t| {
                self.eval_trigger_with_existing(t, date, diplomacy, military, tech, existing)
            }),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_daily(
        &mut self,
        date: GameDate,
        player_tag: &str,
        diplomacy: &mut DiplomacyState,
        military: &mut MilitaryState,
        economy: &mut EconomyState,
        tech: &mut TechState,
        graph: &ProvinceGraph,
    ) {
        let Some(cfg) = self.config.clone() else {
            return;
        };
        let existing: BTreeSet<String> = military.controllers.values().cloned().collect();
        let existing_refs: BTreeSet<&str> = existing.iter().map(String::as_str).collect();
        for ev in &cfg.events {
            if ev.fire_once && self.fired_events.contains(&ev.id) {
                continue;
            }
            if self.pending_player_events.contains(&ev.id) {
                continue;
            }
            if !self.eval_trigger_with_existing(
                &ev.trigger,
                date,
                diplomacy,
                military,
                tech,
                &existing_refs,
            ) {
                continue;
            }
            if ev.target_tag == player_tag {
                self.pending_player_events.push(ev.id.clone());
                if ev.fire_once {
                    self.fired_events.insert(ev.id.clone());
                }
            } else {
                // Non-player countries follow historical option 0 automatically.
                self.fired_events.insert(ev.id.clone());
                self.apply_effects_for_event(
                    ev, 0, date, diplomacy, military, economy, tech, graph,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn choose_option(
        &mut self,
        event_id: &str,
        option_idx: usize,
        date: GameDate,
        diplomacy: &mut DiplomacyState,
        military: &mut MilitaryState,
        economy: &mut EconomyState,
        tech: &mut TechState,
        graph: &ProvinceGraph,
    ) -> bool {
        let Some(cfg) = self.config.clone() else {
            return false;
        };
        let Some(ev) = cfg.event(event_id) else {
            return false;
        };
        self.pending_player_events.retain(|id| id != event_id);
        self.apply_effects_for_event(
            ev, option_idx, date, diplomacy, military, economy, tech, graph,
        );
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_effects_for_event(
        &mut self,
        ev: &GameEventDef,
        option_idx: usize,
        date: GameDate,
        diplomacy: &mut DiplomacyState,
        military: &mut MilitaryState,
        economy: &mut EconomyState,
        tech: &mut TechState,
        graph: &ProvinceGraph,
    ) {
        let Some(opt) = ev.options.get(option_idx).or_else(|| ev.options.first()) else {
            return;
        };
        let date_str = format!("{:04}-{:02}-{:02}", date.year, date.month, date.day);
        self.history.push((date_str, ev.id.clone(), option_idx));
        if self.history.len() > 40 {
            self.history.remove(0);
        }

        for eff in &opt.effects {
            match eff {
                Effect::SetFlag(flag) => {
                    self.flags.insert(flag.clone());
                }
                Effect::AddWorldTension(delta) => {
                    diplomacy.add_tension(*delta);
                }
                Effect::SetIdeology { tag, ideology } => {
                    diplomacy.ideologies.insert(tag.clone(), *ideology);
                }
                Effect::JoinFaction { tag, faction_id } => {
                    diplomacy.join_faction(tag, faction_id, military);
                }
                Effect::LeaveFaction(tag) => {
                    diplomacy.leave_faction(tag, military);
                }
                Effect::DeclareWar { attacker, defender } => {
                    diplomacy.declare_war_with_allies(attacker, defender, military);
                }
                Effect::MakePeace { a, b } => {
                    diplomacy.make_peace(a, b, military);
                }
                Effect::Annex { winner, loser } => {
                    diplomacy.annex_country(winner, loser, military, economy, graph);
                }
                Effect::GrantMilitaryAccess { grantor, grantee } => {
                    diplomacy.grant_access(grantor, grantee);
                }
                Effect::AddManpower { tag, amount_k } => {
                    if let Some(ce) = economy.countries.get_mut(tag) {
                        ce.manpower_pool_k = (ce.manpower_pool_k + SimFixed::from_num(*amount_k))
                            .max(SimFixed::ZERO);
                    }
                }
                Effect::AddSupplies { tag, amount } => {
                    if let Some(ce) = economy.countries.get_mut(tag) {
                        ce.stockpile.supplies = (ce.stockpile.supplies
                            + SimFixed::from_num(*amount))
                        .max(SimFixed::ZERO);
                    }
                }
                Effect::AddSatisfaction { tag, delta_pct } => {
                    if let Some(ce) = economy.countries.get_mut(tag) {
                        let d = SimFixed::from_num(*delta_pct);
                        for pop in &mut ce.pops {
                            pop.satisfaction = (pop.satisfaction + d)
                                .clamp(SimFixed::ZERO, SimFixed::from_num(100));
                        }
                    }
                }
                Effect::GrantTech { tag, tech_id } => {
                    tech.grant_tech(tag, tech_id);
                }
                Effect::SpawnDivision { tag, unit_type } => {
                    military.spawn_division(tag, unit_type, None);
                }
            }
        }
    }
}
