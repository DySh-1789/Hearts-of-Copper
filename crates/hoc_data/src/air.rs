use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::DataError;

/// Air wing role category for Stage 11 aviation warfare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AirWingKind {
    Fighter,
    Cas,
    TacticalBomber,
    StrategicBomber,
}

impl AirWingKind {
    pub const ALL: [AirWingKind; 4] = [
        AirWingKind::Fighter,
        AirWingKind::Cas,
        AirWingKind::TacticalBomber,
        AirWingKind::StrategicBomber,
    ];

    pub fn loc_key(self) -> &'static str {
        match self {
            AirWingKind::Fighter => "air-kind-fighter",
            AirWingKind::Cas => "air-kind-cas",
            AirWingKind::TacticalBomber => "air-kind-tac",
            AirWingKind::StrategicBomber => "air-kind-strat",
        }
    }

    pub fn production_item_id(self) -> &'static str {
        match self {
            AirWingKind::Fighter => "fighter_wing",
            AirWingKind::Cas => "cas_wing",
            AirWingKind::TacticalBomber => "tac_bomber_wing",
            AirWingKind::StrategicBomber => "strat_bomber_wing",
        }
    }

    pub fn from_production_item(item_id: &str) -> Option<Self> {
        match item_id {
            "fighter_wing" => Some(AirWingKind::Fighter),
            "cas_wing" => Some(AirWingKind::Cas),
            "tac_bomber_wing" => Some(AirWingKind::TacticalBomber),
            "strat_bomber_wing" => Some(AirWingKind::StrategicBomber),
            _ => None,
        }
    }
}

/// Static statistics for one air wing class loaded from `assets/data/air_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AirWingDef {
    pub kind: AirWingKind,
    pub name_key: String,
    pub air_attack: u16,
    pub air_defense: u16,
    pub ground_support_pct: u16,
    pub strat_bombing: u16,
    pub max_strength: u16,
    pub oil_per_day: u16,
}

/// Root aviation config loaded from `assets/data/air_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AirConfig {
    pub aa_mitigation_per_lvl_pct: u16,
    pub aa_damage_per_lvl: u16,
    pub wing_defs: Vec<AirWingDef>,
    pub starting_wings: BTreeMap<String, Vec<(AirWingKind, u32)>>,
}

impl AirConfig {
    pub fn from_ron_str(source: &str) -> Result<Self, DataError> {
        let cfg: Self = ron::from_str(source)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), DataError> {
        let mut kinds = BTreeSet::new();
        for def in &self.wing_defs {
            if !kinds.insert(def.kind) || def.max_strength == 0 {
                return Err(DataError::InvalidConfig(format!(
                    "invalid or duplicate air wing def {:?}",
                    def.kind
                )));
            }
        }
        Ok(())
    }

    pub fn wing_def(&self, kind: AirWingKind) -> Option<&AirWingDef> {
        self.wing_defs.iter().find(|d| d.kind == kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_air_config() {
        let raw = include_str!("../../../assets/data/air_config.ron");
        let cfg = AirConfig::from_ron_str(raw).expect("air_config.ron must validate");
        assert_eq!(cfg.wing_defs.len(), 4);
        assert!(cfg.wing_def(AirWingKind::Fighter).is_some());
        assert!(cfg.starting_wings.contains_key("GER"));
    }
}
