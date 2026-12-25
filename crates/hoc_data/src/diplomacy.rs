use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::DataError;

/// Political alignment governing faction eligibility and tension dynamics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Ideology {
    Democracy,
    Fascism,
    Communism,
    Neutral,
}

impl Ideology {
    pub const ALL: [Ideology; 4] = [
        Ideology::Democracy,
        Ideology::Fascism,
        Ideology::Communism,
        Ideology::Neutral,
    ];

    pub fn loc_key(self) -> &'static str {
        match self {
            Ideology::Democracy => "ideology-democracy",
            Ideology::Fascism => "ideology-fascism",
            Ideology::Communism => "ideology-communism",
            Ideology::Neutral => "ideology-neutral",
        }
    }
}

/// Static faction definition loaded from `assets/data/diplomacy_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactionDef {
    pub id: String,
    pub name_key: String,
    pub leader_tag: String,
    pub initial_members: Vec<String>,
    pub color: [u8; 3],
}

/// Initial bilateral military access grant `(grantor, grantee)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccessPairDef {
    pub grantor: String,
    pub grantee: String,
}

/// Root diplomacy configuration loaded from `assets/data/diplomacy_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiplomacyConfig {
    pub initial_world_tension: u8,
    pub surrender_vp_pct: u8,
    pub declare_war_tension: u8,
    pub join_faction_tension: u8,
    pub peace_tension_drop: u8,
    pub factions: Vec<FactionDef>,
    pub initial_ideologies: BTreeMap<String, Ideology>,
    pub initial_access: Vec<AccessPairDef>,
}

impl DiplomacyConfig {
    pub fn from_ron_str(source: &str) -> Result<Self, DataError> {
        let cfg: Self = ron::from_str(source)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), DataError> {
        if self.initial_world_tension > 100 {
            return Err(DataError::InvalidConfig(
                "initial_world_tension must be <= 100".to_string(),
            ));
        }
        if self.surrender_vp_pct == 0 || self.surrender_vp_pct > 100 {
            return Err(DataError::InvalidConfig(
                "surrender_vp_pct must be in 1..=100".to_string(),
            ));
        }
        let mut fids = BTreeSet::new();
        for f in &self.factions {
            if f.id.trim().is_empty() || !fids.insert(f.id.as_str()) {
                return Err(DataError::InvalidConfig(format!(
                    "invalid or duplicate faction id '{}'",
                    f.id
                )));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_diplomacy_config() {
        let raw = include_str!("../../../assets/data/diplomacy_config.ron");
        let cfg = DiplomacyConfig::from_ron_str(raw).expect("diplomacy_config.ron must validate");
        assert!(cfg.factions.iter().any(|f| f.id == "axis"));
        assert!(cfg.factions.iter().any(|f| f.id == "allies"));
        assert!(cfg.factions.iter().any(|f| f.id == "comintern"));
    }
}
