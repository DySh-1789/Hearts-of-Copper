use serde::{Deserialize, Serialize};

use crate::DataError;

/// Terrain categories used for movement/combat modifiers and the Terrain map mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum TerrainType {
    Plains,
    Forest,
    Hills,
    Mountain,
    Desert,
    Marsh,
    Urban,
    Ocean,
}

impl TerrainType {
    /// Base display RGB color in the Terrain map mode.
    pub fn display_rgb(self) -> [u8; 3] {
        match self {
            TerrainType::Plains => [156, 178, 108],
            TerrainType::Forest => [84, 128, 74],
            TerrainType::Hills => [162, 138, 96],
            TerrainType::Mountain => [130, 120, 118],
            TerrainType::Desert => [216, 192, 132],
            TerrainType::Marsh => [96, 122, 112],
            TerrainType::Urban => [158, 146, 142],
            TerrainType::Ocean => [38, 78, 120],
        }
    }

    /// Fluent localization key for this terrain category.
    pub fn loc_key(self) -> &'static str {
        match self {
            TerrainType::Plains => "terrain-plains",
            TerrainType::Forest => "terrain-forest",
            TerrainType::Hills => "terrain-hills",
            TerrainType::Mountain => "terrain-mountain",
            TerrainType::Desert => "terrain-desert",
            TerrainType::Marsh => "terrain-marsh",
            TerrainType::Urban => "terrain-urban",
            TerrainType::Ocean => "terrain-ocean",
        }
    }
}

/// Distinguishes walkable land provinces from maritime sea zones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProvinceKind {
    Land,
    Sea,
}

/// Static political metadata for a country present in the 1936 scenario.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountryMeta {
    pub tag: String,
    pub name: String,
    pub color: [u8; 3],
    pub capital_province: Option<u32>,
    pub is_major: bool,
}

/// Static metadata for a single land province or sea zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProvinceMeta {
    pub id: u32,
    /// Unique visually distinct pixel color in `assets/map/provinces.png`.
    pub rgb: [u8; 3],
    pub name: String,
    pub kind: ProvinceKind,
    pub terrain: TerrainType,
    pub owner_tag: Option<String>,
    /// Centroid pixel coordinates `[x, y]` in the map bitmap.
    pub centroid: [u32; 2],
    pub pixel_count: u32,
    pub is_coastal: bool,
    pub is_capital: bool,
    pub victory_points: u16,
    /// Sorted unique adjacent province IDs (land-land, land-sea, sea-sea).
    pub neighbors: Vec<u32>,
}

/// Full world map metadata loaded from `assets/map/world_map.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorldMapData {
    pub map_width: u32,
    pub map_height: u32,
    pub projection: String,
    pub countries: Vec<CountryMeta>,
    pub provinces: Vec<ProvinceMeta>,
}

impl WorldMapData {
    pub fn from_ron_str(source: &str) -> Result<Self, DataError> {
        let data: Self = ron::from_str(source)?;
        data.validate()?;
        Ok(data)
    }

    pub fn to_ron_string(&self) -> Result<String, DataError> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::new().compact_arrays(true))
            .map_err(|e| DataError::InvalidConfig(format!("failed to serialize map RON: {e}")))
    }

    /// Validates dimensions, unique province IDs/colors, and country tag references.
    pub fn validate(&self) -> Result<(), DataError> {
        if self.map_width == 0 || self.map_height == 0 {
            return Err(DataError::InvalidConfig(
                "map dimensions must be positive".to_string(),
            ));
        }

        let mut tags = std::collections::BTreeSet::new();
        for c in &self.countries {
            if c.tag.len() != 3 || !c.tag.bytes().all(|b| b.is_ascii_uppercase()) {
                return Err(DataError::InvalidConfig(format!(
                    "invalid country tag '{}'",
                    c.tag
                )));
            }
            if !tags.insert(c.tag.as_str()) {
                return Err(DataError::InvalidConfig(format!(
                    "duplicate country tag '{}'",
                    c.tag
                )));
            }
        }

        let mut ids = std::collections::BTreeSet::new();
        let mut colors = std::collections::BTreeSet::new();
        for p in &self.provinces {
            if p.id == 0 {
                return Err(DataError::InvalidConfig(
                    "province id 0 is reserved for unassigned background".to_string(),
                ));
            }
            if !ids.insert(p.id) {
                return Err(DataError::InvalidConfig(format!(
                    "duplicate province id {}",
                    p.id
                )));
            }
            if !colors.insert(p.rgb) {
                return Err(DataError::InvalidConfig(format!(
                    "duplicate province RGB {:?} on id {}",
                    p.rgb, p.id
                )));
            }
            if let Some(tag) = &p.owner_tag
                && !tags.contains(tag.as_str())
            {
                return Err(DataError::InvalidConfig(format!(
                    "province {} references unknown owner tag '{}'",
                    p.id, tag
                )));
            }
        }

        Ok(())
    }

    pub fn land_count(&self) -> usize {
        self.provinces
            .iter()
            .filter(|p| p.kind == ProvinceKind::Land)
            .count()
    }

    pub fn sea_count(&self) -> usize {
        self.provinces
            .iter()
            .filter(|p| p.kind == ProvinceKind::Sea)
            .count()
    }
}

/// Packs an RGB triplet into a 24-bit key `0x00RRGGBB`.
pub fn pack_rgb(rgb: [u8; 3]) -> u32 {
    (u32::from(rgb[0]) << 16) | (u32::from(rgb[1]) << 8) | u32::from(rgb[2])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_minimal_world_map() {
        let map = WorldMapData {
            map_width: 64,
            map_height: 32,
            projection: "miller".to_string(),
            countries: vec![CountryMeta {
                tag: "GER".to_string(),
                name: "Germany".to_string(),
                color: [90, 96, 100],
                capital_province: Some(1),
                is_major: true,
            }],
            provinces: vec![
                ProvinceMeta {
                    id: 1,
                    rgb: [10, 20, 30],
                    name: "Brandenburg".to_string(),
                    kind: ProvinceKind::Land,
                    terrain: TerrainType::Urban,
                    owner_tag: Some("GER".to_string()),
                    centroid: [32, 10],
                    pixel_count: 100,
                    is_coastal: false,
                    is_capital: true,
                    victory_points: 10,
                    neighbors: vec![2],
                },
                ProvinceMeta {
                    id: 2,
                    rgb: [40, 50, 120],
                    name: "Baltic Sea".to_string(),
                    kind: ProvinceKind::Sea,
                    terrain: TerrainType::Ocean,
                    owner_tag: None,
                    centroid: [33, 8],
                    pixel_count: 200,
                    is_coastal: false,
                    is_capital: false,
                    victory_points: 0,
                    neighbors: vec![1],
                },
            ],
        };
        let ron_text = map.to_ron_string().expect("serialize");
        let parsed = WorldMapData::from_ron_str(&ron_text).expect("roundtrip");
        assert_eq!(parsed.land_count(), 1);
        assert_eq!(parsed.sea_count(), 1);
    }

    #[test]
    fn parses_generated_world_map() {
        let raw = include_str!("../../../assets/map/world_map.ron");
        let parsed =
            WorldMapData::from_ron_str(raw).expect("generated world_map.ron must validate");
        assert_eq!(parsed.map_width, 8192);
        assert_eq!(parsed.map_height, 3584);
        assert_eq!(parsed.land_count(), 8000);
        assert_eq!(parsed.sea_count(), 500);
        assert!(parsed.countries.len() >= 60);
    }
}
