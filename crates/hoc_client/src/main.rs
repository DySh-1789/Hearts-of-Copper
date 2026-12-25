mod audio;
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
use hoc_data::air::AirConfig;
use hoc_data::config::GameConfig;
use hoc_data::decisions::DecisionsConfig;
use hoc_data::diplomacy::DiplomacyConfig;
use hoc_data::economy::EconomyConfig;
use hoc_data::events::EventsConfig;
use hoc_data::generals::GeneralsConfig;
use hoc_data::military::MilitaryConfig;
use hoc_data::naval::NavalConfig;
use hoc_data::tech::TechConfig;
use hoc_data::templates::TemplatesConfig;
use hoc_sim::{
    ResourceKind, SaveMetadata, SimWorld, delete_save_file, list_save_files, load_from_file,
    sanitize_slot_name, save_path_for_slot, save_to_file,
};
use serde::Deserialize;

use loc::LocResource;
use map::{MapState, WorldMapAsset, WorldMapMaterial};

pub const SAVES_DIR: &str = "saves";
pub const QUICKSAVE_SLOT: &str = "quicksave";
pub const AUTOSAVE_SLOT: &str = "autosave";

/// Top-level client screen separating live-map main menu, country selection, and active play.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppScreen {
    #[default]
    MainMenu,
    CountrySelect,
    Playing,
}

/// Interactive map click mode for binding army frontlines or offensive plan goals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MapOrderMode {
    #[default]
    Normal,
    PickFrontline(u64),
    PickGoal(u64),
}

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

/// Bevy asset wrapper for `assets/data/generals_config.ron`.
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct GeneralsConfigAsset(pub GeneralsConfig);

/// Bevy asset wrapper for `assets/data/templates_config.ron`.
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct TemplatesConfigAsset(pub TemplatesConfig);

/// Bevy asset wrapper for `assets/data/decisions_config.ron`.
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct DecisionsConfigAsset(pub DecisionsConfig);

/// Bevy asset wrapper for `assets/data/air_config.ron`.
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct AirConfigAsset(pub AirConfig);

/// Bevy asset wrapper for `assets/data/naval_config.ron`.
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct NavalConfigAsset(pub NavalConfig);

#[derive(Resource)]
pub struct ConfigHandle(pub Handle<GameConfigAsset>);

/// Unified resource bundling all embedded/fallback RON game configs (keeps Bevy system signatures compact).
#[derive(Resource)]
pub struct GameConfigsFallback {
    pub econ: EconomyConfig,
    pub mil: MilitaryConfig,
    pub dip: DiplomacyConfig,
    pub ev: EventsConfig,
    pub tech: TechConfig,
    pub ai: AiConfig,
    pub generals: GeneralsConfig,
    pub templates: TemplatesConfig,
    pub decisions: DecisionsConfig,
    pub air: AirConfig,
    pub naval: NavalConfig,
}

#[derive(Resource)]
pub struct SimResource(pub SimWorld);

#[derive(Resource, Default)]
pub struct InspectorOpen(pub bool);

/// Interactive UI panel toggles and draft form values across Stages 3-12.
#[derive(Resource)]
pub struct UiState {
    pub player_tag: String,
    pub country_select_tag: String,
    pub show_econ: bool,
    pub show_prod: bool,
    pub show_trade: bool,
    pub show_army: bool,
    pub show_designer: bool,
    pub show_air: bool,
    pub show_navy: bool,
    pub show_ledger: bool,
    pub ledger_sort_col: u8,
    pub show_decisions: bool,
    pub show_dip: bool,
    pub show_tech: bool,
    pub show_events: bool,
    pub show_saves: bool,
    pub show_summary: bool,
    pub designer_template_id: String,
    pub designer_new_name: String,
    pub selected_divs: Vec<u64>,
    pub selected_army_id: Option<u64>,
    pub general_picker_army: Option<u64>,
    pub order_mode: MapOrderMode,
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
    pub save_slot_name: String,
    pub autosave_monthly: bool,
    pub last_autosave_key: (i32, u8),
    pub save_list: Vec<SaveMetadata>,
    pub save_list_dirty: bool,
    pub last_status: Option<String>,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            player_tag: "GER".to_string(),
            country_select_tag: "GER".to_string(),
            show_econ: false,
            show_prod: false,
            show_trade: false,
            show_army: false,
            show_designer: false,
            show_air: false,
            show_navy: false,
            show_ledger: false,
            ledger_sort_col: 0,
            show_decisions: false,
            show_dip: false,
            show_tech: false,
            show_events: false,
            show_saves: false,
            show_summary: false,
            designer_template_id: "infantry_div".to_string(),
            designer_new_name: "Shock Div".to_string(),
            selected_divs: Vec::new(),
            selected_army_id: None,
            general_picker_army: None,
            order_mode: MapOrderMode::Normal,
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
            save_slot_name: "campaign_1936".to_string(),
            autosave_monthly: true,
            last_autosave_key: (1936, 1),
            save_list: Vec::new(),
            save_list_dirty: true,
            last_status: None,
        }
    }
}

