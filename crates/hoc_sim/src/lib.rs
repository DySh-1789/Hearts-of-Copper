#![deny(clippy::float_arithmetic)]

pub mod clock;
pub mod economy;
pub mod graph;
pub mod math;
pub mod military;
pub mod save;

use bevy_ecs::prelude::*;
use hoc_data::config::GameConfig;
use hoc_data::economy::EconomyConfig;
use hoc_data::map::WorldMapData;
use hoc_data::military::MilitaryConfig;
use serde::{Deserialize, Serialize};

pub use clock::{GameDate, GameSpeed, SimClock};
pub use economy::{
    CountryEcon, EconError, EconomyState, PopState, PopStratum, ProductionOrder, ProvinceEcon,
    ResourceKind, Stockpile, TradeDeal,
};
pub use graph::{ProvinceGraph, ProvinceId};
pub use math::{SimFixed, SimRng};
pub use military::{Battle, Division, MilitaryState, ProvinceNavInfo};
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
        world.insert_resource(EconomyState::default());
        world.insert_resource(MilitaryState::default());

        let mut schedule = Schedule::default();
        // Explicit chained ordering guarantees deterministic execution across platforms.
        schedule.add_systems(
            (
                clock::advance_hour_system,
                economy::daily_economy_system,
                military::hourly_military_system,
            )
                .chain(),
        );

        Self { world, schedule }
    }

    /// Loads map adjacency and initializes economy and military states deterministically.
    pub fn initialize_world(
        &mut self,
        map: &WorldMapData,
        econ_cfg: &EconomyConfig,
        mil_cfg: &MilitaryConfig,
    ) {
        let graph = ProvinceGraph::from_world_map(map);
        let economy = EconomyState::initialize_from_map(map, econ_cfg);
        let military = MilitaryState::initialize_from_map(map, mil_cfg, &graph, &economy);
        self.world.insert_resource(graph);
        self.world.insert_resource(economy);
        self.world.insert_resource(military);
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

    pub fn economy(&self) -> &EconomyState {
        self.world.resource::<EconomyState>()
    }

    pub fn economy_mut(&mut self) -> Mut<'_, EconomyState> {
        self.world.resource_mut::<EconomyState>()
    }

    pub fn military(&self) -> &MilitaryState {
        self.world.resource::<MilitaryState>()
    }

    pub fn military_mut(&mut self) -> Mut<'_, MilitaryState> {
        self.world.resource_mut::<MilitaryState>()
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
            economy: self.world.resource::<EconomyState>().clone(),
            military: self.world.resource::<MilitaryState>().clone(),
        }
    }

    pub fn load_save(&mut self, save: SaveGame) {
        self.world.insert_resource(save.clock);
        self.world.insert_resource(save.rng);
        self.world.insert_resource(save.economy);
        self.world.insert_resource(save.military);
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
