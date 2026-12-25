pub mod ai;
pub mod air;
pub mod config;
pub mod decisions;
pub mod diplomacy;
pub mod economy;
pub mod events;
pub mod generals;
pub mod loc;
pub mod map;
pub mod military;
pub mod naval;
pub mod tech;
pub mod templates;

use thiserror::Error;

/// Errors returned while loading or validating game data and localization files.
#[derive(Debug, Error)]
pub enum DataError {
    #[error("failed to parse RON data: {0}")]
    RonParse(#[from] ron::error::SpannedError),

    #[error("invalid game configuration: {0}")]
    InvalidConfig(String),

    #[error("failed to parse Fluent resource: {0}")]
    FluentParse(String),

    #[error("invalid locale identifier '{0}': {1}")]
    InvalidLocale(String, String),
}
