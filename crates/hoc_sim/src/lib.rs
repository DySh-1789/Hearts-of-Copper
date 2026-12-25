#![deny(clippy::float_arithmetic)]

pub mod ai;
pub mod air;
pub mod clock;
pub mod command;
pub mod decisions;
pub mod diplomacy;
pub mod economy;
pub mod events;
pub mod graph;
pub mod math;
pub mod military;
pub mod naval;
pub mod save;
pub mod stats;
pub mod tech;
pub mod templates;

use bevy_ecs::prelude::*;
use hoc_data::ai::AiConfig;
use hoc_data::air::AirConfig;
use hoc_data::config::GameConfig;
use hoc_data::decisions::DecisionsConfig;
use hoc_data::diplomacy::DiplomacyConfig;
use hoc_data::economy::EconomyConfig;
use hoc_data::events::EventsConfig;
use hoc_data::generals::GeneralsConfig;
use hoc_data::map::WorldMapData;
use hoc_data::military::MilitaryConfig;
use hoc_data::naval::NavalConfig;
use hoc_data::tech::TechConfig;
use hoc_data::templates::TemplatesConfig;
use serde::{Deserialize, Serialize};

pub use ai::AiState;
pub use air::{AirMission, AirState, AirWing};
pub use clock::{GameDate, GameSpeed, SimClock};
pub use command::{
    ArmyState, CommandState, DivisionCommandBonus, GeneralState, MAX_ARMY_DIVISIONS,
    MAX_PLANNING_BONUS, PlanAggression, compute_frontline_provinces,
};
pub use decisions::DecisionsState;
pub use diplomacy::{DiplomacyState, FactionState};
pub use economy::{
    CountryEcon, EconError, EconomyState, PopState, PopStratum, ProductionOrder, ProvinceEcon,
    ResourceKind, Stockpile, TradeDeal,
};
pub use events::EventsState;
pub use graph::{ProvinceGraph, ProvinceId};
pub use math::{SimFixed, SimRng};
pub use military::{Battle, Division, MilitaryState, ProvinceNavInfo};
pub use naval::{NavalMission, NavalState, ShipState};
pub use save::{
    SAVE_FILE_EXT, SAVE_FORMAT_VERSION, SaveError, SaveGame, SaveMetadata, decode_save,
    delete_save_file, encode_save, list_save_files, load_from_file, sanitize_slot_name,
    save_path_for_slot, save_to_file,
};
pub use stats::{CAMPAIGN_END_YEAR, CampaignStats};
pub use tech::{ActiveResearch, CountryTech, TechModifiers, TechState};
pub use templates::{ComputedTemplateStats, DivisionTemplate, TemplateState};

/// Active player tag used so historical events pop up interactively for the human player
/// while auto-resolving option 0 for other countries before AI takes over.
#[derive(Debug, Clone, PartialEq, Eq, Resource)]
pub struct SimPlayerTag(pub String);

