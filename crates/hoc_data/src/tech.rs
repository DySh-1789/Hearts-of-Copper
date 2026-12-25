use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::DataError;

/// HoI1-style research branches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TechBranch {
    Infantry,
    Armor,
    Industry,
    Doctrine,
    Air,
    Naval,
}

impl TechBranch {
    pub const ALL: [TechBranch; 6] = [
        TechBranch::Infantry,
        TechBranch::Armor,
        TechBranch::Industry,
        TechBranch::Doctrine,
        TechBranch::Air,
        TechBranch::Naval,
    ];

    pub fn loc_key(self) -> &'static str {
        match self {
            TechBranch::Infantry => "tech-branch-infantry",
            TechBranch::Armor => "tech-branch-armor",
            TechBranch::Industry => "tech-branch-industry",
            TechBranch::Doctrine => "tech-branch-doctrine",
            TechBranch::Air => "tech-branch-air",
            TechBranch::Naval => "tech-branch-naval",
        }
    }
}

/// Deterministic stat modifier or unlock granted upon completing a technology.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum TechEffect {
    AttackBonusPct(u16),
    DefenseBonusPct(u16),
    SpeedBonusPct(u16),
    OrgBonusFlat(u16),
    IcEfficiencyPct(u16),
    SupplyOutputPct(u16),
    ManpowerGrowthPct(u16),
    UnlockUnit(String),
}

/// Static definition of a single technology node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TechNodeDef {
    pub id: String,
    pub name_key: String,
    pub branch: TechBranch,
    pub year: i32,
    pub cost_days: u32,
    pub ic_per_slot: u16,
    pub prerequisites: Vec<String>,
    pub effects: Vec<TechEffect>,
}

/// Root technology tree configuration loaded from `assets/data/tech_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TechConfig {
    pub max_slots: usize,
    pub technologies: Vec<TechNodeDef>,
}

impl TechConfig {
    pub fn from_ron_str(source: &str) -> Result<Self, DataError> {
        let cfg: Self = ron::from_str(source)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), DataError> {
        if self.max_slots == 0 {
            return Err(DataError::InvalidConfig(
                "max_slots must be > 0".to_string(),
            ));
        }
        let mut ids = BTreeSet::new();
        for t in &self.technologies {
            if t.id.trim().is_empty() || t.cost_days == 0 || !ids.insert(t.id.as_str()) {
                return Err(DataError::InvalidConfig(format!(
                    "invalid or duplicate tech id '{}'",
                    t.id
                )));
            }
        }
        for t in &self.technologies {
            for prereq in &t.prerequisites {
                if !ids.contains(prereq.as_str()) {
                    return Err(DataError::InvalidConfig(format!(
                        "tech '{}' references unknown prerequisite '{prereq}'",
                        t.id
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn tech(&self, id: &str) -> Option<&TechNodeDef> {
        self.technologies.iter().find(|t| t.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_tech_config() {
        let raw = include_str!("../../../assets/data/tech_config.ron");
        let cfg = TechConfig::from_ron_str(raw).expect("tech_config.ron must validate");
        assert_eq!(cfg.max_slots, 3);
        assert!(cfg.tech("heavy_armor_40").is_some());
        assert!(cfg.tech("mechanized_inf_41").is_some());
    }
}
