use bevy_ecs::prelude::{ResMut, Resource};
use hoc_data::config::{GameConfig, days_in_month};
use serde::{Deserialize, Serialize};

/// Simulation date with hourly resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GameDate {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
}

impl GameDate {
    pub fn new(year: i32, month: u8, day: u8, hour: u8) -> Self {
        Self {
            year,
            month,
            day,
            hour,
        }
    }

    pub fn start_from_config(cfg: &GameConfig) -> Self {
        Self::new(cfg.start_year, cfg.start_month, cfg.start_day, 0)
    }

    pub fn end_from_config(cfg: &GameConfig) -> Self {
        Self::new(cfg.end_year, cfg.end_month, cfg.end_day, 23)
    }

    /// Advances the calendar by one hour, respecting leap years.
    pub fn advance_hour(&mut self) {
        self.hour += 1;
        if self.hour < 24 {
            return;
        }
        self.hour = 0;
        self.day += 1;
        if self.day <= days_in_month(self.year, self.month) {
            return;
        }
        self.day = 1;
        self.month += 1;
        if self.month <= 12 {
            return;
        }
        self.month = 1;
        self.year += 1;
    }
}

/// Discrete simulation speeds (1 = slowest, 5 = fastest).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GameSpeed(u8);

impl GameSpeed {
    pub const MIN: u8 = 1;
    pub const MAX: u8 = 5;

    pub fn new(level: u8) -> Self {
        Self(level.clamp(Self::MIN, Self::MAX))
    }

    pub fn level(self) -> u8 {
        self.0
    }

    /// Number of simulation hours processed per fixed real-time step interval.
    pub fn hours_per_pulse(self) -> u32 {
        match self.0 {
            1 => 1,
            2 => 2,
            3 => 6,
            4 => 12,
            _ => 24,
        }
    }
}

impl Default for GameSpeed {
    fn default() -> Self {
        Self(2)
    }
}

/// Authoritative simulation clock stored in the ECS world.
#[derive(Debug, Clone, PartialEq, Eq, Resource, Serialize, Deserialize)]
pub struct SimClock {
    pub date: GameDate,
    pub end_date: GameDate,
    pub total_hours: u64,
    pub speed: GameSpeed,
    pub paused: bool,
}

impl SimClock {
    pub fn from_config(cfg: &GameConfig) -> Self {
        Self {
            date: GameDate::start_from_config(cfg),
            end_date: GameDate::end_from_config(cfg),
            total_hours: 0,
            speed: GameSpeed::default(),
            paused: true,
        }
    }

    pub fn is_finished(&self) -> bool {
        self.date >= self.end_date
    }

    pub fn step_hour(&mut self) {
        if self.is_finished() {
            return;
        }
        self.date.advance_hour();
        self.total_hours += 1;
    }
}

/// Fixed-order ECS system that advances the simulation clock by one hour.
pub fn advance_hour_system(mut clock: ResMut<SimClock>) {
    clock.step_hour();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rolls_over_leap_day_and_year() {
        let mut date = GameDate::new(1936, 2, 28, 23);
        date.advance_hour();
        assert_eq!(date, GameDate::new(1936, 2, 29, 0));

        for _ in 0..24 {
            date.advance_hour();
        }
        assert_eq!(date, GameDate::new(1936, 3, 1, 0));

        let mut nye = GameDate::new(1936, 12, 31, 23);
        nye.advance_hour();
        assert_eq!(nye, GameDate::new(1937, 1, 1, 0));
    }

    #[test]
    fn clamps_game_speed() {
        assert_eq!(GameSpeed::new(0).level(), 1);
        assert_eq!(GameSpeed::new(9).level(), 5);
    }
}
