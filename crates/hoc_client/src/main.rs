mod loc;
mod ui;

use std::time::Duration;

use bevy::prelude::*;
use bevy_common_assets::ron::RonAssetPlugin;
use bevy_egui::{EguiPlugin, EguiPrimaryContextPass};
use bevy_inspector_egui::quick::WorldInspectorPlugin;
use hoc_data::config::GameConfig;
use hoc_sim::SimWorld;
use serde::Deserialize;

use loc::LocResource;

/// Bevy asset wrapper for `assets/data/game_config.ron` with hot-reload support.
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct GameConfigAsset(pub GameConfig);

#[derive(Resource)]
pub struct ConfigHandle(pub Handle<GameConfigAsset>);

#[derive(Resource)]
pub struct SimResource(pub SimWorld);

#[derive(Resource, Default)]
pub struct InspectorOpen(pub bool);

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
    let sim = SimWorld::new(&default_cfg, 1936);

    App::new()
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
            EguiPlugin::default(),
            WorldInspectorPlugin::new().run_if(inspector_is_open),
        ))
        .init_resource::<LocResource>()
        .init_resource::<InspectorOpen>()
        .init_resource::<SimTickTimer>()
        .insert_resource(SimResource(sim))
        .add_systems(Startup, setup_system)
        .add_systems(Update, (toggle_inspector_system, advance_sim_system))
        .add_systems(EguiPrimaryContextPass, ui::draw_hud_system)
        .run();
}

fn inspector_is_open(state: Res<InspectorOpen>) -> bool {
    state.0
}

fn setup_system(mut commands: Commands, asset_server: Res<AssetServer>) {
    commands.spawn(Camera2d);
    let handle: Handle<GameConfigAsset> = asset_server.load("data/game_config.ron");
    commands.insert_resource(ConfigHandle(handle));
}

fn toggle_inspector_system(keys: Res<ButtonInput<KeyCode>>, mut state: ResMut<InspectorOpen>) {
    if keys.just_pressed(KeyCode::F12) {
        state.0 = !state.0;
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