/// Saves the current simulation atomically to `saves/<slot>.hoc` and updates HUD status.
pub fn save_game_to_slot(
    sim: &SimWorld,
    loc: &LocResource,
    ui_state: &mut UiState,
    raw_slot: &str,
) {
    let slot = sanitize_slot_name(raw_slot);
    let path = save_path_for_slot(std::path::Path::new(SAVES_DIR), &slot);
    let save = sim.to_save();
    match save_to_file(&save, &path) {
        Ok(()) => {
            ui_state.save_list_dirty = true;
            ui_state.last_status = Some(format!("{}: {slot}.hoc", loc.0.t("saves-saved-msg")));
        }
        Err(err) => {
            tracing::error!(%err, ?path, "failed to save game");
            ui_state.last_status = Some(format!("{}: {err}", loc.0.t("saves-error")));
        }
    }
}

/// Loads a `.hoc` save file into `SimWorld`, resets transient UI selections, and forces LUT refresh.
pub fn load_game_from_path(
    sim: &mut SimWorld,
    loc: &LocResource,
    ui_state: &mut UiState,
    map_state: Option<&mut MapState>,
    path: &std::path::Path,
) {
    if !path.exists() {
        ui_state.last_status = Some(loc.0.t("saves-not-found"));
        return;
    }
    match load_from_file(path) {
        Ok(save) => {
            let d = save.clock.date;
            sim.load_save(save);
            ui_state.selected_divs.clear();
            ui_state.synced_tag.clear();
            ui_state.last_autosave_key = (d.year, d.month);
            if let Some(ms) = map_state {
                ms.dirty_lut = true;
                ms.last_control_rev = 0;
                ms.last_econ_day = u64::MAX;
            }
            let slot = path.file_stem().and_then(|s| s.to_str()).unwrap_or("save");
            ui_state.last_status = Some(format!("{}: {slot}.hoc", loc.0.t("saves-loaded-msg")));
        }
        Err(err) => {
            tracing::error!(%err, ?path, "failed to load game");
            ui_state.last_status = Some(format!("{}: {err}", loc.0.t("saves-error")));
        }
    }
}

/// Refreshes the cached save list in `UiState` from `./saves/`.
pub fn refresh_save_list(ui_state: &mut UiState) {
    ui_state.save_list = list_save_files(std::path::Path::new(SAVES_DIR));
    ui_state.save_list_dirty = false;
}

/// Deletes a save file and schedules a list refresh.
pub fn delete_saved_slot(loc: &LocResource, ui_state: &mut UiState, path: &std::path::Path) {
    let slot = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("save")
        .to_string();
    match delete_save_file(path) {
        Ok(()) => {
            ui_state.save_list_dirty = true;
            ui_state.last_status = Some(format!("{}: {slot}.hoc", loc.0.t("saves-deleted-msg")));
        }
        Err(err) => {
            tracing::error!(%err, ?path, "failed to delete save file");
            ui_state.last_status = Some(format!("{}: {err}", loc.0.t("saves-error")));
        }
    }
}

/// Returns the most recently modified `.hoc` save inside `./saves/` for the Continue button.
pub fn latest_save_file() -> Option<SaveMetadata> {
    list_save_files(std::path::Path::new(SAVES_DIR))
        .into_iter()
        .max_by_key(|m| (m.modified_unix_secs, m.slot.clone()))
}

