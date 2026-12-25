use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::DataError;

/// Warship hull class for Stage 12 naval warfare.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ShipKind {
    Destroyer,
    Cruiser,
    Battleship,
    Submarine,
    Carrier,
}

impl ShipKind {
    pub const ALL: [ShipKind; 5] = [
        ShipKind::Destroyer,
        ShipKind::Cruiser,
        ShipKind::Battleship,
        ShipKind::Submarine,
        ShipKind::Carrier,
    ];

    pub fn loc_key(self) -> &'static str {
        match self {
            ShipKind::Destroyer => "nav-ship-dd",
            ShipKind::Cruiser => "nav-ship-cl",
            ShipKind::Battleship => "nav-ship-bb",
            ShipKind::Submarine => "nav-ship-ss",
            ShipKind::Carrier => "nav-ship-cv",
        }
    }

    pub fn short_code(self) -> &'static str {
        match self {
            ShipKind::Destroyer => "DD",
            ShipKind::Cruiser => "CA",
            ShipKind::Battleship => "BB",
            ShipKind::Submarine => "SS",
            ShipKind::Carrier => "CV",
        }
    }

    pub fn production_item_id(self) -> &'static str {
        match self {
            ShipKind::Destroyer => "destroyer_ship",
            ShipKind::Cruiser => "cruiser_ship",
            ShipKind::Battleship => "battleship_ship",
            ShipKind::Submarine => "submarine_ship",
            ShipKind::Carrier => "carrier_ship",
        }
    }

    pub fn from_production_item(item_id: &str) -> Option<Self> {
        match item_id {
            "destroyer_ship" => Some(ShipKind::Destroyer),
            "cruiser_ship" => Some(ShipKind::Cruiser),
            "battleship_ship" => Some(ShipKind::Battleship),
            "submarine_ship" => Some(ShipKind::Submarine),
            "carrier_ship" => Some(ShipKind::Carrier),
            _ => None,
        }
    }
}

/// Static statistics for a warship class loaded from `assets/data/naval_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShipDef {
    pub kind: ShipKind,
    pub name_key: String,
    pub surface_attack: u16,
    pub torpedo_attack: u16,
    pub armor: u16,
    pub max_hp: u16,
    pub oil_per_day: u16,
    pub convoy_raid: u16,
}

/// Root naval configuration loaded from `assets/data/naval_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NavalConfig {
    pub ship_defs: Vec<ShipDef>,
    pub starting_fleets: BTreeMap<String, Vec<(ShipKind, u32)>>,
}

impl NavalConfig {
    pub fn from_ron_str(source: &str) -> Result<Self, DataError> {
        let cfg: Self = ron::from_str(source)?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), DataError> {
        let mut kinds = BTreeSet::new();
        for def in &self.ship_defs {
            if !kinds.insert(def.kind) || def.max_hp == 0 {
                return Err(DataError::InvalidConfig(format!(
                    "invalid or duplicate ship def {:?}",
                    def.kind
                )));
            }
        }
        Ok(())
    }

    pub fn ship_def(&self, kind: ShipKind) -> Option<&ShipDef> {
        self.ship_defs.iter().find(|d| d.kind == kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_naval_config() {
        let raw = include_str!("../../../assets/data/naval_config.ron");
        let cfg = NavalConfig::from_ron_str(raw).expect("naval_config.ron must validate");
        assert_eq!(cfg.ship_defs.len(), 5);
        assert!(cfg.ship_def(ShipKind::Carrier).is_some());
        assert!(cfg.starting_fleets.contains_key("ENG"));
    }
}
