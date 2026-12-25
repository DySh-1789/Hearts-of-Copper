use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::DataError;
use crate::tech::TechBranch;

/// Utility AI tuning weights loaded from `assets/data/ai_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiConfig {
    pub eval_interval_days: u32,
    pub max_queue_len: usize,
    pub min_attack_power_ratio_pct: u16,
    pub peacetime_supply_target: u32,
    pub consumer_buffer_pct: u8,
    pub weight_factory: u32,
    pub weight_infantry: u32,
    pub weight_motorized: u32,
    pub weight_armor: u32,
    pub weight_mech_inf: u32,
    pub weight_heavy_armor: u32,
    pub branch_weights: BTreeMap<TechBranch, u32>,
}

impl AiConfig {
    pub fn from_ron_str(source: &str) -> Result<Self, DataError> {
        let cfg: Self = ron::from_str(source)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), DataError> {
        if self.eval_interval_days == 0 {
            return Err(DataError::InvalidConfig(
                "eval_interval_days must be > 0".to_string(),
            ));
        }
        if self.max_queue_len == 0 {
            return Err(DataError::InvalidConfig(
                "max_queue_len must be > 0".to_string(),
            ));
        }
        Ok(())
    }

    pub fn branch_weight(&self, branch: TechBranch) -> u32 {
        self.branch_weights.get(&branch).copied().unwrap_or(50)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_ai_config() {
        let raw = include_str!("../../../assets/data/ai_config.ron");
        let cfg = AiConfig::from_ron_str(raw).expect("ai_config.ron must validate");
        assert!(cfg.max_queue_len >= 1);
        assert!(cfg.branch_weight(TechBranch::Industry) > 0);
    }
}
