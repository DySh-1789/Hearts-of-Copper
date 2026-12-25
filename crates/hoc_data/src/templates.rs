use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::DataError;

/// Combat battalion categories placed inside a division template's 3x3 grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum BattalionKind {
    Infantry,
    Motorized,
    Mechanized,
    LightArmor,
    MediumArmor,
    HeavyArmor,
}

impl BattalionKind {
    pub const ALL: [BattalionKind; 6] = [
        BattalionKind::Infantry,
        BattalionKind::Motorized,
        BattalionKind::Mechanized,
        BattalionKind::LightArmor,
        BattalionKind::MediumArmor,
        BattalionKind::HeavyArmor,
    ];

    pub fn loc_key(self) -> &'static str {
        match self {
            BattalionKind::Infantry => "bat-infantry",
            BattalionKind::Motorized => "bat-motorized",
            BattalionKind::Mechanized => "bat-mechanized",
            BattalionKind::LightArmor => "bat-light-armor",
            BattalionKind::MediumArmor => "bat-medium-armor",
            BattalionKind::HeavyArmor => "bat-heavy-armor",
        }
    }

    pub fn short_code(self) -> &'static str {
        match self {
            BattalionKind::Infantry => "INF",
            BattalionKind::Motorized => "MOT",
            BattalionKind::Mechanized => "MEC",
            BattalionKind::LightArmor => "LT",
            BattalionKind::MediumArmor => "MT",
            BattalionKind::HeavyArmor => "HT",
        }
    }
}

/// Support company categories attached to a division template's 3 support slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum SupportKind {
    Artillery,
    AntiTank,
    Engineers,
    Recon,
    Logistics,
}

impl SupportKind {
    pub const ALL: [SupportKind; 5] = [
        SupportKind::Artillery,
        SupportKind::AntiTank,
        SupportKind::Engineers,
        SupportKind::Recon,
        SupportKind::Logistics,
    ];

    pub fn loc_key(self) -> &'static str {
        match self {
            SupportKind::Artillery => "sup-artillery",
            SupportKind::AntiTank => "sup-antitank",
            SupportKind::Engineers => "sup-engineers",
            SupportKind::Recon => "sup-recon",
            SupportKind::Logistics => "sup-logistics",
        }
    }

    pub fn short_code(self) -> &'static str {
        match self {
            SupportKind::Artillery => "ART",
            SupportKind::AntiTank => "AT",
            SupportKind::Engineers => "ENG",
            SupportKind::Recon => "REC",
            SupportKind::Logistics => "LOG",
        }
    }
}

/// Integer combat and cost contribution of a single battalion or support company.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ComponentStatsDef {
    pub soft_attack: u32,
    pub hard_attack: u32,
    pub defense: u32,
    pub armor_weight: u32,
    pub speed_kph: u32,
    pub cost_ic_days: u32,
    pub manpower_k: u32,
    pub supply_tenths: u32,
    pub oil_tenths: u32,
    pub org_bonus: i16,
    pub speed_pct_bonus: i16,
    pub supply_save_pct: u8,
    pub entrench_defense_bonus: u8,
}

/// Configuration loaded from `assets/data/templates_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TemplatesConfig {
    pub battalion_edit_xp_cost: u32,
    pub support_edit_xp_cost: u32,
    pub new_template_xp_cost: u32,
    pub battalions: BTreeMap<BattalionKind, ComponentStatsDef>,
    pub support: BTreeMap<SupportKind, ComponentStatsDef>,
}

impl TemplatesConfig {
    pub fn from_ron_str(source: &str) -> Result<Self, DataError> {
        let cfg: Self = ron::from_str(source)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), DataError> {
        for kind in BattalionKind::ALL {
            if !self.battalions.contains_key(&kind) {
                return Err(DataError::InvalidConfig(format!(
                    "missing stats for battalion {kind:?}"
                )));
            }
        }
        for kind in SupportKind::ALL {
            if !self.support.contains_key(&kind) {
                return Err(DataError::InvalidConfig(format!(
                    "missing stats for support {kind:?}"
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
    fn parses_default_templates_config() {
        let cfg = TemplatesConfig::from_ron_str(include_str!(
            "../../../assets/data/templates_config.ron"
        ))
        .expect("templates_config.ron must parse and validate");
        assert_eq!(cfg.battalions.len(), BattalionKind::ALL.len());
        assert_eq!(cfg.support.len(), SupportKind::ALL.len());
    }
}
