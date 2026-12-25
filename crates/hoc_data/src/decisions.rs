use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::DataError;
use crate::events::{Effect, Trigger};

/// Data-driven national decision definition loaded from `assets/data/decisions_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionDef {
    pub id: String,
    pub name_key: String,
    pub desc_key: String,
    /// Empty means available to all nations; otherwise restricted to listed tags.
    pub allowed_tags: Vec<String>,
    pub cost_supplies: i32,
    pub cost_oil: i32,
    pub repeatable: bool,
    pub cooldown_days: u32,
    pub trigger: Trigger,
    pub effects: Vec<Effect>,
}

/// Root catalog of national decisions loaded from `assets/data/decisions_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecisionsConfig {
    pub decisions: Vec<DecisionDef>,
}

impl DecisionsConfig {
    pub fn from_ron_str(source: &str) -> Result<Self, DataError> {
        let cfg: Self = ron::from_str(source)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), DataError> {
        let mut ids = BTreeSet::new();
        for dec in &self.decisions {
            if dec.id.trim().is_empty() || !ids.insert(dec.id.as_str()) {
                return Err(DataError::InvalidConfig(format!(
                    "invalid or duplicate decision id '{}'",
                    dec.id
                )));
            }
            if dec.cost_supplies < 0 || dec.cost_oil < 0 {
                return Err(DataError::InvalidConfig(format!(
                    "decision '{}' cannot have negative costs",
                    dec.id
                )));
            }
        }
        Ok(())
    }

    pub fn decision(&self, id: &str) -> Option<&DecisionDef> {
        self.decisions.iter().find(|d| d.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_decisions_config() {
        let raw = include_str!("../../../assets/data/decisions_config.ron");
        let cfg = DecisionsConfig::from_ron_str(raw).expect("decisions_config.ron must validate");
        assert!(cfg.decisions.len() >= 10);
        assert!(cfg.decision("army_exercises").is_some());
        assert!(cfg.decision("evacuate_industry").is_some());
    }
}
