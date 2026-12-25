use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::ai::AiState;
use crate::air::AirState;
use crate::command::CommandState;
use crate::decisions::DecisionsState;
use crate::diplomacy::DiplomacyState;
use crate::economy::EconomyState;
use crate::events::EventsState;
use crate::military::MilitaryState;
use crate::naval::NavalState;
use crate::stats::CampaignStats;
use crate::tech::TechState;
use crate::templates::TemplateState;
use crate::{SimClock, SimRng};

/// Current binary save format version.
pub const SAVE_FORMAT_VERSION: u32 = 10;

/// File extension used for compressed `Hearts of Copper` save games.
pub const SAVE_FILE_EXT: &str = "hoc";

/// Metadata for a single save file discovered on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveMetadata {
    pub slot: String,
    pub path: PathBuf,
    pub modified_unix_secs: u64,
    pub size_bytes: u64,
}

/// Serializable snapshot of the deterministic simulation state.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveGame {
    pub format_version: u32,
    pub clock: SimClock,
    pub rng: SimRng,
    pub economy: EconomyState,
    pub military: MilitaryState,
    pub diplomacy: DiplomacyState,
    pub events: EventsState,
    pub tech: TechState,
    pub ai: AiState,
    pub command: CommandState,
    pub templates: TemplateState,
    pub decisions: DecisionsState,
    pub stats: CampaignStats,
    pub air: AirState,
    pub naval: NavalState,
}

#[derive(Debug, Error)]
pub enum SaveError {
    #[error("failed to encode save payload: {0}")]
    Encode(#[from] postcard::Error),

    #[error("I/O or compression error: {0}")]
    Io(#[from] std::io::Error),

    #[error("unsupported save format version {found} (expected {expected})")]
    VersionMismatch { found: u32, expected: u32 },
}

/// Sanitizes a user-supplied slot name to safe ASCII letters, digits, `-`, and `_`.
pub fn sanitize_slot_name(raw: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('_');
    if trimmed.is_empty() {
        "save".to_string()
    } else {
        trimmed.chars().take(48).collect()
    }
}

/// Returns the `.hoc` file path for a given save slot inside `dir`.
pub fn save_path_for_slot(dir: &Path, slot: &str) -> PathBuf {
    dir.join(format!("{}.{}", sanitize_slot_name(slot), SAVE_FILE_EXT))
}

/// Serializes a `SaveGame` using `postcard` and compresses it with `zstd`.
pub fn encode_save(save: &SaveGame) -> Result<Vec<u8>, SaveError> {
    let raw = postcard::to_stdvec(save)?;
    let compressed = zstd::encode_all(raw.as_slice(), 3)?;
    Ok(compressed)
}

/// Decompresses and deserializes a `SaveGame`, checking the format version.
pub fn decode_save(bytes: &[u8]) -> Result<SaveGame, SaveError> {
    let raw = zstd::decode_all(bytes)?;
    let save: SaveGame = postcard::from_bytes(&raw)?;
    if save.format_version != SAVE_FORMAT_VERSION {
        return Err(SaveError::VersionMismatch {
            found: save.format_version,
            expected: SAVE_FORMAT_VERSION,
        });
    }
    Ok(save)
}

/// Atomically writes a compressed `SaveGame` to `path` via a sibling temporary file.
pub fn save_to_file(save: &SaveGame, path: &Path) -> Result<(), SaveError> {
    let bytes = encode_save(save)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    let tmp_path = path.with_extension("hoc.tmp");
    fs::write(&tmp_path, &bytes)?;
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err.into());
    }
    Ok(())
}

/// Reads, decompresses, and validates a `SaveGame` from `path`.
pub fn load_from_file(path: &Path) -> Result<SaveGame, SaveError> {
    let bytes = fs::read(path)?;
    decode_save(&bytes)
}

/// Lists all `.hoc` save files in `dir`, sorted deterministically by slot name.
pub fn list_save_files(dir: &Path) -> Vec<SaveMetadata> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some(SAVE_FILE_EXT) {
            continue;
        }
        let Some(slot) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let modified_unix_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        out.push(SaveMetadata {
            slot: slot.to_string(),
            path,
            modified_unix_secs,
            size_bytes: meta.len(),
        });
    }
    out.sort_by(|a, b| a.slot.cmp(&b.slot));
    out
}

/// Deletes a save file from disk.
pub fn delete_save_file(path: &Path) -> Result<(), SaveError> {
    fs::remove_file(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::GameDate;
    use hoc_data::config::GameConfig;

    fn sample_save() -> (SimClock, SimRng, SaveGame) {
        let cfg = GameConfig::from_ron_str(include_str!("../../../assets/data/game_config.ron"))
            .expect("valid config");
        let mut clock = SimClock::from_config(&cfg);
        clock.step_hour();
        clock.step_hour();
        let mut rng = SimRng::from_seed(1337);
        let _ = rng.next_u64();

        let save = SaveGame {
            format_version: SAVE_FORMAT_VERSION,
            clock: clock.clone(),
            rng: rng.clone(),
            economy: EconomyState::default(),
            military: MilitaryState::default(),
            diplomacy: DiplomacyState::default(),
            events: EventsState::default(),
            tech: TechState::default(),
            ai: AiState::default(),
            command: CommandState::default(),
            templates: TemplateState::default(),
            decisions: DecisionsState::default(),
            stats: CampaignStats::default(),
            air: AirState::default(),
            naval: NavalState::default(),
        };
        (clock, rng, save)
    }

    #[test]
    fn roundtrips_save_with_postcard_and_zstd() {
        let (clock, mut rng, save) = sample_save();
        let bytes = encode_save(&save).expect("encode must succeed");
        let mut loaded = decode_save(&bytes).expect("decode must succeed");

        assert_eq!(loaded.clock.date, GameDate::new(1936, 1, 1, 2));
        assert_eq!(loaded.clock, clock);
        assert_eq!(loaded.rng.next_u64(), rng.next_u64());
    }

    #[test]
    fn rejects_wrong_save_version() {
        let (_, _, mut save) = sample_save();
        save.format_version = SAVE_FORMAT_VERSION + 1;
        let bytes = encode_save(&save).expect("encode must succeed");
        assert!(matches!(
            decode_save(&bytes),
            Err(SaveError::VersionMismatch { .. })
        ));
    }

    #[test]
    fn atomic_file_save_load_list_and_delete() {
        let dir = std::env::temp_dir().join(format!("hoc_save_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);

        let (clock, _, save) = sample_save();
        assert_eq!(sanitize_slot_name("../bad slot!"), "bad_slot");
        let path = save_path_for_slot(&dir, "Berlin 1936!");
        save_to_file(&save, &path).expect("save_to_file must succeed");

        let list = list_save_files(&dir);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].slot, "Berlin_1936");
        assert!(list[0].size_bytes > 0);

        let loaded = load_from_file(&path).expect("load_from_file must succeed");
        assert_eq!(loaded.clock, clock);

        delete_save_file(&path).expect("delete_save_file must succeed");
        assert!(list_save_files(&dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
