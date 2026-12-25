use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::DataError;
use crate::diplomacy::Ideology;

/// Typed condition AST evaluated deterministically against the simulation state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trigger {
    Always,
    DateAtLeast { year: i32, month: u8, day: u8 },
    WorldTensionAtLeast(u8),
    CountryExists(String),
    AtWar(String, String),
    InFaction { tag: String, faction_id: String },
    NotInFaction(String),
    HasIdeology { tag: String, ideology: Ideology },
    FlagSet(String),
    HasTech { tag: String, tech_id: String },
    AtWarWithAny(String),
    Not(Box<Trigger>),
    All(Vec<Trigger>),
    Any(Vec<Trigger>),
}

/// Typed mutation AST applied when a player or historical AI chooses an event option or decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Effect {
    SetFlag(String),
    AddWorldTension(i16),
    SetIdeology { tag: String, ideology: Ideology },
    JoinFaction { tag: String, faction_id: String },
    LeaveFaction(String),
    DeclareWar { attacker: String, defender: String },
    MakePeace { a: String, b: String },
    Annex { winner: String, loser: String },
    GrantMilitaryAccess { grantor: String, grantee: String },
    AddManpower { tag: String, amount_k: i32 },
    AddSupplies { tag: String, amount: i32 },
    AddOil { tag: String, amount: i32 },
    AddRares { tag: String, amount: i32 },
    AddSatisfaction { tag: String, delta_pct: i16 },
    AddArmyXp { tag: String, amount: u32 },
    FortifyCapital { tag: String, levels: u8 },
    AddIcCapital { tag: String, amount: u16 },
    GrantTech { tag: String, tech_id: String },
    SpawnDivision { tag: String, unit_type: String },
}

/// One selectable choice on a historical or dynamic event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventOptionDef {
    pub label_key: String,
    pub effects: Vec<Effect>,
}

/// Data-driven event definition loaded from `assets/data/events_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameEventDef {
    pub id: String,
    pub target_tag: String,
    pub title_key: String,
    pub desc_key: String,
    pub fire_once: bool,
    pub trigger: Trigger,
    pub options: Vec<EventOptionDef>,
}

/// Root event catalog loaded from `assets/data/events_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventsConfig {
    pub events: Vec<GameEventDef>,
}

impl EventsConfig {
    pub fn from_ron_str(source: &str) -> Result<Self, DataError> {
        let cfg: Self = ron::from_str(source)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), DataError> {
        let mut ids = BTreeSet::new();
        for ev in &self.events {
            if ev.id.trim().is_empty() || !ids.insert(ev.id.as_str()) {
                return Err(DataError::InvalidConfig(format!(
                    "invalid or duplicate event id '{}'",
                    ev.id
                )));
            }
            if ev.options.is_empty() {
                return Err(DataError::InvalidConfig(format!(
                    "event '{}' must define at least one option",
                    ev.id
                )));
            }
        }
        Ok(())
    }

    pub fn event(&self, id: &str) -> Option<&GameEventDef> {
        self.events.iter().find(|e| e.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_events_config() {
        let raw = include_str!("../../../assets/data/events_config.ron");
        let cfg = EventsConfig::from_ron_str(raw).expect("events_config.ron must validate");
        assert!(cfg.event("remilitarize_rhineland").is_some());
        assert!(cfg.event("marco_polo_bridge").is_some());
        assert!(cfg.event("danzig_or_war").is_some());
    }
}
