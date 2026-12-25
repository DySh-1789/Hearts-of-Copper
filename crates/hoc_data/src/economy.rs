use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::DataError;

/// Integer resource bundle stored in RON configs (whole units per stockpile or daily bonus).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ResourceBundleDef {
    pub energy: i64,
    pub metal: i64,
    pub rares: i64,
    pub oil: i64,
    pub supplies: i64,
}

/// IC allocation slider percentages (normalized to 100 in simulation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IcSharesDef {
    pub consumer: u8,
    pub production: u8,
    pub supplies: u8,
}

/// Provincial construction category built through the industrial production queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum BuildingKind {
    Factory,
    Infrastructure,
    LandFort,
    Port,
    AntiAir,
}

impl BuildingKind {
    pub fn max_level(self) -> u8 {
        match self {
            BuildingKind::Factory => 20,
            BuildingKind::Infrastructure => 5,
            BuildingKind::LandFort => 5,
            BuildingKind::Port => 3,
            BuildingKind::AntiAir => 5,
        }
    }

    pub fn loc_key(self) -> &'static str {
        match self {
            BuildingKind::Factory => "bldg-factory",
            BuildingKind::Infrastructure => "bldg-infra",
            BuildingKind::LandFort => "bldg-fort",
            BuildingKind::Port => "bldg-port",
            BuildingKind::AntiAir => "bldg-aa",
        }
    }
}

/// A buildable item in the production queue (divisions, factories, provincial buildings).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductionItemDef {
    pub id: String,
    pub name_key: String,
    pub cost_ic_days: u32,
    pub manpower_thousands: u32,
    pub adds_province_ic: u16,
    #[serde(default)]
    pub adds_building: Option<BuildingKind>,
    #[serde(default)]
    pub requires_tech: Option<String>,
}

/// Starting economic profile override for a specific country tag.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountryEconProfile {
    pub stockpile: ResourceBundleDef,
    pub starting_manpower_k: u32,
    pub consumer_demand_pct: u8,
    pub shares: IcSharesDef,
    pub ic_bonus: u16,
    pub resource_bonus: ResourceBundleDef,
    pub pop_millions: u32,
    pub initial_satisfaction_pct: u8,
}

/// Root economy configuration loaded from `assets/data/economy_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EconomyConfig {
    /// Tenths of energy consumed per 1 IC-day (20 = 2.0 energy).
    pub ic_energy_tenths: u32,
    /// Tenths of metal consumed per 1 IC-day (10 = 1.0 metal).
    pub ic_metal_tenths: u32,
    /// Tenths of rare materials consumed per 1 IC-day (5 = 0.5 rares).
    pub ic_rares_tenths: u32,
    /// Tenths of supplies produced per 1 IC-day allocated to supplies (40 = 4.0 supplies).
    pub supplies_per_ic_tenths: u32,
    /// Tenths of thousand manpower gained per million population per day.
    pub manpower_growth_per_million_tenths: u32,
    pub default_consumer_demand_pct: u8,
    pub default_shares: IcSharesDef,
    pub default_stockpile: ResourceBundleDef,
    pub production_items: Vec<ProductionItemDef>,
    pub country_profiles: BTreeMap<String, CountryEconProfile>,
}

impl EconomyConfig {
    pub fn from_ron_str(source: &str) -> Result<Self, DataError> {
        let cfg: Self = ron::from_str(source)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), DataError> {
        if self.production_items.is_empty() {
            return Err(DataError::InvalidConfig(
                "production_items must not be empty".to_string(),
            ));
        }
        let mut seen = std::collections::BTreeSet::new();
        for item in &self.production_items {
            if item.id.trim().is_empty() || item.cost_ic_days == 0 {
                return Err(DataError::InvalidConfig(format!(
                    "invalid production item '{}'",
                    item.id
                )));
            }
            if !seen.insert(item.id.as_str()) {
                return Err(DataError::InvalidConfig(format!(
                    "duplicate production item '{}'",
                    item.id
                )));
            }
        }
        for (tag, profile) in &self.country_profiles {
            if tag.len() != 3 || !tag.bytes().all(|b| b.is_ascii_uppercase()) {
                return Err(DataError::InvalidConfig(format!(
                    "invalid economy profile tag '{tag}'"
                )));
            }
            if profile.initial_satisfaction_pct > 100 || profile.consumer_demand_pct > 100 {
                return Err(DataError::InvalidConfig(format!(
                    "percentage out of range in economy profile '{tag}'"
                )));
            }
        }
        Ok(())
    }

    pub fn item(&self, id: &str) -> Option<&ProductionItemDef> {
        self.production_items.iter().find(|i| i.id == id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_economy_config() {
        let raw = include_str!("../../../assets/data/economy_config.ron");
        let cfg = EconomyConfig::from_ron_str(raw).expect("economy_config.ron must validate");
        assert!(cfg.country_profiles.contains_key("GER"));
        assert!(cfg.country_profiles.contains_key("MAN"));
        assert!(cfg.country_profiles.contains_key("MEN"));
        assert!(cfg.item("infantry_div").is_some());
        assert!(cfg.item("factory").is_some());
    }
}
