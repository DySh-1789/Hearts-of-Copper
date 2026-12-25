use serde::{Deserialize, Serialize};

use crate::DataError;

/// Core scenario configuration loaded from `assets/data/game_config.ron`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GameConfig {
    pub scenario_id: String,
    pub start_year: i32,
    pub start_month: u8,
    pub start_day: u8,
    pub end_year: i32,
    pub end_month: u8,
    pub end_day: u8,
    pub major_tags: Vec<String>,
}

impl GameConfig {
    /// Parses a `GameConfig` from a RON string and validates its fields.
    pub fn from_ron_str(source: &str) -> Result<Self, DataError> {
        let cfg: Self = ron::from_str(source)?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Validates date bounds, scenario identifier, and country tags.
    pub fn validate(&self) -> Result<(), DataError> {
        if self.scenario_id.trim().is_empty() {
            return Err(DataError::InvalidConfig(
                "scenario_id must not be empty".to_string(),
            ));
        }

        validate_ymd(self.start_year, self.start_month, self.start_day)?;
        validate_ymd(self.end_year, self.end_month, self.end_day)?;

        if (self.end_year, self.end_month, self.end_day)
            < (self.start_year, self.start_month, self.start_day)
        {
            return Err(DataError::InvalidConfig(
                "end date precedes start date".to_string(),
            ));
        }

        for tag in &self.major_tags {
            if tag.len() != 3 || !tag.bytes().all(|b| b.is_ascii_uppercase()) {
                return Err(DataError::InvalidConfig(format!(
                    "country tag '{tag}' must be 3 uppercase ASCII letters"
                )));
            }
        }

        Ok(())
    }
}

/// Returns true if `year` is a leap year in the proleptic Gregorian calendar.
pub fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Returns the number of days in the given month (1..=12).
pub fn days_in_month(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

fn validate_ymd(year: i32, month: u8, day: u8) -> Result<(), DataError> {
    let max_day = days_in_month(year, month);
    if max_day == 0 {
        return Err(DataError::InvalidConfig(format!(
            "invalid month {month} in year {year}"
        )));
    }
    if day == 0 || day > max_day {
        return Err(DataError::InvalidConfig(format!(
            "invalid day {day} for {year:04}-{month:02}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_default_game_config() {
        let raw = include_str!("../../../assets/data/game_config.ron");
        let cfg = GameConfig::from_ron_str(raw).expect("game_config.ron must be valid");
        assert_eq!(cfg.start_year, 1936);
        assert_eq!(cfg.end_year, 1948);
        assert_eq!(cfg.major_tags.len(), 7);
    }

    #[test]
    fn rejects_invalid_tag() {
        let raw = r#"(
            scenario_id: "test",
            start_year: 1936, start_month: 1, start_day: 1,
            end_year: 1948, end_month: 12, end_day: 31,
            major_tags: ["ger"],
        )"#;
        assert!(GameConfig::from_ron_str(raw).is_err());
    }

    #[test]
    fn rejects_reversed_dates() {
        let raw = r#"(
            scenario_id: "test",
            start_year: 1940, start_month: 1, start_day: 1,
            end_year: 1939, end_month: 12, end_day: 31,
            major_tags: [],
        )"#;
        assert!(GameConfig::from_ron_str(raw).is_err());
    }

    #[test]
    fn checks_leap_year_days() {
        assert_eq!(days_in_month(1936, 2), 29);
        assert_eq!(days_in_month(1937, 2), 28);
        assert_eq!(days_in_month(1940, 2), 29);
        assert_eq!(days_in_month(1900, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
    }
}
