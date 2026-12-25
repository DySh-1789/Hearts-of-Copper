use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::prelude::Resource;
use serde::{Deserialize, Serialize};

use crate::clock::GameDate;
use crate::diplomacy::DiplomacyState;
use crate::economy::EconomyState;
use crate::events::EventsState;
use crate::military::MilitaryState;

/// Endgame date trigger when no faction achieves total victory earlier.
pub const CAMPAIGN_END_YEAR: i32 = 1948;

/// Persistent deterministic campaign statistics and victory/capitulation summary state.
#[derive(Debug, Clone, PartialEq, Eq, Default, Resource, Serialize, Deserialize)]
pub struct CampaignStats {
    pub divisions_lost: BTreeMap<String, u32>,
    pub divisions_destroyed: BTreeMap<String, u32>,
    pub battles_fought: BTreeMap<String, u32>,
    pub provinces_captured: BTreeMap<String, u32>,
    pub peak_ic: BTreeMap<String, u32>,
    pub winner_faction: Option<String>,
    pub endgame_reason: Option<String>,
    pub endgame_acknowledged: bool,
}

impl CampaignStats {
    pub fn record_battle_start(&mut self, attacker_tag: &str, defender_tag: &str) {
        *self
            .battles_fought
            .entry(attacker_tag.to_string())
            .or_default() += 1;
        *self
            .battles_fought
            .entry(defender_tag.to_string())
            .or_default() += 1;
    }

    pub fn record_division_lost(&mut self, loser_tag: &str, killer_tag: Option<&str>) {
        *self
            .divisions_lost
            .entry(loser_tag.to_string())
            .or_default() += 1;
        if let Some(k) = killer_tag {
            *self.divisions_destroyed.entry(k.to_string()).or_default() += 1;
        }
    }

    pub fn record_province_captured(&mut self, captor_tag: &str) {
        *self
            .provinces_captured
            .entry(captor_tag.to_string())
            .or_default() += 1;
    }

    pub fn update_peak_ic(&mut self, economy: &EconomyState) {
        for (tag, ce) in &economy.countries {
            let ic = ce.effective_ic.to_num::<i64>().max(0) as u32;
            let entry = self.peak_ic.entry(tag.clone()).or_default();
            if ic > *entry {
                *entry = ic;
            }
        }
    }

    /// Evaluates total faction victory or 1948-12-31 campaign time limit deterministically.
    pub fn check_victory(
        &mut self,
        date: GameDate,
        diplomacy: &DiplomacyState,
        military: &MilitaryState,
        events: &EventsState,
    ) {
        if self.winner_faction.is_some() {
            return;
        }

        let existing: BTreeSet<&str> = military.controllers.values().map(String::as_str).collect();
        let faction_alive = |fid: &str| -> bool {
            diplomacy.factions.get(fid).is_some_and(|f| {
                f.members
                    .iter()
                    .any(|m| existing.contains(m.as_str()) && !diplomacy.capitulated.contains(m))
            })
        };

        // Check decisive major faction victory once World War II escalation has begun.
        let war_escalated = diplomacy.world_tension >= 50 || events.flags.contains("ww2_started");
        if war_escalated {
            let axis_alive = faction_alive("axis");
            let allies_alive = faction_alive("allies");
            let comintern_alive = faction_alive("comintern");
            let has_axis = diplomacy
                .factions
                .get("axis")
                .is_some_and(|f| !f.members.is_empty());
            let has_allies = diplomacy
                .factions
                .get("allies")
                .is_some_and(|f| !f.members.is_empty());

            if has_axis && !axis_alive && (allies_alive || comintern_alive) {
                let winner = if allies_alive
                    && (!comintern_alive
                        || diplomacy.faction_victory_points("allies", military)
                            >= diplomacy.faction_victory_points("comintern", military))
                {
                    "allies"
                } else {
                    "comintern"
                };
                self.winner_faction = Some(winner.to_string());
                self.endgame_reason = Some("faction_victory".to_string());
                return;
            }
            if has_allies && !allies_alive && !comintern_alive && axis_alive {
                self.winner_faction = Some("axis".to_string());
                self.endgame_reason = Some("faction_victory".to_string());
                return;
            }
        }

        if (date.year, date.month, date.day) >= (CAMPAIGN_END_YEAR, 12, 31) {
            let best_faction = diplomacy
                .factions
                .keys()
                .max_by_key(|fid| {
                    (
                        diplomacy.faction_victory_points(fid, military),
                        std::cmp::Reverse((*fid).as_str()),
                    )
                })
                .cloned()
                .unwrap_or_else(|| "allies".to_string());
            self.winner_faction = Some(best_faction);
            self.endgame_reason = Some("time_limit".to_string());
        }
    }

    pub fn total_losses(&self) -> u32 {
        self.divisions_lost.values().sum()
    }
}
