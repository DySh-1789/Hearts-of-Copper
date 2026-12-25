use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::DataError;

/// Special traits granting deterministic bonuses to divisions under a general's command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum GeneralTrait {
    PanzerLeader,
    InfantryExpert,
    DefensiveDoctrine,
    Organizer,
    Trickster,
}

impl GeneralTrait {
    /// Fluent localization key for displaying this trait.
    pub fn loc_key(self) -> &'static str {
        match self {
            GeneralTrait::PanzerLeader => "trait-panzer-leader",
            GeneralTrait::InfantryExpert => "trait-infantry-expert",
            GeneralTrait::DefensiveDoctrine => "trait-defensive-doctrine",
            GeneralTrait::Organizer => "trait-organizer",
            GeneralTrait::Trickster => "trait-trickster",
        }
    }
}

/// Static definition of a historical army commander loaded from `assets/data/generals_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneralDef {
    pub id: String,
    pub name: String,
    pub country_tag: String,
    pub attack: u8,
    pub defense: u8,
    pub logistics: u8,
    pub traits: Vec<GeneralTrait>,
    pub portrait_color: [u8; 3],
}

/// Roster of historical commanders used to populate armies at campaign start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GeneralsConfig {
    pub generals: Vec<GeneralDef>,
}

impl GeneralsConfig {
    /// Parses and validates a `GeneralsConfig` from a RON string.
    pub fn from_ron_str(source: &str) -> Result<Self, DataError> {
        let cfg: Self = ron::from_str(source)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), DataError> {
        let mut seen = BTreeSet::new();
        for g in &self.generals {
            if g.id.trim().is_empty() || g.name.trim().is_empty() {
                return Err(DataError::InvalidConfig(
                    "general id and name must not be empty".to_string(),
                ));
            }
            if !seen.insert(&g.id) {
                return Err(DataError::InvalidConfig(format!(
                    "duplicate general id '{}'",
                    g.id
                )));
            }
            if g.country_tag.len() != 3 || !g.country_tag.bytes().all(|b| b.is_ascii_uppercase()) {
                return Err(DataError::InvalidConfig(format!(
                    "invalid country tag '{}' for general '{}'",
                    g.country_tag, g.id
                )));
            }
            for (stat, val) in [
                ("attack", g.attack),
                ("defense", g.defense),
                ("logistics", g.logistics),
            ] {
                if !(1..=5).contains(&val) {
                    return Err(DataError::InvalidConfig(format!(
                        "general '{}' {stat} must be in 1..=5 (got {val})",
                        g.id
                    )));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_generals_config() {
        let cfg =
            GeneralsConfig::from_ron_str(include_str!("../../../assets/data/generals_config.ron"))
                .expect("generals_config.ron must parse and validate");
        assert!(cfg.generals.len() >= 30);
        assert!(cfg.generals.iter().any(|g| g.id == "ger_guderian"));
        assert!(cfg.generals.iter().any(|g| g.id == "sov_zhukov"));
        assert!(cfg.generals.iter().any(|g| g.id == "chi_xue_yue"));
    }
}