/// Starts (or switches to) a campaign as `tag`, pausing cleanly and resetting transient selections.
pub fn start_campaign_as(
    tag: &str,
    sim: &mut SimWorld,
    ui_state: &mut UiState,
    map_state: Option<&mut MapState>,
    camera_tf: Option<&mut Transform>,
) {
    ui_state.player_tag = tag.to_string();
    ui_state.country_select_tag = tag.to_string();
    ui_state.synced_tag.clear();
    ui_state.selected_divs.clear();
    ui_state.selected_army_id = sim.command().army_in_slot(tag, 1).map(|a| a.id);
    ui_state.general_picker_army = None;
    ui_state.order_mode = MapOrderMode::Normal;
    ui_state.show_saves = false;
    sim.set_player_tag(tag);
    sim.clock_mut().paused = true;
    let cap_pid = sim.military().capitals.get(tag).copied();
    if let Some(ms) = map_state {
        ms.dirty_lut = true;
        ms.selected = cap_pid;
        if let Some(pid) = cap_pid
            && let Some(prov) = ms.data.provinces.get((pid - 1) as usize)
            && let Some(tf) = camera_tf
        {
            let target = ms.centroid_to_world(prov.centroid, 0.0);
            tf.translation.x = target.x;
            tf.translation.y = target.y;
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
    let default_gen =
        GeneralsConfig::from_ron_str(include_str!("../../../assets/data/generals_config.ron"))
            .expect("default generals_config.ron must be valid");
    let default_tmpl =
        TemplatesConfig::from_ron_str(include_str!("../../../assets/data/templates_config.ron"))
            .expect("default templates_config.ron must be valid");
    let default_decisions =
        DecisionsConfig::from_ron_str(include_str!("../../../assets/data/decisions_config.ron"))
            .expect("default decisions_config.ron must be valid");
    let default_air = AirConfig::from_ron_str(include_str!("../../../assets/data/air_config.ron"))
        .expect("default air_config.ron must be valid");
    let default_naval =
        NavalConfig::from_ron_str(include_str!("../../../assets/data/naval_config.ron"))
            .expect("default naval_config.ron must be valid");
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
            Material2dPlugin::<WorldMapMaterial>::default(),
            EguiPlugin::default(),
            WorldInspectorPlugin::new().run_if(inspector_is_open),
        ))
        .add_plugins((
            RonAssetPlugin::<GameConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<EconomyConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<MilitaryConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<DiplomacyConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<EventsConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<TechConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<AiConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<GeneralsConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<TemplatesConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<DecisionsConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<AirConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<NavalConfigAsset>::new(&["ron"]),
            RonAssetPlugin::<WorldMapAsset>::new(&["ron"]),
        ))
        .init_resource::<AppScreen>()
        .init_resource::<LocResource>()
        .init_resource::<InspectorOpen>()
        .init_resource::<UiState>()
        .init_resource::<SimTickTimer>()
        .init_resource::<audio::SfxQueue>()
        .insert_resource(GameConfigsFallback {
            econ: default_econ,
            mil: default_mil,
            dip: default_dip,
            ev: default_ev,
            tech: default_tech,
            ai: default_ai,
            generals: default_gen,
            templates: default_tmpl,
            decisions: default_decisions,
            air: default_air,
            naval: default_naval,
        })
        .insert_resource(SimResource(sim))
        .add_systems(
            Startup,
            (
                setup_system,
                map::load_map_assets,
                audio::setup_audio_system,
            ),
        )
        .add_systems(
            Update,
            (
                toggle_inspector_system,
                utility_hotkeys_system,
                advance_sim_system,
                map::initialize_map_when_ready,
                map::map_camera_system,
                map::map_mode_hotkeys_system,
                map::map_pick_and_sync_system,
                audio::play_audio_events_system,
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

#[allow(clippy::too_many_arguments)]
fn utility_hotkeys_system(
    keys: Res<ButtonInput<KeyCode>>,
    mut contexts: EguiContexts,
    screen: Res<AppScreen>,
    mut sim: ResMut<SimResource>,
    loc: Res<LocResource>,
    mut ui_state: ResMut<UiState>,
    mut map_state: Option<ResMut<MapState>>,
) {
    if *screen != AppScreen::Playing {
        if keys.just_pressed(KeyCode::Escape) && ui_state.show_saves {
            ui_state.show_saves = false;
        }
        return;
    }

    let egui_wants_kb = contexts
        .ctx_mut()
        .map(|c| c.egui_wants_keyboard_input())
        .unwrap_or(false);

    if keys.just_pressed(KeyCode::F5) && map_state.is_some() {
        save_game_to_slot(&sim.0, &loc, &mut ui_state, QUICKSAVE_SLOT);
        return;
    }
    if keys.just_pressed(KeyCode::F9) && map_state.is_some() {
        let path = save_path_for_slot(std::path::Path::new(SAVES_DIR), QUICKSAVE_SLOT);
        load_game_from_path(
            &mut sim.0,
            &loc,
            &mut ui_state,
            map_state.as_deref_mut(),
            &path,
        );
        return;
    }

    if egui_wants_kb {
        return;
    }

    // Army control groups: Ctrl+1..9 assigns selected divisions (or creates army); Alt+1..9 recalls.
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    let alt = keys.pressed(KeyCode::AltLeft) || keys.pressed(KeyCode::AltRight);
    if ctrl || alt {
        let digits = [
            (KeyCode::Digit1, 1u8),
            (KeyCode::Digit2, 2u8),
            (KeyCode::Digit3, 3u8),
            (KeyCode::Digit4, 4u8),
            (KeyCode::Digit5, 5u8),
            (KeyCode::Digit6, 6u8),
            (KeyCode::Digit7, 7u8),
            (KeyCode::Digit8, 8u8),
            (KeyCode::Digit9, 9u8),
        ];
        for (kc, slot) in digits {
            if !keys.just_pressed(kc) {
                continue;
            }
            let ptag = ui_state.player_tag.clone();
            if ctrl {
                if !ui_state.selected_divs.is_empty() {
                    let div_ids = ui_state.selected_divs.clone();
                    let target_army_id = if let Some(existing_id) =
                        sim.0.command().army_in_slot(&ptag, slot).map(|a| a.id)
                    {
                        sim.0.command_mut().assign_divisions(existing_id, &div_ids);
                        existing_id
                    } else {
                        let aid = sim.0.command_mut().create_army(&ptag, &div_ids, None);
                        sim.0.command_mut().set_group_slot(aid, Some(slot));
                        aid
                    };
                    ui_state.selected_army_id = Some(target_army_id);
                    ui_state.last_status =
                        Some(format!("{}: [{slot}]", loc.0.t("army-group-bound")));
                } else if let Some(army_id) =
                    sim.0.command().army_in_slot(&ptag, slot).map(|a| a.id)
                {
                    ui_state.selected_army_id = Some(army_id);
                    ui_state.selected_divs = sim.0.command().armies[&army_id]
                        .division_ids
                        .iter()
                        .copied()
                        .collect();
                }
            } else if alt
                && let Some(army_id) = sim.0.command().army_in_slot(&ptag, slot).map(|a| a.id)
            {
                ui_state.selected_army_id = Some(army_id);
                ui_state.selected_divs = sim.0.command().armies[&army_id]
                    .division_ids
                    .iter()
                    .copied()
                    .collect();
            }
        }
    }

    if keys.just_pressed(KeyCode::Space) {
        let paused = sim.0.clock().paused;
        sim.0.clock_mut().paused = !paused;
    }
    if keys.just_pressed(KeyCode::Equal) || keys.just_pressed(KeyCode::NumpadAdd) {
        let lvl = sim.0.clock().speed.level().saturating_add(1);
        sim.0.clock_mut().speed = hoc_sim::GameSpeed::new(lvl);
    }
    if keys.just_pressed(KeyCode::Minus) || keys.just_pressed(KeyCode::NumpadSubtract) {
        let lvl = sim.0.clock().speed.level().saturating_sub(1);
        sim.0.clock_mut().speed = hoc_sim::GameSpeed::new(lvl);
    }
    if keys.just_pressed(KeyCode::Escape) {
        if ui_state.order_mode != MapOrderMode::Normal {
            ui_state.order_mode = MapOrderMode::Normal;
        } else if ui_state.general_picker_army.is_some() {
            ui_state.general_picker_army = None;
        } else if ui_state.show_summary {
            ui_state.show_summary = false;
            sim.0.stats_mut().endgame_acknowledged = true;
        } else if ui_state.show_saves {
            ui_state.show_saves = false;
        } else if ui_state.show_decisions {
            ui_state.show_decisions = false;
        } else if ui_state.show_events {
            ui_state.show_events = false;
        } else if ui_state.show_tech {
            ui_state.show_tech = false;
        } else if ui_state.show_dip {
            ui_state.show_dip = false;
        } else if ui_state.show_ledger {
            ui_state.show_ledger = false;
        } else if ui_state.show_navy {
            ui_state.show_navy = false;
        } else if ui_state.show_air {
            ui_state.show_air = false;
        } else if ui_state.show_designer {
            ui_state.show_designer = false;
        } else if ui_state.show_army {
            ui_state.show_army = false;
        } else if ui_state.show_trade {
            ui_state.show_trade = false;
        } else if ui_state.show_prod {
            ui_state.show_prod = false;
        } else if ui_state.show_econ {
            ui_state.show_econ = false;
        } else if !ui_state.selected_divs.is_empty() {
            ui_state.selected_divs.clear();
            ui_state.selected_army_id = None;
        } else if let Some(ms) = map_state.as_deref_mut() {
            ms.selected = None;
        }
    }
}

fn advance_sim_system(
    time: Res<Time>,
    screen: Res<AppScreen>,
    mut timer: ResMut<SimTickTimer>,
    mut sim: ResMut<SimResource>,
    loc: Res<LocResource>,
    mut ui_state: ResMut<UiState>,
    map_state: Option<Res<MapState>>,
) {
    if *screen != AppScreen::Playing || sim.0.clock().paused {
        return;
    }
    if timer.0.tick(time.delta()).just_finished() {
        let hours = sim.0.clock().speed.hours_per_pulse();
        sim.0.step_hours(hours);
        if ui_state.autosave_monthly && map_state.is_some() {
            let d = sim.0.clock().date;
            if (d.year, d.month) != ui_state.last_autosave_key {
                ui_state.last_autosave_key = (d.year, d.month);
                save_game_to_slot(&sim.0, &loc, &mut ui_state, AUTOSAVE_SLOT);
            }
        }
    }
}
