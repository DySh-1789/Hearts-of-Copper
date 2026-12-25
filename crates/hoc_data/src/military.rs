use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::DataError;
use crate::map::TerrainType;

/// Static combat and logistics statistics for a division archetype.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnitKindDef {
    pub id: String,
    pub name_key: String,
    pub short_code: String,
    pub max_strength: u32,
    pub max_org: u32,
    pub soft_attack: u32,
    pub hard_attack: u32,
    pub defense: u32,
    pub speed_kph: u32,
    pub supply_per_day_tenths: u32,
    pub oil_per_day_tenths: u32,
    pub armor_weight_pct: u8,
}

/// Terrain modifiers for land combat and movement speed (percentage, 100 = neutral).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TerrainCombatMod {
    pub attack_pct: u16,
    pub defense_pct: u16,
    pub move_cost_pct: u16,
}

/// Spawn anchor used by starting order-of-battle definitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpawnAnchor {
    Capital,
    Coastal,
}

/// A batch of starting divisions defined in `military_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartingUnitDef {
    pub unit_type: String,
    pub count: u32,
    pub spawn: SpawnAnchor,
}

/// Root military configuration loaded from `assets/data/military_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MilitaryConfig {
    pub base_move_hours: u32,
    pub amphibious_attack_pct: u16,
    pub out_of_supply_combat_pct: u16,
    pub out_of_supply_attrition_tenths: u32,
    pub org_regen_per_hour_tenths: u32,
    pub unit_types: Vec<UnitKindDef>,
    pub terrain_mods: BTreeMap<TerrainType, TerrainCombatMod>,
    pub dockyard_bonus: BTreeMap<String, u32>,
    pub starting_armies: BTreeMap<String, Vec<StartingUnitDef>>,
}

impl MilitaryConfig {
    pub fn from_ron_str(source: &str) -> Result<Self, DataError> {
        let cfg: Self = ron::from_str(source)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), DataError> {
        if self.unit_types.is_empty() {
            return Err(DataError::InvalidConfig(
                "unit_types must not be empty".to_string(),
            ));
        }
        if self.base_move_hours == 0 {
            return Err(DataError::InvalidConfig(
                "base_move_hours must be > 0".to_string(),
            ));
        }
        let mut ids = std::collections::BTreeSet::new();
        for ut in &self.unit_types {
            if ut.id.trim().is_empty()
                || ut.max_strength == 0
                || ut.max_org == 0
                || ut.speed_kph == 0
            {
                return Err(DataError::InvalidConfig(format!(
                    "invalid unit type '{}'",
                    ut.id
                )));
            }
            if !ids.insert(ut.id.as_str()) {
                return Err(DataError::InvalidConfig(format!(
                    "duplicate unit type '{}'",
                    ut.id
                )));
            }
        }
        for (tag, list) in &self.starting_armies {
            if tag.len() != 3 || !tag.bytes().all(|b| b.is_ascii_uppercase()) {
                return Err(DataError::InvalidConfig(format!(
                    "invalid starting army tag '{tag}'"
                )));
            }
            for entry in list {
                if !ids.contains(entry.unit_type.as_str()) {
                    return Err(DataError::InvalidConfig(format!(
                        "starting army for '{tag}' references unknown unit '{}'",
                        entry.unit_type
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn unit_type(&self, id: &str) -> Option<&UnitKindDef> {
        self.unit_types.iter().find(|u| u.id == id)
    }

    pub fn terrain_mod(&self, terrain: TerrainType) -> TerrainCombatMod {
        self.terrain_mods
            .get(&terrain)
            .copied()
            .unwrap_or(TerrainCombatMod {
                attack_pct: 100,
                defense_pct: 100,
                move_cost_pct: 100,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_military_config() {
        let raw = include_str!("../../../assets/data/military_config.ron");
        let cfg = MilitaryConfig::from_ron_str(raw).expect("military_config.ron must validate");
        assert!(cfg.unit_type("infantry_div").is_some());
        assert!(cfg.unit_type("armor_div").is_some());
        assert!(cfg.starting_armies.contains_key("GER"));
        assert!(cfg.starting_armies.contains_key("POL"));
        assert!(cfg.starting_armies.contains_key("MAN"));
    }
}
