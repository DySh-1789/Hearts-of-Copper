mod loc;
mod map;
mod theme;
mod ui;

use std::time::Duration;

use bevy::prelude::*;
use bevy::sprite_render::Material2dPlugin;
use bevy_common_assets::ron::RonAssetPlugin;
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass};
use bevy_inspector_egui::quick::WorldInspectorPlugin;
use hoc_data::ai::AiConfig;
use hoc_data::config::GameConfig;
use hoc_data::diplomacy::DiplomacyConfig;
use hoc_data::economy::EconomyConfig;
use hoc_data::events::EventsConfig;
use hoc_data::military::MilitaryConfig;
use hoc_data::tech::TechConfig;
use hoc_sim::{ResourceKind, SimWorld};
use serde::Deserialize;

use loc::LocResource;
use map::{WorldMapAsset, WorldMapMaterial};

/// Bevy asset wrapper for `assets/data/game_config.ron` with hot-reload support.
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct GameConfigAsset(pub GameConfig);

/// Bevy asset wrapper for `assets/data/economy_config.ron`.
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct EconomyConfigAsset(pub EconomyConfig);

/// Bevy asset wrapper for `assets/data/military_config.ron`.
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct MilitaryConfigAsset(pub MilitaryConfig);

/// Bevy asset wrapper for `assets/data/diplomacy_config.ron`.
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct DiplomacyConfigAsset(pub DiplomacyConfig);

/// Bevy asset wrapper for `assets/data/events_config.ron`.
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct EventsConfigAsset(pub EventsConfig);

/// Bevy asset wrapper for `assets/data/tech_config.ron`.
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct TechConfigAsset(pub TechConfig);

/// Bevy asset wrapper for `assets/data/ai_config.ron`.
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct AiConfigAsset(pub AiConfig);

#[derive(Resource)]
pub struct ConfigHandle(pub Handle<GameConfigAsset>);

#[derive(Resource)]
pub struct EconConfigFallback(pub EconomyConfig);

#[derive(Resource)]
pub struct MilConfigFallback(pub MilitaryConfig);

#[derive(Resource)]
pub struct DipConfigFallback(pub DiplomacyConfig);

#[derive(Resource)]
pub struct EvConfigFallback(pub EventsConfig);

#[derive(Resource)]
pub struct TechConfigFallback(pub TechConfig);

#[derive(Resource)]
pub struct AiConfigFallback(pub AiConfig);

#[derive(Resource)]
pub struct SimResource(pub SimWorld);

#[derive(Resource, Default)]
pub struct InspectorOpen(pub bool);

/// Interactive UI panel toggles and draft form values for economy/production/trade/army/stage5.
#[derive(Resource)]
pub struct UiState {
    pub player_tag: String,
    pub show_econ: bool,
    pub show_prod: bool,
    pub show_trade: bool,
    pub show_army: bool,
    pub show_dip: bool,
    pub show_tech: bool,
    pub show_events: bool,
    pub selected_divs: Vec<u64>,
    pub draft_consumer: u8,
    pub draft_production: u8,
    pub draft_supplies: u8,
    pub synced_tag: String,
    pub trade_partner: String,
    pub trade_export_kind: ResourceKind,
    pub trade_export_amt: u32,
    pub trade_import_kind: ResourceKind,
    pub trade_import_amt: u32,
    pub dip_target: String,
    pub last_status: Option<String>,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            player_tag: "GER".to_string(),
            show_econ: false,
            show_prod: false,
            show_trade: false,
            show_army: false,
            show_dip: false,
            show_tech: false,
            show_events: false,
            selected_divs: Vec::new(),
            draft_consumer: 24,
            draft_production: 56,
            draft_supplies: 20,
            synced_tag: String::new(),
            trade_partner: "SOV".to_string(),
            trade_export_kind: ResourceKind::Energy,
            trade_export_amt: 20,
            trade_import_kind: ResourceKind::Oil,
            trade_import_amt: 10,
            dip_target: "POL".to_string(),
            last_status: None,
        }
    }
}

#[derive(Resource)]
struct SimTickTimer(Timer);

impl Default for SimTickTimer {
    fn default() -> Self {
        Self(Timer::new(Duration::from_millis(250), TimerMode::Repeating))
    }
}

