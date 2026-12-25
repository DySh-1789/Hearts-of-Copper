use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::ai::AiState;
use crate::diplomacy::DiplomacyState;
use crate::economy::EconomyState;
use crate::events::EventsState;
use crate::military::MilitaryState;
use crate::tech::TechState;
use crate::{SimClock, SimRng};

/// Current binary save format version.
pub const SAVE_FORMAT_VERSION: u32 = 5;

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
}

#[derive(Debug, Error)]
pub enum SaveError {
    #[error("failed to encode save payload: {0}")]
    Encode(#[from] postcard::Error),

    #[error("compression error: {0}")]
    Io(#[from] std::io::Error),

    #[error("unsupported save format version {found} (expected {expected})")]
    VersionMismatch { found: u32, expected: u32 },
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::GameDate;
    use hoc_data::config::GameConfig;

    #[test]
    fn roundtrips_save_with_postcard_and_zstd() {
        let cfg = GameConfig::from_ron_str(include_str!("../../../assets/data/game_config.ron"))
            .expect("valid config");
        let mut clock = SimClock::from_config(&cfg);
        clock.step_hour();
        clock.step_hour();
        let mut rng = SimRng::from_seed(1337);
        let expected_next = rng.next_u64();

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
        };
        let bytes = encode_save(&save).expect("encode must succeed");
        let mut loaded = decode_save(&bytes).expect("decode must succeed");

        assert_eq!(loaded.clock.date, GameDate::new(1936, 1, 1, 2));
        assert_eq!(loaded.clock, clock);
        assert_eq!(loaded.rng.next_u64(), rng.next_u64());
        assert_ne!(expected_next, 0);
    }
}
