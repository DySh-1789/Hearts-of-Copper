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
use crate::templates::TemplateState;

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

fn resolve_tag<'a>(tag: &'a str, actor_tag: Option<&'a str>) -> &'a str {
    if tag == "SELF"
        && let Some(actor) = actor_tag
    {
        actor
    } else {
        tag
    }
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
        self.eval_trigger_with_existing(trigger, None, date, diplomacy, military, tech, &existing)
    }

    pub fn eval_trigger_for_actor(
        &self,
        trigger: &Trigger,
        actor_tag: &str,
        date: GameDate,
        diplomacy: &DiplomacyState,
        military: &MilitaryState,
        tech: &TechState,
    ) -> bool {
        let existing: BTreeSet<&str> = military.controllers.values().map(String::as_str).collect();
        self.eval_trigger_with_existing(
            trigger,
            Some(actor_tag),
            date,
            diplomacy,
            military,
            tech,
            &existing,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_trigger_with_existing(
        &self,
        trigger: &Trigger,
        actor_tag: Option<&str>,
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
            Trigger::CountryExists(tag) => existing.contains(resolve_tag(tag, actor_tag)),
            Trigger::AtWar(a, b) => {
                military.are_at_war(resolve_tag(a, actor_tag), resolve_tag(b, actor_tag))
            }
            Trigger::AtWarWithAny(tag) => military.active_wars_for(resolve_tag(tag, actor_tag)) > 0,
            Trigger::InFaction { tag, faction_id } => {
                diplomacy.country_faction(resolve_tag(tag, actor_tag)) == Some(faction_id.as_str())
            }
            Trigger::NotInFaction(tag) => diplomacy
                .country_faction(resolve_tag(tag, actor_tag))
                .is_none(),
            Trigger::HasIdeology { tag, ideology } => {
                diplomacy.ideology(resolve_tag(tag, actor_tag)) == *ideology
            }
            Trigger::FlagSet(flag) => self.flags.contains(flag),
            Trigger::HasTech { tag, tech_id } => {
                tech.has_tech(resolve_tag(tag, actor_tag), tech_id)
            }
            Trigger::Not(inner) => !self.eval_trigger_with_existing(
                inner, actor_tag, date, diplomacy, military, tech, existing,
            ),
            Trigger::All(list) => list.iter().all(|t| {
                self.eval_trigger_with_existing(
                    t, actor_tag, date, diplomacy, military, tech, existing,
                )
            }),
            Trigger::Any(list) => list.iter().any(|t| {
                self.eval_trigger_with_existing(
                    t, actor_tag, date, diplomacy, military, tech, existing,
                )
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
        self.evaluate_daily_with_templates(
            date, player_tag, diplomacy, military, economy, tech, None, graph,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn evaluate_daily_with_templates(
        &mut self,
        date: GameDate,
        player_tag: &str,
        diplomacy: &mut DiplomacyState,
        military: &mut MilitaryState,
        economy: &mut EconomyState,
        tech: &mut TechState,
        mut templates: Option<&mut TemplateState>,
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
                Some(&ev.target_tag),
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
                    ev,
                    0,
                    date,
                    diplomacy,
                    military,
                    economy,
                    tech,
                    templates.as_deref_mut(),
                    graph,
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
        self.choose_option_with_templates(
            event_id, option_idx, date, diplomacy, military, economy, tech, None, graph,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn choose_option_with_templates(
        &mut self,
        event_id: &str,
        option_idx: usize,
        date: GameDate,
        diplomacy: &mut DiplomacyState,
        military: &mut MilitaryState,
        economy: &mut EconomyState,
        tech: &mut TechState,
        templates: Option<&mut TemplateState>,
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
            ev, option_idx, date, diplomacy, military, economy, tech, templates, graph,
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
        templates: Option<&mut TemplateState>,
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

        self.apply_effects_list(
            &opt.effects,
            Some(&ev.target_tag),
            diplomacy,
            military,
            economy,
            tech,
            templates,
            graph,
        );
    }

    /// Executes an ordered list of typed `Effect` mutations (shared between events and decisions).
    #[allow(clippy::too_many_arguments)]
    pub fn apply_effects_list(
        &mut self,
        effects: &[Effect],
        actor_tag: Option<&str>,
        diplomacy: &mut DiplomacyState,
        military: &mut MilitaryState,
        economy: &mut EconomyState,
        tech: &mut TechState,
        mut templates: Option<&mut TemplateState>,
        graph: &ProvinceGraph,
    ) {
        for eff in effects {
            match eff {
                Effect::SetFlag(flag) => {
                    self.flags.insert(flag.clone());
                }
                Effect::AddWorldTension(delta) => {
                    diplomacy.add_tension(*delta);
                }
                Effect::SetIdeology { tag, ideology } => {
                    let t = resolve_tag(tag, actor_tag);
                    diplomacy.ideologies.insert(t.to_string(), *ideology);
                }
                Effect::JoinFaction { tag, faction_id } => {
                    let t = resolve_tag(tag, actor_tag);
                    diplomacy.join_faction(t, faction_id, military);
                }
                Effect::LeaveFaction(tag) => {
                    let t = resolve_tag(tag, actor_tag);
                    diplomacy.leave_faction(t, military);
                }
                Effect::DeclareWar { attacker, defender } => {
                    let a = resolve_tag(attacker, actor_tag);
                    let d = resolve_tag(defender, actor_tag);
                    diplomacy.declare_war_with_allies(a, d, military);
                }
                Effect::MakePeace { a, b } => {
                    diplomacy.make_peace(
                        resolve_tag(a, actor_tag),
                        resolve_tag(b, actor_tag),
                        military,
                    );
                }
                Effect::Annex { winner, loser } => {
                    diplomacy.annex_country(
                        resolve_tag(winner, actor_tag),
                        resolve_tag(loser, actor_tag),
                        military,
                        economy,
                        graph,
                    );
                }
                Effect::GrantMilitaryAccess { grantor, grantee } => {
                    diplomacy.grant_access(
                        resolve_tag(grantor, actor_tag),
                        resolve_tag(grantee, actor_tag),
                    );
                }
                Effect::AddManpower { tag, amount_k } => {
                    let t = resolve_tag(tag, actor_tag);
                    if let Some(ce) = economy.countries.get_mut(t) {
                        ce.manpower_pool_k = (ce.manpower_pool_k + SimFixed::from_num(*amount_k))
                            .max(SimFixed::ZERO);
                    }
                }
                Effect::AddSupplies { tag, amount } => {
                    let t = resolve_tag(tag, actor_tag);
                    if let Some(ce) = economy.countries.get_mut(t) {
                        ce.stockpile.supplies = (ce.stockpile.supplies
                            + SimFixed::from_num(*amount))
                        .max(SimFixed::ZERO);
                    }
                }
                Effect::AddOil { tag, amount } => {
                    let t = resolve_tag(tag, actor_tag);
                    if let Some(ce) = economy.countries.get_mut(t) {
                        ce.stockpile.oil =
                            (ce.stockpile.oil + SimFixed::from_num(*amount)).max(SimFixed::ZERO);
                    }
                }
                Effect::AddRares { tag, amount } => {
                    let t = resolve_tag(tag, actor_tag);
                    if let Some(ce) = economy.countries.get_mut(t) {
                        ce.stockpile.rares =
                            (ce.stockpile.rares + SimFixed::from_num(*amount)).max(SimFixed::ZERO);
                    }
                }
                Effect::AddSatisfaction { tag, delta_pct } => {
                    let t = resolve_tag(tag, actor_tag);
                    if let Some(ce) = economy.countries.get_mut(t) {
                        let d = SimFixed::from_num(*delta_pct);
                        for pop in &mut ce.pops {
                            pop.satisfaction = (pop.satisfaction + d)
                                .clamp(SimFixed::ZERO, SimFixed::from_num(100));
                        }
                    }
                }
                Effect::AddArmyXp { tag, amount } => {
                    let t = resolve_tag(tag, actor_tag);
                    if let Some(ts) = templates.as_deref_mut() {
                        let set: BTreeSet<String> = [t.to_string()].into_iter().collect();
                        ts.grant_army_xp(&set, *amount);
                    }
                }
                Effect::FortifyCapital { tag, levels } => {
                    let t = resolve_tag(tag, actor_tag);
                    if let Some(&cap) = military.capitals.get(t)
                        && let Some(pe) = economy.provinces.get_mut(&cap)
                    {
                        pe.fort_level = pe.fort_level.saturating_add(*levels).min(5);
                    }
                }
                Effect::AddIcCapital { tag, amount } => {
                    let t = resolve_tag(tag, actor_tag);
                    if let Some(&cap) = military.capitals.get(t)
                        && let Some(pe) = economy.provinces.get_mut(&cap)
                    {
                        pe.base_ic = pe.base_ic.saturating_add(*amount);
                    }
                    if let Some(ce) = economy.countries.get_mut(t) {
                        ce.base_ic += SimFixed::from_num(*amount);
                    }
                }
                Effect::GrantTech { tag, tech_id } => {
                    tech.grant_tech(resolve_tag(tag, actor_tag), tech_id);
                }
                Effect::SpawnDivision { tag, unit_type } => {
                    military.spawn_division(resolve_tag(tag, actor_tag), unit_type, None);
                }
            }
        }
    }
}