fn main() {
    let default_cfg =
        GameConfig::from_ron_str(include_str!("../../../assets/data/game_config.ron"))
            .expect("default game_config.ron must be valid");
    let default_econ =
        EconomyConfig::from_ron_str(include_str!("../../../assets/data/economy_config.ron"))
            .expect("default economy_config.ron must be valid");
    let default_mil =
        MilitaryConfig::from_ron_str(include_str!("../../../assets/data/military_config.ron"))
            .expect("default military_config.ron must be valid");
    let default_dip =
        DiplomacyConfig::from_ron_str(include_str!("../../../assets/data/diplomacy_config.ron"))
            .expect("default diplomacy_config.ron must be valid");
    let default_ev =
        EventsConfig::from_ron_str(include_str!("../../../assets/data/events_config.ron"))
            .expect("default events_config.ron must be valid");
    let default_tech =
        TechConfig::from_ron_str(include_str!("../../../assets/data/tech_config.ron"))
            .expect("default tech_config.ron must be valid");
    let default_ai = AiConfig::from_ron_str(include_str!("../../../assets/data/ai_config.ron"))
        .expect("default ai_config.ron must be valid");
    let sim = SimWorld::new(&default_cfg, 1936);

    let mut app = App::new();
    app.insert_resource(ClearColor(Color::srgb(0.06, 0.14, 0.24)))
        .add_plugins((
            DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "Hearts of Copper".into(),
                    resolution: (1280u32, 720u32).into(),
                    ..default()
                }),
                ..default()
            }),
            RonAssetPlugin::<GameConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<EconomyConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<MilitaryConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<DiplomacyConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<EventsConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<TechConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<AiConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<WorldMapAsset>::new(&["ron"]),
            Material2dPlugin::<WorldMapMaterial>::default(),
            EguiPlugin::default(),
            WorldInspectorPlugin::new().run_if(inspector_is_open),
        ))
        .init_resource::<LocResource>()
        .init_resource::<InspectorOpen>()
        .init_resource::<UiState>()
        .init_resource::<SimTickTimer>()
        .insert_resource(EconConfigFallback(default_econ))
        .insert_resource(MilConfigFallback(default_mil))
        .insert_resource(DipConfigFallback(default_dip))
        .insert_resource(EvConfigFallback(default_ev))
        .insert_resource(TechConfigFallback(default_tech))
        .insert_resource(AiConfigFallback(default_ai))
        .insert_resource(SimResource(sim))
        .add_systems(Startup, (setup_system, map::load_map_assets))
        .add_systems(
            Update,
            (
                toggle_inspector_system,
                pause_hotkey_system,
                advance_sim_system,
                map::initialize_map_when_ready,
                map::map_camera_system,
                map::map_mode_hotkeys_system,
                map::map_pick_and_sync_system,
            ),
        )
        .add_systems(EguiPrimaryContextPass, ui::draw_hud_system);

    map::register_world_map_shader(&mut app);
    app.run();
}

fn inspector_is_open(state: Res<InspectorOpen>) -> bool {
    state.0
}

fn setup_system(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut cfg_assets: ResMut<Assets<GameConfigAsset>>,
) {
    commands.spawn(Camera2d);
    let handle = if std::path::Path::new("assets/data/game_config.ron").exists() {
        asset_server.load("data/game_config.ron")
    } else {
        let cfg = GameConfig::from_ron_str(include_str!("../../../assets/data/game_config.ron"))
            .expect("embedded game_config.ron must be valid");
        cfg_assets.add(GameConfigAsset(cfg))
    };
    commands.insert_resource(ConfigHandle(handle));
}

fn toggle_inspector_system(keys: Res<ButtonInput<KeyCode>>, mut state: ResMut<InspectorOpen>) {
    if keys.just_pressed(KeyCode::F12) {
        state.0 = !state.0;
    }
}

fn pause_hotkey_system(
    keys: Res<ButtonInput<KeyCode>>,
    mut contexts: EguiContexts,
    mut sim: ResMut<SimResource>,
) {
    if contexts
        .ctx_mut()
        .map(|c| c.egui_wants_keyboard_input())
        .unwrap_or(false)
    {
        return;
    }
    if keys.just_pressed(KeyCode::Space) {
        let paused = sim.0.clock().paused;
        sim.0.clock_mut().paused = !paused;
    }
}

fn advance_sim_system(
    time: Res<Time>,
    mut timer: ResMut<SimTickTimer>,
    mut sim: ResMut<SimResource>,
) {
    if sim.0.clock().paused {
        return;
    }
    if timer.0.tick(time.delta()).just_finished() {
        let hours = sim.0.clock().speed.hours_per_pulse();
        sim.0.step_hours(hours);
    }
}