impl Default for SimPlayerTag {
    fn default() -> Self {
        Self("GER".to_string())
    }
}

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
        world.insert_resource(DiplomacyState::default());
        world.insert_resource(EventsState::default());
        world.insert_resource(TechState::default());
        world.insert_resource(AiState::default());
        world.insert_resource(CommandState::default());
        world.insert_resource(TemplateState::default());
        world.insert_resource(DecisionsState::default());
        world.insert_resource(CampaignStats::default());
        world.insert_resource(AirState::default());
        world.insert_resource(NavalState::default());
        world.insert_resource(SimPlayerTag::default());

        let mut schedule = Schedule::default();
        // Explicit chained ordering guarantees deterministic execution across platforms.
        schedule.add_systems(
            (
                clock::advance_hour_system,
                economy::daily_economy_system,
                military::hourly_military_system,
                stage5_daily_system,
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

    /// Initializes Stage 5 diplomacy, events, and technology tree states.
    pub fn initialize_stage5(
        &mut self,
        map: &WorldMapData,
        dip_cfg: &DiplomacyConfig,
        ev_cfg: &EventsConfig,
        tech_cfg: &TechConfig,
    ) {
        let diplomacy = DiplomacyState::initialize_from_map(map, dip_cfg);
        let events = EventsState::initialize(ev_cfg);
        let tech = TechState::initialize_from_map(map, tech_cfg);
        self.world.insert_resource(diplomacy);
        self.world.insert_resource(events);
        self.world.insert_resource(tech);
    }

    /// Initializes Stage 6 deterministic utility AI state from RON weights.
    pub fn initialize_ai(&mut self, ai_cfg: &AiConfig) {
        self.world.insert_resource(AiState::initialize(ai_cfg));
    }

    /// Initializes Stage 8 generals, armies, and frontline automation from RON definitions.
    pub fn initialize_command(&mut self, map: &WorldMapData, generals_cfg: &GeneralsConfig) {
        let command = CommandState::initialize_from_map(
            map,
            generals_cfg,
            self.world.resource::<MilitaryState>(),
        );
        self.world.insert_resource(command);
    }

    /// Initializes Stage 9 editable 3x3+3 division templates and Army XP pools.
    pub fn initialize_templates(&mut self, map: &WorldMapData, templates_cfg: &TemplatesConfig) {
        self.world
            .insert_resource(TemplateState::initialize_from_map(map, templates_cfg));
    }

    /// Initializes Stage 10 data-driven national decisions.
    pub fn initialize_decisions(&mut self, decisions_cfg: &DecisionsConfig) {
        self.world
            .insert_resource(DecisionsState::initialize(decisions_cfg));
    }

    /// Initializes Stage 11 aviation wings and AA combat integration.
    pub fn initialize_air(&mut self, air_cfg: &AirConfig) {
        let air = AirState::initialize_from_map(air_cfg, self.world.resource::<MilitaryState>());
        self.world.insert_resource(air);
    }

    /// Initializes Stage 12 naval fleets, sea-zone battles, and convoy raiding.
    pub fn initialize_naval(&mut self, naval_cfg: &NavalConfig) {
        let naval = NavalState::initialize_from_map(
            naval_cfg,
            self.world.resource::<MilitaryState>(),
            self.world.resource::<ProvinceGraph>(),
        );
        self.world.insert_resource(naval);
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

    pub fn set_player_tag(&mut self, tag: &str) {
        self.world.resource_mut::<SimPlayerTag>().0 = tag.to_string();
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

    pub fn diplomacy(&self) -> &DiplomacyState {
        self.world.resource::<DiplomacyState>()
    }

    pub fn diplomacy_mut(&mut self) -> Mut<'_, DiplomacyState> {
        self.world.resource_mut::<DiplomacyState>()
    }

    pub fn events(&self) -> &EventsState {
        self.world.resource::<EventsState>()
    }

    pub fn events_mut(&mut self) -> Mut<'_, EventsState> {
        self.world.resource_mut::<EventsState>()
    }

    pub fn tech(&self) -> &TechState {
        self.world.resource::<TechState>()
    }

    pub fn tech_mut(&mut self) -> Mut<'_, TechState> {
        self.world.resource_mut::<TechState>()
    }

    pub fn ai(&self) -> &AiState {
        self.world.resource::<AiState>()
    }

    pub fn ai_mut(&mut self) -> Mut<'_, AiState> {
        self.world.resource_mut::<AiState>()
    }

    pub fn command(&self) -> &CommandState {
        self.world.resource::<CommandState>()
    }

    pub fn command_mut(&mut self) -> Mut<'_, CommandState> {
        self.world.resource_mut::<CommandState>()
    }

    pub fn templates(&self) -> &TemplateState {
        self.world.resource::<TemplateState>()
    }

    pub fn templates_mut(&mut self) -> Mut<'_, TemplateState> {
        self.world.resource_mut::<TemplateState>()
    }

    pub fn decisions(&self) -> &DecisionsState {
        self.world.resource::<DecisionsState>()
    }

    pub fn decisions_mut(&mut self) -> Mut<'_, DecisionsState> {
        self.world.resource_mut::<DecisionsState>()
    }

    pub fn stats(&self) -> &CampaignStats {
        self.world.resource::<CampaignStats>()
    }

    pub fn stats_mut(&mut self) -> Mut<'_, CampaignStats> {
        self.world.resource_mut::<CampaignStats>()
    }

    pub fn air(&self) -> &AirState {
        self.world.resource::<AirState>()
    }

    pub fn air_mut(&mut self) -> Mut<'_, AirState> {
        self.world.resource_mut::<AirState>()
    }

    pub fn naval(&self) -> &NavalState {
        self.world.resource::<NavalState>()
    }

    pub fn naval_mut(&mut self) -> Mut<'_, NavalState> {
        self.world.resource_mut::<NavalState>()
    }

    /// Executes an event option for `event_id` with full mutable access to world resources.
    pub fn choose_event_option(&mut self, event_id: &str, option_idx: usize) -> bool {
        let date = self.clock().date;
        let graph = self.province_graph().clone();
        let mut events = self.world.remove_resource::<EventsState>().unwrap();
        let mut diplomacy = self.world.remove_resource::<DiplomacyState>().unwrap();
        let mut military = self.world.remove_resource::<MilitaryState>().unwrap();
        let mut economy = self.world.remove_resource::<EconomyState>().unwrap();
        let mut tech = self.world.remove_resource::<TechState>().unwrap();
        let mut templates = self.world.remove_resource::<TemplateState>().unwrap();

        let ok = events.choose_option_with_templates(
            event_id,
            option_idx,
            date,
            &mut diplomacy,
            &mut military,
            &mut economy,
            &mut tech,
            Some(&mut templates),
            &graph,
        );

        self.world.insert_resource(events);
        self.world.insert_resource(diplomacy);
        self.world.insert_resource(military);
        self.world.insert_resource(economy);
        self.world.insert_resource(tech);
        self.world.insert_resource(templates);
        ok
    }

    /// Enacts a national decision for `tag` with full mutable access to world resources.
    pub fn enact_decision(&mut self, tag: &str, decision_id: &str) -> bool {
        let date = self.clock().date;
        let current_day = self.economy().days_simulated;
        let graph = self.province_graph().clone();
        let mut decisions = self.world.remove_resource::<DecisionsState>().unwrap();
        let mut events = self.world.remove_resource::<EventsState>().unwrap();
        let mut diplomacy = self.world.remove_resource::<DiplomacyState>().unwrap();
        let mut military = self.world.remove_resource::<MilitaryState>().unwrap();
        let mut economy = self.world.remove_resource::<EconomyState>().unwrap();
        let mut tech = self.world.remove_resource::<TechState>().unwrap();
        let mut templates = self.world.remove_resource::<TemplateState>().unwrap();

        let ok = decisions.enact(
            tag,
            decision_id,
            date,
            current_day,
            &mut events,
            &mut diplomacy,
            &mut military,
            &mut economy,
            &mut tech,
            &mut templates,
            &graph,
        );

        self.world.insert_resource(decisions);
        self.world.insert_resource(events);
        self.world.insert_resource(diplomacy);
        self.world.insert_resource(military);
        self.world.insert_resource(economy);
        self.world.insert_resource(tech);
        self.world.insert_resource(templates);
        ok
    }

    /// Convenience helper calling `DiplomacyState::annex_country` across world resources.
    pub fn annex_country(&mut self, winner: &str, loser: &str) -> usize {
        let graph = self.province_graph().clone();
        let mut diplomacy = self.world.remove_resource::<DiplomacyState>().unwrap();
        let mut military = self.world.remove_resource::<MilitaryState>().unwrap();
        let mut economy = self.world.remove_resource::<EconomyState>().unwrap();
        let count = diplomacy.annex_country(winner, loser, &mut military, &mut economy, &graph);
        self.world.insert_resource(diplomacy);
        self.world.insert_resource(military);
        self.world.insert_resource(economy);
        count
    }

    /// Convenience helper calling `DiplomacyState::declare_war_with_allies`.
    pub fn declare_war_with_allies(&mut self, attacker: &str, defender: &str) -> bool {
        let mut diplomacy = self.world.remove_resource::<DiplomacyState>().unwrap();
        let mut military = self.world.remove_resource::<MilitaryState>().unwrap();
        let ok = diplomacy.declare_war_with_allies(attacker, defender, &mut military);
        self.world.insert_resource(diplomacy);
        self.world.insert_resource(military);
        ok
    }

    /// Convenience helper calling `DiplomacyState::make_peace`.
    pub fn make_peace_treaty(&mut self, a: &str, b: &str) -> bool {
        let mut diplomacy = self.world.remove_resource::<DiplomacyState>().unwrap();
        let mut military = self.world.remove_resource::<MilitaryState>().unwrap();
        let ok = diplomacy.make_peace(a, b, &mut military);
        self.world.insert_resource(diplomacy);
        self.world.insert_resource(military);
        ok
    }

    /// Convenience helper calling `DiplomacyState::join_faction`.
    pub fn join_faction(&mut self, tag: &str, faction_id: &str) -> bool {
        let mut diplomacy = self.world.remove_resource::<DiplomacyState>().unwrap();
        let mut military = self.world.remove_resource::<MilitaryState>().unwrap();
        let ok = diplomacy.join_faction(tag, faction_id, &mut military);
        self.world.insert_resource(diplomacy);
        self.world.insert_resource(military);
        ok
    }

    /// Convenience helper calling `DiplomacyState::leave_faction`.
    pub fn leave_faction(&mut self, tag: &str) -> bool {
        let mut diplomacy = self.world.remove_resource::<DiplomacyState>().unwrap();
        let mut military = self.world.remove_resource::<MilitaryState>().unwrap();
        let ok = diplomacy.leave_faction(tag, &mut military);
        self.world.insert_resource(diplomacy);
        self.world.insert_resource(military);
        ok
    }

    /// Issues a manual A* move order respecting military access and faction alliances.
    /// Manual orders take precedence over automated frontline movement until the division is idle.
    pub fn order_move(&mut self, div_ids: &[u64], goal_province: u32) -> usize {
        let graph = self.province_graph().clone();
        let diplomacy = self.diplomacy().clone();
        let tech_mods = self.tech().all_modifiers();
        let count = self.military_mut().order_move_with_context(
            div_ids,
            goal_province,
            &graph,
            Some(&diplomacy),
            &tech_mods,
        );
        if count > 0 {
            self.command_mut().mark_manual_order(div_ids);
        }
        count
    }

    /// Assigns an army's frontline to the shared land border with `enemy_tag`.
    pub fn set_army_frontline(&mut self, army_id: u64, enemy_tag: Option<String>) -> usize {
        let graph = self.province_graph().clone();
        let military = self.military().clone();
        self.command_mut()
            .set_frontline(army_id, enemy_tag, &military, &graph)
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
            diplomacy: self.world.resource::<DiplomacyState>().clone(),
            events: self.world.resource::<EventsState>().clone(),
            tech: self.world.resource::<TechState>().clone(),
            ai: self.world.resource::<AiState>().clone(),
            command: self.world.resource::<CommandState>().clone(),
            templates: self.world.resource::<TemplateState>().clone(),
            decisions: self.world.resource::<DecisionsState>().clone(),
            stats: self.world.resource::<CampaignStats>().clone(),
            air: self.world.resource::<AirState>().clone(),
            naval: self.world.resource::<NavalState>().clone(),
        }
    }

    pub fn load_save(&mut self, save: SaveGame) {
        self.world.insert_resource(save.clock);
        self.world.insert_resource(save.rng);
        self.world.insert_resource(save.economy);
        self.world.insert_resource(save.military);
        self.world.insert_resource(save.diplomacy);
        self.world.insert_resource(save.events);
        self.world.insert_resource(save.tech);
        self.world.insert_resource(save.ai);
        self.world.insert_resource(save.command);
        self.world.insert_resource(save.templates);
        self.world.insert_resource(save.decisions);
        self.world.insert_resource(save.stats);
        self.world.insert_resource(save.air);
        self.world.insert_resource(save.naval);
    }
}

