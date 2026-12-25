#![deny(clippy::float_arithmetic)]

pub mod clock;
pub mod graph;
pub mod math;
pub mod save;

use bevy_ecs::prelude::*;
use hoc_data::config::GameConfig;
use serde::{Deserialize, Serialize};

pub use clock::{GameDate, GameSpeed, SimClock};
pub use graph::{ProvinceGraph, ProvinceId};
pub use math::{SimFixed, SimRng};
pub use save::{SAVE_FORMAT_VERSION, SaveError, SaveGame, decode_save, encode_save};

/// Deterministic simulation summary used for tests and lockstep checksums.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SimSnapshot {
    pub date: GameDate,
    pub total_hours: u64,
    pub paused: bool,
}

/// Headless deterministic simulation wrapper backed solely by `bevy_ecs`.
pub struct SimWorld {
    world: World,
    schedule: Schedule,
}

impl SimWorld {
    /// Creates a new simulation world initialized from scenario configuration and RNG seed.
    pub fn new(config: &GameConfig, seed: u64) -> Self {
        let mut world = World::new();
        world.insert_resource(SimClock::from_config(config));
        world.insert_resource(SimRng::from_seed(seed));
        world.insert_resource(ProvinceGraph::default());

        let mut schedule = Schedule::default();
        // Explicit chained ordering guarantees deterministic execution across platforms.
        schedule.add_systems((clock::advance_hour_system,).chain());

        Self { world, schedule }
    }

    /// Advances the simulation by exactly one hour tick.
    pub fn step_hour(&mut self) {
        self.schedule.run(&mut self.world);
    }

    /// Advances the simulation by `hours` hourly ticks.
    pub fn step_hours(&mut self, hours: u32) {
        for _ in 0..hours {
            self.step_hour();
        }
    }

    pub fn clock(&self) -> &SimClock {
        self.world.resource::<SimClock>()
    }

    pub fn clock_mut(&mut self) -> Mut<'_, SimClock> {
        self.world.resource_mut::<SimClock>()
    }

    pub fn set_province_graph(&mut self, graph: ProvinceGraph) {
        self.world.insert_resource(graph);
    }

    pub fn province_graph(&self) -> &ProvinceGraph {
        self.world.resource::<ProvinceGraph>()
    }

    pub fn snapshot(&self) -> SimSnapshot {
        let clock = self.clock();
        SimSnapshot {
            date: clock.date,
            total_hours: clock.total_hours,
            paused: clock.paused,
        }
    }

    pub fn to_save(&self) -> SaveGame {
        SaveGame {
            format_version: SAVE_FORMAT_VERSION,
            clock: self.world.resource::<SimClock>().clone(),
            rng: self.world.resource::<SimRng>().clone(),
        }
    }

    pub fn load_save(&mut self, save: SaveGame) {
        self.world.insert_resource(save.clock);
        self.world.insert_resource(save.rng);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deterministic_year_advance_snapshot() {
        let cfg = GameConfig::from_ron_str(include_str!("../../../assets/data/game_config.ron"))
            .expect("valid game_config.ron");
        let mut sim = SimWorld::new(&cfg, 1936);
        // 1936 is a leap year: 366 * 24 = 8784 hours to reach 1937-01-01 00:00.
        sim.step_hours(366 * 24);
        insta::assert_ron_snapshot!(sim.snapshot(), @r#"
        SimSnapshot(
          date: GameDate(
            year: 1937,
            month: 1,
            day: 1,
            hour: 0,
          ),
          total_hours: 8784,
          paused: true,
        )
        "#);
    }
}