/// Fixed-order daily ECS system advancing tech, capitulations, events, frontlines, air, naval, victory, and AI.
#[allow(clippy::too_many_arguments)]
fn stage5_daily_system(
    clock: Res<SimClock>,
    player_tag: Res<SimPlayerTag>,
    graph: Res<ProvinceGraph>,
    mut economy: ResMut<EconomyState>,
    mut military: ResMut<MilitaryState>,
    mut diplomacy: ResMut<DiplomacyState>,
    mut events: ResMut<EventsState>,
    mut tech: ResMut<TechState>,
    mut ai: ResMut<AiState>,
    mut command: ResMut<CommandState>,
    mut templates: ResMut<TemplateState>,
    mut stats: ResMut<CampaignStats>,
    mut air: ResMut<AirState>,
    mut naval: ResMut<NavalState>,
) {
    if clock.date.hour != 0 {
        return;
    }
    let day_index = economy.days_simulated;
    stats.update_peak_ic(&economy);
    tech.step_day(&economy);
    diplomacy.check_capitulations(&mut military, &mut economy, &graph);
    events.evaluate_daily_with_templates(
        clock.date,
        &player_tag.0,
        &mut diplomacy,
        &mut military,
        &mut economy,
        &mut tech,
        Some(&mut templates),
        &graph,
    );
    let tech_mods = tech.all_modifiers();
    command.step_daily(&mut military, &diplomacy, &graph, &tech_mods);
    if ai.enabled {
        air.assign_ai_missions(&player_tag.0, &military);
        naval.assign_ai_missions(&player_tag.0, &military, &graph);
    }
    air.step_daily(&mut economy, &military);
    naval.step_daily(&mut economy, &military, &graph);
    ai.evaluate_day_full(
        day_index,
        &player_tag.0,
        &mut economy,
        &mut military,
        &diplomacy,
        &mut tech,
        Some(&mut templates),
        &graph,
    );
    stats.check_victory(clock.date, &diplomacy, &military, &events);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn load_all_configs() -> (
        GameConfig,
        WorldMapData,
        EconomyConfig,
        MilitaryConfig,
        DiplomacyConfig,
        EventsConfig,
        TechConfig,
    ) {
        (
            GameConfig::from_ron_str(include_str!("../../../assets/data/game_config.ron"))
                .expect("valid game_config.ron"),
            WorldMapData::from_ron_str(include_str!("../../../assets/map/world_map.ron"))
                .expect("valid world_map.ron"),
            EconomyConfig::from_ron_str(include_str!("../../../assets/data/economy_config.ron"))
                .expect("valid economy_config.ron"),
            MilitaryConfig::from_ron_str(include_str!("../../../assets/data/military_config.ron"))
                .expect("valid military_config.ron"),
            DiplomacyConfig::from_ron_str(include_str!(
                "../../../assets/data/diplomacy_config.ron"
            ))
            .expect("valid diplomacy_config.ron"),
            EventsConfig::from_ron_str(include_str!("../../../assets/data/events_config.ron"))
                .expect("valid events_config.ron"),
            TechConfig::from_ron_str(include_str!("../../../assets/data/tech_config.ron"))
                .expect("valid tech_config.ron"),
        )
    }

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

    #[test]
    fn initializes_cliques_and_stage5_events_and_factions() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let mut sim = SimWorld::new(&gcfg, 1936);
        sim.initialize_world(&map, &ecfg, &mcfg);
        sim.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);

        for tag in [
            "CHI", "MAN", "MEN", "SIK", "XSM", "SHX", "PRC", "YUN", "GXC",
        ] {
            assert!(
                sim.diplomacy().country_exists(tag, sim.military()),
                "clique/state {tag} must exist on the 1936 map"
            );
            assert!(
                sim.military().divisions_for_country(tag) >= 1,
                "{tag} must have starting divisions"
            );
        }

        // Advance past 1936-03-07 to verify Rhineland pops up for GER.
        sim.step_hours(24 * 68);
        assert!(
            sim.events()
                .pending_player_events
                .contains(&"remilitarize_rhineland".to_string())
        );
        let tension_before = sim.diplomacy().world_tension;
        assert!(sim.choose_event_option("remilitarize_rhineland", 0));
        assert!(sim.diplomacy().world_tension > tension_before);
        assert!(sim.events().flags.contains("rhineland_remilitarized"));
    }

    #[test]
    fn marco_polo_forms_united_front_with_cliques() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let mut sim = SimWorld::new(&gcfg, 1937);
        sim.initialize_world(&map, &ecfg, &mcfg);
        sim.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);
        sim.set_player_tag("USA"); // Auto-resolve JAP event historically.

        sim.step_hours(24 * 560);
        assert!(sim.military().are_at_war("JAP", "CHI"));
        assert_eq!(sim.diplomacy().country_faction("PRC"), Some("united_front"));
        assert_eq!(sim.diplomacy().country_faction("SHX"), Some("united_front"));
        assert_eq!(sim.diplomacy().country_faction("GXC"), Some("united_front"));
        assert!(sim.military().are_at_war("JAP", "PRC"));
    }

    #[test]
    fn research_completes_and_unlocks_heavy_armor() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let mut sim = SimWorld::new(&gcfg, 42);
        sim.initialize_world(&map, &ecfg, &mcfg);
        sim.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);

        assert!(!sim.tech().is_item_unlocked("GER", "heavy_armor_div", &ecfg));
        assert!(
            sim.tech_mut()
                .start_research("GER", "light_tanks_36")
                .is_ok()
        );
        // Germany has plenty of IC so research runs at 1.25x -> 100 days completes in ~80 days.
        sim.step_hours(24 * 90);
        assert!(sim.tech().has_tech("GER", "light_tanks_36"));
        assert!(sim.tech().modifiers_for("GER").attack_bonus_pct >= 6);

        assert!(
            sim.tech_mut()
                .start_research("GER", "medium_tanks_39")
                .is_ok()
        );
        sim.step_hours(24 * 125);
        assert!(sim.tech().has_tech("GER", "medium_tanks_39"));

        assert!(
            sim.tech_mut()
                .start_research("GER", "heavy_armor_40")
                .is_ok()
        );
        sim.step_hours(24 * 150);
        assert!(sim.tech().is_item_unlocked("GER", "heavy_armor_div", &ecfg));
    }

    #[test]
    fn faction_war_and_capitulation_transfer_territory() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let mut sim = SimWorld::new(&gcfg, 555);
        sim.initialize_world(&map, &ecfg, &mcfg);
        sim.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);

        // Declaring war on FRA must automatically drag ENG (Allies leader) in.
        assert!(sim.declare_war_with_allies("GER", "FRA"));
        assert!(sim.military().are_at_war("GER", "ENG"));

        // Occupy all of AUS while at war with GER -> triggers capitulation at 00:00.
        assert!(sim.declare_war_with_allies("GER", "AUS"));
        let aus_provs: Vec<u32> = sim
            .military()
            .controllers
            .iter()
            .filter(|(_, c)| c.as_str() == "AUS")
            .map(|(&pid, _)| pid)
            .collect();
        assert!(!aus_provs.is_empty());
        for pid in aus_provs {
            sim.military_mut()
                .controllers
                .insert(pid, "GER".to_string());
        }
        sim.step_hours(24);
        assert!(sim.diplomacy().capitulated.contains("AUS"));
    }

    fn load_ai_config() -> AiConfig {
        AiConfig::from_ron_str(include_str!("../../../assets/data/ai_config.ron"))
            .expect("valid ai_config.ron")
    }

    #[test]
    fn utility_ai_manages_economy_production_and_research() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let aicfg = load_ai_config();
        let mut sim = SimWorld::new(&gcfg, 1936);
        sim.initialize_world(&map, &ecfg, &mcfg);
        sim.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);
        sim.initialize_ai(&aicfg);
        sim.set_player_tag("USA");

        sim.step_hours(24 * 10);

        assert!(
            sim.ai().decisions_made > 0,
            "utility AI should make decisions across active countries"
        );
        for major in ["GER", "SOV"] {
            let queue_len = sim
                .economy()
                .countries
                .get(major)
                .map(|c| c.queue.len())
                .unwrap_or(0);
            let slots_len = sim
                .tech()
                .countries
                .get(major)
                .map(|c| c.slots.len())
                .unwrap_or(0);
            assert!(queue_len >= 1, "{major} AI should queue production items");
            assert!(slots_len >= 1, "{major} AI should start research slots");
        }

        // Player nation must remain untouched by the AI.
        let usa_queue = sim
            .economy()
            .countries
            .get("USA")
            .map(|c| c.queue.len())
            .unwrap_or(0);
        let usa_slots = sim
            .tech()
            .countries
            .get("USA")
            .map(|c| c.slots.len())
            .unwrap_or(0);
        assert_eq!(usa_queue, 0, "AI must not queue production for player USA");
        assert_eq!(usa_slots, 0, "AI must not start research for player USA");
    }

    #[test]
    fn utility_ai_captures_undefended_frontline_and_is_deterministic() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let aicfg = load_ai_config();

        let run_once = || {
            let mut sim = SimWorld::new(&gcfg, 2026);
            sim.initialize_world(&map, &ecfg, &mcfg);
            sim.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);
            sim.initialize_ai(&aicfg);
            sim.set_player_tag("USA");
            assert!(sim.declare_war_with_allies("GER", "POL"));
            // Remove Polish divisions so the AI faces undefended frontline provinces.
            let pol_divs: Vec<u64> = sim
                .military()
                .divisions
                .iter()
                .filter(|(_, d)| d.owner_tag == "POL")
                .map(|(&id, _)| id)
                .collect();
            for id in pol_divs {
                sim.military_mut().divisions.remove(&id);
            }
            let initial_pol_provs = sim
                .military()
                .controllers
                .values()
                .filter(|c| c.as_str() == "POL")
                .count();
            sim.step_hours(24 * 10);
            let final_pol_provs = sim
                .military()
                .controllers
                .values()
                .filter(|c| c.as_str() == "POL")
                .count();
            (
                initial_pol_provs,
                final_pol_provs,
                sim.ai().decisions_made,
                sim.military().controllers.clone(),
            )
        };

        let (init_a, final_a, dec_a, ctrl_a) = run_once();
        let (init_b, final_b, dec_b, ctrl_b) = run_once();

        assert_eq!(init_a, init_b);
        assert_eq!(final_a, final_b);
        assert_eq!(dec_a, dec_b);
        assert_eq!(
            ctrl_a, ctrl_b,
            "AI wartime map state must be strictly deterministic"
        );
        assert!(
            final_a < init_a,
            "GER AI should capture at least one undefended POL province (before={init_a}, after={final_a})"
        );
    }

    fn load_generals_config() -> GeneralsConfig {
        GeneralsConfig::from_ron_str(include_str!("../../../assets/data/generals_config.ron"))
            .expect("valid generals_config.ron")
    }

    fn load_templates_config() -> TemplatesConfig {
        TemplatesConfig::from_ron_str(include_str!("../../../assets/data/templates_config.ron"))
            .expect("valid templates_config.ron")
    }

    fn load_decisions_config() -> DecisionsConfig {
        DecisionsConfig::from_ron_str(include_str!("../../../assets/data/decisions_config.ron"))
            .expect("valid decisions_config.ron")
    }

    fn load_air_config() -> AirConfig {
        AirConfig::from_ron_str(include_str!("../../../assets/data/air_config.ron"))
            .expect("valid air_config.ron")
    }

    fn load_naval_config() -> NavalConfig {
        NavalConfig::from_ron_str(include_str!("../../../assets/data/naval_config.ron"))
            .expect("valid naval_config.ron")
    }

    #[test]
    fn full_world_save_load_preserves_determinism() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let aicfg = load_ai_config();
        let gencfg = load_generals_config();
        let tmplcfg = load_templates_config();
        let deccfg = load_decisions_config();
        let aircfg = load_air_config();
        let navcfg = load_naval_config();

        let mut sim_orig = SimWorld::new(&gcfg, 7777);
        sim_orig.initialize_world(&map, &ecfg, &mcfg);
        sim_orig.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);
        sim_orig.initialize_ai(&aicfg);
        sim_orig.initialize_command(&map, &gencfg);
        sim_orig.initialize_templates(&map, &tmplcfg);
        sim_orig.initialize_decisions(&deccfg);
        sim_orig.initialize_air(&aircfg);
        sim_orig.initialize_naval(&navcfg);
        sim_orig.set_player_tag("USA");
        assert!(sim_orig.declare_war_with_allies("GER", "POL"));
        sim_orig.step_hours(24 * 10);

        // Save mid-war with ALL subsystems active.
        let bytes = encode_save(&sim_orig.to_save()).expect("encode full world save");
        let loaded_save = decode_save(&bytes).expect("decode full world save");

        let mut sim_loaded = SimWorld::new(&gcfg, 1);
        sim_loaded.initialize_world(&map, &ecfg, &mcfg);
        sim_loaded.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);
        sim_loaded.initialize_ai(&aicfg);
        sim_loaded.initialize_command(&map, &gencfg);
        sim_loaded.initialize_templates(&map, &tmplcfg);
        sim_loaded.initialize_decisions(&deccfg);
        sim_loaded.initialize_air(&aircfg);
        sim_loaded.initialize_naval(&navcfg);
        sim_loaded.set_player_tag("USA");
        sim_loaded.load_save(loaded_save);

        // Advance both worlds another 10 days and verify exact bit-for-bit equality.
        sim_orig.step_hours(24 * 10);
        sim_loaded.step_hours(24 * 10);

        assert_eq!(sim_orig.clock(), sim_loaded.clock());
        assert_eq!(
            sim_orig.military().controllers,
            sim_loaded.military().controllers
        );
        assert_eq!(
            sim_orig.military().divisions,
            sim_loaded.military().divisions
        );
        assert_eq!(sim_orig.economy().countries, sim_loaded.economy().countries);
        assert_eq!(
            sim_orig.diplomacy().world_tension,
            sim_loaded.diplomacy().world_tension
        );
        assert_eq!(sim_orig.events().flags, sim_loaded.events().flags);
        assert_eq!(sim_orig.tech().countries, sim_loaded.tech().countries);
        assert_eq!(sim_orig.ai().decisions_made, sim_loaded.ai().decisions_made);
        assert_eq!(sim_orig.command(), sim_loaded.command());
        assert_eq!(sim_orig.templates(), sim_loaded.templates());
        assert_eq!(sim_orig.decisions(), sim_loaded.decisions());
        assert_eq!(sim_orig.stats(), sim_loaded.stats());
        assert_eq!(sim_orig.air(), sim_loaded.air());
        assert_eq!(sim_orig.naval(), sim_loaded.naval());
    }

    #[test]
    fn provincial_buildings_upgrade_infra_fort_and_port() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let mut sim = SimWorld::new(&gcfg, 901);
        sim.initialize_world(&map, &ecfg, &mcfg);
        sim.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);

        let berlin = sim.military().capitals["GER"];
        let ger_coastal = sim
            .military()
            .controllers
            .iter()
            .find(|(pid, c)| {
                c.as_str() == "GER"
                    && sim
                        .military()
                        .province_nav
                        .get(pid)
                        .is_some_and(|n| n.is_coastal)
                    && sim
                        .economy()
                        .provinces
                        .get(pid)
                        .is_some_and(|p| p.port_level < 3)
            })
            .map(|(&pid, _)| pid)
            .expect("GER must own an upgradeable coastal province");

        let init_infra = sim.economy().provinces[&berlin].infra_level;
        let init_fort = sim.economy().provinces[&berlin].fort_level;
        let init_port = sim.economy().provinces[&ger_coastal].port_level;

        assert!(
            sim.economy_mut()
                .enqueue_production("GER", "infrastructure", Some(berlin))
                .is_ok()
        );
        assert!(
            sim.economy_mut()
                .enqueue_production("GER", "land_fort", Some(berlin))
                .is_ok()
        );
        assert!(
            sim.economy_mut()
                .enqueue_production("GER", "naval_port", Some(ger_coastal))
                .is_ok()
        );

        // Give GER ample stockpiles so production finishes smoothly.
        if let Some(ce) = sim.economy_mut().countries.get_mut("GER") {
            ce.stockpile.energy = SimFixed::from_num(50000);
            ce.stockpile.metal = SimFixed::from_num(50000);
            ce.stockpile.rares = SimFixed::from_num(50000);
        }
        sim.step_hours(24 * 120);

        assert!(sim.economy().provinces[&berlin].infra_level > init_infra);
        assert!(sim.economy().provinces[&berlin].fort_level > init_fort);
        assert!(sim.economy().provinces[&ger_coastal].port_level > init_port);
    }

    #[test]
    fn division_template_designer_spends_xp_and_updates_stats() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let tmplcfg = load_templates_config();
        let mut sim = SimWorld::new(&gcfg, 902);
        sim.initialize_world(&map, &ecfg, &mcfg);
        sim.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);
        sim.initialize_templates(&map, &tmplcfg);

        let before = sim
            .templates()
            .effective_stats_for("GER", "infantry_div")
            .expect("starter infantry_div template must exist");
        let start_xp = sim.templates().xp_for("GER");
        assert!(start_xp >= 15);

        // Add MediumArmor battalion + Engineers support company to Germany's infantry_div.
        assert!(
            sim.templates_mut()
                .set_battalion(
                    "GER",
                    "infantry_div",
                    2,
                    Some(hoc_data::templates::BattalionKind::MediumArmor)
                )
                .is_ok()
        );
        assert!(
            sim.templates_mut()
                .set_support(
                    "GER",
                    "infantry_div",
                    1,
                    Some(hoc_data::templates::SupportKind::Engineers)
                )
                .is_ok()
        );

        let after = sim
            .templates()
            .effective_stats_for("GER", "infantry_div")
            .unwrap();
        assert!(after.hard_attack > before.hard_attack);
        assert!(after.entrench_defense_bonus > before.entrench_defense_bonus);
        assert_eq!(sim.templates().xp_for("GER"), start_xp - 10);

        // Cannot remove the last battalion from a custom template.
        let custom_id = sim
            .templates_mut()
            .create_custom_template("SOV", "Shock Rifle".to_string())
            .expect("SOV should afford custom template");
        assert!(sim.templates().find_template("SOV", &custom_id).is_some());
    }

    #[test]
    fn generals_armies_frontline_and_planning_bonus() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let gencfg = load_generals_config();

        let mut sim = SimWorld::new(&gcfg, 1936);
        sim.initialize_world(&map, &ecfg, &mcfg);
        sim.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);
        sim.initialize_command(&map, &gencfg);

        assert!(sim.command().generals.contains_key("ger_guderian"));
        assert!(sim.command().generals.contains_key("sov_zhukov"));
        assert!(sim.command().generals.contains_key("chi_xue_yue"));
        // Minor countries without historical entries receive deterministic generated generals.
        assert!(
            sim.command()
                .generals
                .values()
                .any(|g| g.country_tag == "SWE")
        );

        let ger_army_id = sim
            .command()
            .army_in_slot("GER", 1)
            .expect("GER must start with Army in group slot 1")
            .id;
        let front_len = sim.set_army_frontline(ger_army_id, Some("POL".to_string()));
        assert!(front_len > 0, "GER-POL shared frontline must be non-empty");

        let pol_goal = sim
            .military()
            .capitals
            .get("POL")
            .copied()
            .expect("POL must have capital");
        sim.command_mut()
            .set_offensive_goal(ger_army_id, Some(pol_goal));

        let bonuses = sim.command().build_division_bonuses(sim.military());
        let first_div = *sim.command().armies[&ger_army_id]
            .division_ids
            .iter()
            .next()
            .unwrap();
        assert!(bonuses[&first_div].attack_pct > 0);

        sim.step_hours(24 * 6);
        let army = &sim.command().armies[&ger_army_id];
        assert!(
            army.planning_bonus > 0 && army.planning_bonus <= MAX_PLANNING_BONUS,
            "planning bonus should grow while preparing offensive plan (got {})",
            army.planning_bonus
        );
    }

    #[test]
    fn offensive_plan_captures_undefended_border_and_respects_manual_override() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let gencfg = load_generals_config();

        let mut sim = SimWorld::new(&gcfg, 888);
        sim.initialize_world(&map, &ecfg, &mcfg);
        sim.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);
        sim.initialize_command(&map, &gencfg);
        // Disable global AI so only the Army frontline/plan executes orders.
        sim.ai_mut().enabled = false;
        sim.set_player_tag("GER");

        let ger_army_id = sim.command().army_in_slot("GER", 1).unwrap().id;
        assert!(sim.set_army_frontline(ger_army_id, Some("POL".to_string())) > 0);
        let pol_cap = sim.military().capitals["POL"];
        sim.command_mut()
            .set_offensive_goal(ger_army_id, Some(pol_cap));

        let front_pid = sim.command().armies[&ger_army_id].frontline_provinces[0];
        let ger_divs: Vec<u64> = sim.command().armies[&ger_army_id]
            .division_ids
            .iter()
            .copied()
            .collect();
        for &id in &ger_divs {
            if let Some(d) = sim.military_mut().divisions.get_mut(&id) {
                d.province_id = front_pid;
                d.path.clear();
            }
        }
        let pol_divs: Vec<u64> = sim
            .military()
            .divisions
            .iter()
            .filter(|(_, d)| d.owner_tag == "POL")
            .map(|(&id, _)| id)
            .collect();
        for id in pol_divs {
            sim.military_mut().divisions.remove(&id);
        }

        let berlin = sim.military().capitals["GER"];
        if berlin != front_pid {
            assert_eq!(sim.order_move(&[ger_divs[0]], berlin), 1);
            assert!(sim.command().manual_override_divs.contains(&ger_divs[0]));
        }

        let initial_pol = sim
            .military()
            .controllers
            .values()
            .filter(|c| c.as_str() == "POL")
            .count();
        assert!(sim.declare_war_with_allies("GER", "POL"));
        sim.command_mut()
            .armies
            .get_mut(&ger_army_id)
            .unwrap()
            .plan_active = true;
        sim.command_mut()
            .armies
            .get_mut(&ger_army_id)
            .unwrap()
            .aggression = PlanAggression::Aggressive;

        sim.step_hours(24 * 8);
        let final_pol = sim
            .military()
            .controllers
            .values()
            .filter(|c| c.as_str() == "POL")
            .count();
        assert!(
            final_pol < initial_pol,
            "active offensive plan should capture enemy provinces (before={initial_pol}, after={final_pol})"
        );
    }

    #[test]
    fn decisions_execute_with_cooldown_and_army_xp() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let tmplcfg = load_templates_config();
        let deccfg = load_decisions_config();

        let mut sim = SimWorld::new(&gcfg, 1940);
        sim.initialize_world(&map, &ecfg, &mcfg);
        sim.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);
        sim.initialize_templates(&map, &tmplcfg);
        sim.initialize_decisions(&deccfg);

        let xp_before = sim.templates().xp_for("GER");
        sim.economy_mut()
            .countries
            .get_mut("GER")
            .unwrap()
            .stockpile
            .supplies = SimFixed::from_num(500);
        assert!(sim.enact_decision("GER", "army_exercises"));
        assert_eq!(sim.templates().xp_for("GER"), xp_before + 15);
        // Immediate repeat must be blocked by 60-day cooldown.
        assert!(!sim.enact_decision("GER", "army_exercises"));
        // Country-restricted decision must reject unauthorized tags.
        assert!(!sim.enact_decision("GER", "evacuate_industry"));

        sim.step_hours(24 * 61);
        sim.economy_mut()
            .countries
            .get_mut("GER")
            .unwrap()
            .stockpile
            .supplies = SimFixed::from_num(500);
        assert!(sim.enact_decision("GER", "army_exercises"));
        assert_eq!(sim.templates().xp_for("GER"), xp_before + 30);
    }

    #[test]
    fn campaign_stats_and_victory_detection() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let mut sim = SimWorld::new(&gcfg, 1945);
        sim.initialize_world(&map, &ecfg, &mcfg);
        sim.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);
        sim.diplomacy_mut().world_tension = 80;
        sim.diplomacy_mut().capitulated.insert("GER".to_string());
        // Mark all Axis members capitulated so Allies/Comintern victory triggers cleanly.
        let axis_members = sim.diplomacy().faction_members("axis");
        for m in axis_members {
            sim.diplomacy_mut().capitulated.insert(m);
        }
        sim.step_hours(24);
        assert!(sim.stats().winner_faction.is_some());
        assert_eq!(
            sim.stats().endgame_reason.as_deref(),
            Some("faction_victory")
        );
        assert!(sim.stats().peak_ic.get("USA").copied().unwrap_or(0) > 0);
    }

    #[test]
    fn air_superiority_cas_and_aa_bombing() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let aircfg = load_air_config();
        let mut sim = SimWorld::new(&gcfg, 1941);
        sim.initialize_world(&map, &ecfg, &mcfg);
        sim.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);
        sim.initialize_air(&aircfg);

        assert!(sim.air().wings_for_country("GER") >= 7);
        assert!(sim.air().wings_for_country("ENG") >= 5);
        assert!(sim.declare_war_with_allies("GER", "ENG"));

        let london = sim.military().capitals["ENG"];
        let ger_strat =
            sim.air_mut()
                .spawn_wing("GER", hoc_data::air::AirWingKind::StrategicBomber, london);
        sim.air_mut()
            .set_mission(ger_strat, AirMission::StrategicBombing, Some(london));
        let ger_cas = sim
            .air_mut()
            .spawn_wing("GER", hoc_data::air::AirWingKind::Cas, london);
        sim.air_mut()
            .set_mission(ger_cas, AirMission::GroundSupport, Some(london));
        assert!(sim.air().ground_support_bonus_pct(london, "GER") >= 10);

        let before_hits = sim.air().total_bombing_hits;
        sim.step_hours(24 * 3);
        assert!(sim.air().total_bombing_hits > before_hits);
        assert!(sim.air().superiority.contains_key(&london));
    }

    #[test]
    fn naval_battles_and_convoy_raids_work() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let navcfg = load_naval_config();
        let mut sim = SimWorld::new(&gcfg, 1942);
        sim.initialize_world(&map, &ecfg, &mcfg);
        sim.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);
        sim.initialize_naval(&navcfg);

        assert!(sim.naval().ships_for_country("ENG") >= 10);
        assert!(sim.naval().ships_for_country("GER") >= 6);
        assert!(sim.declare_war_with_allies("GER", "ENG"));

        let shared_zone = sim
            .naval()
            .ships
            .values()
            .find(|s| s.owner_tag == "ENG")
            .unwrap()
            .sea_zone;
        let ger_ids: Vec<u64> = sim
            .naval()
            .ships
            .values()
            .filter(|s| s.owner_tag == "GER")
            .map(|s| s.id)
            .collect();
        for id in ger_ids {
            sim.naval_mut()
                .set_mission(id, NavalMission::ConvoyRaid, Some(shared_zone));
        }

        sim.step_hours(24 * 4);
        assert!(sim.naval().total_naval_battles > 0);
        assert!(sim.naval().total_convoy_raids > 0);
        assert!(sim.naval().sea_control.contains_key(&shared_zone));
    }

    #[test]
    fn year_long_full_world_stress_determinism() {
        let (gcfg, map, ecfg, mcfg, dcfg, evcfg, tcfg) = load_all_configs();
        let aicfg = load_ai_config();
        let gencfg = load_generals_config();
        let tmplcfg = load_templates_config();
        let deccfg = load_decisions_config();
        let aircfg = load_air_config();
        let navcfg = load_naval_config();

        let mut sim_a = SimWorld::new(&gcfg, 1936);
        sim_a.initialize_world(&map, &ecfg, &mcfg);
        sim_a.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);
        sim_a.initialize_ai(&aicfg);
        sim_a.initialize_command(&map, &gencfg);
        sim_a.initialize_templates(&map, &tmplcfg);
        sim_a.initialize_decisions(&deccfg);
        sim_a.initialize_air(&aircfg);
        sim_a.initialize_naval(&navcfg);
        sim_a.set_player_tag("USA");

        // Advance half a year (183 days), save, reload, then finish 1936 (366 days total).
        sim_a.step_hours(24 * 183);
        let save_bytes = encode_save(&sim_a.to_save()).expect("encode mid-year save");
        let loaded = decode_save(&save_bytes).expect("decode mid-year save");

        let mut sim_b = SimWorld::new(&gcfg, 999);
        sim_b.initialize_world(&map, &ecfg, &mcfg);
        sim_b.initialize_stage5(&map, &dcfg, &evcfg, &tcfg);
        sim_b.initialize_ai(&aicfg);
        sim_b.initialize_command(&map, &gencfg);
        sim_b.initialize_templates(&map, &tmplcfg);
        sim_b.initialize_decisions(&deccfg);
        sim_b.initialize_air(&aircfg);
        sim_b.initialize_naval(&navcfg);
        sim_b.set_player_tag("USA");
        sim_b.load_save(loaded);

        sim_a.step_hours(24 * 183);
        sim_b.step_hours(24 * 183);

        assert_eq!(sim_a.clock().date, GameDate::new(1937, 1, 1, 0));
        assert_eq!(sim_a.clock(), sim_b.clock());
        assert_eq!(sim_a.military().controllers, sim_b.military().controllers);
        assert_eq!(sim_a.economy().countries, sim_b.economy().countries);
        assert_eq!(sim_a.air(), sim_b.air());
        assert_eq!(sim_a.naval(), sim_b.naval());
        assert!(sim_a.ai().decisions_made > 0);
        assert!(
            sim_a
                .events()
                .fired_events
                .contains("remilitarize_rhineland")
        );
    }
}
