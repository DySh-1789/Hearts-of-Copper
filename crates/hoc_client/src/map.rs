use std::collections::HashMap;
use std::path::Path;

use bevy::asset::{RenderAssetUsages, load_internal_asset, uuid_handle};
use bevy::image::{
    CompressedImageFormats, ImageLoaderSettings, ImageSampler, ImageType, TextureFormatPixelInfo,
};
use bevy::input::mouse::{MouseMotion, MouseWheel};
use bevy::prelude::*;
use bevy::render::render_resource::{
    AsBindGroup, Extent3d, ShaderType, TextureDimension, TextureFormat,
};
use bevy::shader::ShaderRef;
use bevy::sprite_render::{Material2d, MeshMaterial2d};
use bevy_egui::EguiContexts;
use hoc_data::map::{ProvinceKind, WorldMapData, pack_rgb};
use hoc_sim::{DiplomacyState, EconomyState, MilitaryState, SimFixed};
use serde::Deserialize;

use crate::{
    AiConfigFallback, AppScreen, DipConfigFallback, EconConfigFallback, EvConfigFallback,
    GeneralsConfigFallback, MapOrderMode, MilConfigFallback, SimResource, TechConfigFallback,
    UiState,
};

/// Embedded shader handle so `hoc_client.exe` works standalone without `assets/shaders/`.
pub const WORLD_MAP_SHADER_HANDLE: Handle<Shader> =
    uuid_handle!("9c1b2f3d-4e5a-6b7c-8d9e-0f1a2b3c4d5e");

pub fn register_world_map_shader(app: &mut App) {
    load_internal_asset!(
        app,
        WORLD_MAP_SHADER_HANDLE,
        "../../../assets/shaders/world_map.wgsl",
        Shader::from_wgsl
    );
}

/// Bevy asset wrapper for `assets/map/world_map.ron`.
#[derive(Asset, TypePath, Debug, Clone, Deserialize)]
#[serde(transparent)]
pub struct WorldMapAsset(pub WorldMapData);

/// Active map rendering mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MapMode {
    #[default]
    Political,
    Terrain,
    Resources,
    Supply,
    Diplomacy,
}

impl MapMode {
    pub const ALL: [MapMode; 5] = [
        MapMode::Political,
        MapMode::Terrain,
        MapMode::Resources,
        MapMode::Supply,
        MapMode::Diplomacy,
    ];

    pub fn loc_key(self) -> &'static str {
        match self {
            MapMode::Political => "map-mode-political",
            MapMode::Terrain => "map-mode-terrain",
            MapMode::Resources => "map-mode-resources",
            MapMode::Supply => "map-mode-supply",
            MapMode::Diplomacy => "map-mode-diplomacy",
        }
    }
}

/// GPU uniforms passed to `assets/shaders/world_map.wgsl`.
#[derive(Clone, Copy, ShaderType, Debug, Default)]
pub struct MapUniforms {
    pub map_size: Vec2,
    pub hovered_id: u32,
    pub selected_id: u32,
    pub camera_scale: f32,
    pub map_mode: u32,
    pub _pad1: u32,
    pub _pad2: u32,
}

/// Precomputed cartographic label anchor centered on a country's metropolitan homeland.
#[derive(Debug, Clone)]
pub struct CountryLabel {
    pub name: String,
    pub centroid: [u32; 2],
    /// Approximate pixel radius of the homeland cluster for zoom-responsive label sizing.
    pub span_px: f32,
}

/// Custom 2D shader material rendering the world map from integer ID and LUT textures.
#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct WorldMapMaterial {
    #[uniform(0)]
    pub uniforms: MapUniforms,
    #[texture(1)]
    pub id_tex: Handle<Image>,
    #[texture(2)]
    pub lut_tex: Handle<Image>,
}

impl Material2d for WorldMapMaterial {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Handle(WORLD_MAP_SHADER_HANDLE)
    }
}

#[derive(Resource)]
pub struct PendingMapAssets {
    pub meta: Handle<WorldMapAsset>,
    pub bitmap: Handle<Image>,
}

/// Loaded runtime map state backing O(1) province picking and fast LUT updates.
#[derive(Resource)]
pub struct MapState {
    pub data: WorldMapData,
    pub width: u32,
    pub height: u32,
    pub id_grid: Vec<u16>,
    pub country_labels: Vec<CountryLabel>,
    pub lut_handle: Handle<Image>,
    pub material_handle: Handle<WorldMapMaterial>,
    pub mode: MapMode,
    pub hovered: Option<u32>,
    pub selected: Option<u32>,
    pub dirty_lut: bool,
    pub last_econ_day: u64,
    pub last_control_rev: u64,
    pub right_press_pos: Option<Vec2>,
    pub drag_box_start: Option<Vec2>,
    pub drag_box_current: Option<Vec2>,
}

impl MapState {
    pub fn set_mode(&mut self, mode: MapMode) {
        if self.mode != mode {
            self.mode = mode;
            self.dirty_lut = true;
        }
    }

    /// World-space dimensions matching the bitmap aspect ratio.
    pub fn world_size(&self) -> Vec2 {
        // Fit base width around 2048 world units so camera zooms feel natural.
        Vec2::new(2048.0, 2048.0 * (self.height as f32 / self.width as f32))
    }

    /// Converts bitmap pixel coordinates `[x, y]` to the world-space copy closest to `ref_x`.
    pub fn centroid_to_world(&self, centroid: [u32; 2], ref_x: f32) -> Vec2 {
        let size = self.world_size();
        let mut x = (centroid[0] as f32 / self.width as f32 - 0.5) * size.x;
        let y = (0.5 - centroid[1] as f32 / self.height as f32) * size.y;
        while x - ref_x > size.x * 0.5 {
            x -= size.x;
        }
        while x - ref_x < -size.x * 0.5 {
            x += size.x;
        }
        Vec2::new(x, y)
    }

    pub fn pick_world(&self, world_pos: Vec2) -> Option<u32> {
        let size = self.world_size();
        let u = (world_pos.x / size.x + 0.5).rem_euclid(1.0);
        let v = 0.5 - world_pos.y / size.y;
        if !(0.0..1.0).contains(&v) {
            return None;
        }
        let px = (u * self.width as f32).floor() as usize;
        let py = (v * self.height as f32).floor() as usize;
        let idx = py.min(self.height as usize - 1) * (self.width as usize)
            + px.min(self.width as usize - 1);
        let id = self.id_grid[idx] as u32;
        (id > 0).then_some(id)
    }
}

pub fn load_map_assets(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut meta_assets: ResMut<Assets<WorldMapAsset>>,
    mut images: ResMut<Assets<Image>>,
) {
    // Load from disk when `assets/` is present (modding + hot-reload), else fall back to embedded bytes.
    let meta = if Path::new("assets/map/world_map.ron").exists() {
        asset_server.load::<WorldMapAsset>("map/world_map.ron")
    } else {
        let data = WorldMapData::from_ron_str(include_str!("../../../assets/map/world_map.ron"))
            .expect("embedded world_map.ron must be valid");
        meta_assets.add(WorldMapAsset(data))
    };

    let bitmap = if Path::new("assets/map/provinces.png").exists() {
        asset_server
            .load_builder()
            .with_settings::<ImageLoaderSettings>(|settings| {
                settings.is_srgb = false;
                settings.sampler = ImageSampler::nearest();
            })
            .load::<Image>("map/provinces.png")
    } else {
        let img = Image::from_buffer(
            include_bytes!("../../../assets/map/provinces.png"),
            ImageType::Extension("png"),
            CompressedImageFormats::NONE,
            false,
            ImageSampler::nearest(),
            RenderAssetUsages::MAIN_WORLD,
        )
        .expect("embedded provinces.png must decode");
        images.add(img)
    };

    commands.insert_resource(PendingMapAssets { meta, bitmap });
}

/// Finalizes GPU ID/LUT textures and spawns the map mesh once RON + PNG finish loading.
#[allow(clippy::too_many_arguments)]
pub fn initialize_map_when_ready(
    mut commands: Commands,
    pending: Option<Res<PendingMapAssets>>,
    existing: Option<Res<MapState>>,
    meta_assets: Res<Assets<WorldMapAsset>>,
    econ_cfg: Res<EconConfigFallback>,
    mil_cfg: Res<MilConfigFallback>,
    dip_cfg: Res<DipConfigFallback>,
    ev_cfg: Res<EvConfigFallback>,
    tech_cfg: Res<TechConfigFallback>,
    ai_cfg: Res<AiConfigFallback>,
    gen_cfg: Res<GeneralsConfigFallback>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<WorldMapMaterial>>,
    mut sim: ResMut<SimResource>,
    mut camera_q: Query<(&mut Projection, &mut Transform), With<Camera2d>>,
) {
    if existing.is_some() {
        return;
    }
    let Some(pending) = pending else {
        return;
    };
    let Some(meta_asset) = meta_assets.get(&pending.meta) else {
        return;
    };
    let Some(bitmap_img) = images.get(&pending.bitmap) else {
        return;
    };
    let Some(raw_bytes) = bitmap_img.data.as_ref() else {
        return;
    };

    let data = meta_asset.0.clone();
    let w = data.map_width;
    let h = data.map_height;
    let total = (w as usize) * (h as usize);

    let bytes_per_px = bitmap_img
        .texture_descriptor
        .format
        .pixel_size()
        .unwrap_or(4);
    if raw_bytes.len() < total * bytes_per_px {
        tracing::error!(
            expected = total * bytes_per_px,
            actual = raw_bytes.len(),
            "provinces.png buffer smaller than expected"
        );
        return;
    }

    // Build fast RGB -> province_id lookup and compact country indices (1..=255).
    let mut rgb_to_id: HashMap<u32, u16> = HashMap::with_capacity(data.provinces.len());
    for prov in &data.provinces {
        rgb_to_id.insert(pack_rgb(prov.rgb), prov.id as u16);
    }

    let mut country_indices: HashMap<String, u8> = HashMap::with_capacity(data.countries.len());
    for (i, c) in data.countries.iter().enumerate() {
        country_indices.insert(c.tag.clone(), (i + 1).min(255) as u8);
    }

    let mut id_grid = vec![0u16; total];
    let mut id_tex_bytes = vec![0u8; total * 4];

    for (i, cell) in id_grid.iter_mut().enumerate() {
        let off = i * bytes_per_px;
        let rgb_key = pack_rgb([raw_bytes[off], raw_bytes[off + 1], raw_bytes[off + 2]]);
        let pid = rgb_to_id.get(&rgb_key).copied().unwrap_or(0);
        *cell = pid;

        let out_off = i * 4;
        if pid > 0 {
            let prov = &data.provinces[(pid - 1) as usize];
            let country_idx = prov
                .owner_tag
                .as_deref()
                .and_then(|t| country_indices.get(t).copied())
                .unwrap_or(0);
            let land_byte = if prov.kind == ProvinceKind::Land {
                255
            } else {
                0
            };
            id_tex_bytes[out_off] = (pid & 0xFF) as u8;
            id_tex_bytes[out_off + 1] = ((pid >> 8) & 0xFF) as u8;
            id_tex_bytes[out_off + 2] = country_idx;
            id_tex_bytes[out_off + 3] = land_byte;
        }
    }

    let mut id_image = Image::new(
        Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        id_tex_bytes,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    id_image.sampler = ImageSampler::nearest();
    let id_handle = images.add(id_image);

    // Initialize deterministic graph + economy + military + Stage 5/6/8 systems in the headless simulation.
    sim.0.initialize_world(&data, &econ_cfg.0, &mil_cfg.0);
    sim.0
        .initialize_stage5(&data, &dip_cfg.0, &ev_cfg.0, &tech_cfg.0);
    sim.0.initialize_ai(&ai_cfg.0);
    sim.0.initialize_command(&data, &gen_cfg.0);

    let lut_width = 256u32;
    let lut_height = 64u32;
    let lut_bytes = build_lut_bytes(
        &data,
        sim.0.economy(),
        sim.0.military(),
        sim.0.diplomacy(),
        lut_width,
        lut_height,
        MapMode::Political,
        None,
    );
    let mut lut_image = Image::new(
        Extent3d {
            width: lut_width,
            height: lut_height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        lut_bytes,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
    );
    lut_image.sampler = ImageSampler::nearest();
    let lut_handle = images.add(lut_image);

    let uniforms = MapUniforms {
        map_size: Vec2::new(w as f32, h as f32),
        hovered_id: 0,
        selected_id: 0,
        camera_scale: 1.0,
        map_mode: 0,
        _pad1: 0,
        _pad2: 0,
    };
    let material_handle = materials.add(WorldMapMaterial {
        uniforms,
        id_tex: id_handle,
        lut_tex: lut_handle.clone(),
    });

    let world_h = 2048.0 * (h as f32 / w as f32);
    // Span 3 copies horizontally (-1.5W .. +1.5W) with UV 0..3 for seamless Pacific wraparound.
    let quad = Rectangle::new(2048.0 * 3.0, world_h);
    let mut mesh = Mesh::from(quad);
    if let Some(bevy::mesh::VertexAttributeValues::Float32x2(uvs)) =
        mesh.attribute_mut(Mesh::ATTRIBUTE_UV_0)
    {
        for uv in uvs.iter_mut() {
            uv[0] *= 3.0;
        }
    }
    let mesh_handle = meshes.add(mesh);

    commands.spawn((
        Mesh2d(mesh_handle),
        MeshMaterial2d(material_handle.clone()),
        Transform::from_xyz(0.0, 0.0, 0.0),
    ));

    // Frame Europe initially at a comfortable zoom.
    if let Ok((mut proj, mut tf)) = camera_q.single_mut() {
        tf.translation.x = 2048.0 * (15.0 / 360.0);
        tf.translation.y = world_h * 0.20;
        if let Projection::Orthographic(ortho) = proj.as_mut() {
            ortho.scale = 0.55;
        }
    }

    tracing::info!(
        width = w,
        height = h,
        countries = data.countries.len(),
        land = data.land_count(),
        sea = data.sea_count(),
        divisions = sim.0.military().divisions.len(),
        "world map initialized"
    );

    let country_labels = compute_country_labels(&data);
    let rev = sim.0.military().control_revision;
    commands.insert_resource(MapState {
        data,
        width: w,
        height: h,
        id_grid,
        country_labels,
        lut_handle,
        material_handle,
        mode: MapMode::Political,
        hovered: None,
        selected: None,
        dirty_lut: false,
        last_econ_day: 0,
        last_control_rev: rev,
        right_press_pos: None,
        drag_box_start: None,
        drag_box_current: None,
    });
    commands.remove_resource::<PendingMapAssets>();
}

/// Handles WASD/arrow panning, middle/right-drag panning, and mouse-wheel zoom.
#[allow(clippy::too_many_arguments)]
pub fn map_camera_system(
    time: Res<Time>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    mut motion_events: MessageReader<MouseMotion>,
    mut wheel_events: MessageReader<MouseWheel>,
    mut contexts: EguiContexts,
    map_state: Option<Res<MapState>>,
    mut camera_q: Query<(&mut Transform, &mut Projection), With<Camera2d>>,
) {
    let Some(map_state) = map_state else {
        return;
    };
    let Ok((mut tf, mut proj)) = camera_q.single_mut() else {
        return;
    };
    let Projection::Orthographic(ortho) = proj.as_mut() else {
        return;
    };

    let egui_wants_pointer = contexts
        .ctx_mut()
        .map(|c| c.egui_wants_pointer_input())
        .unwrap_or(false);
    let egui_wants_kb = contexts
        .ctx_mut()
        .map(|c| c.egui_wants_keyboard_input())
        .unwrap_or(false);

    if !egui_wants_pointer {
        for ev in wheel_events.read() {
            let factor = (1.0 - ev.y * 0.12).clamp(0.75, 1.3);
            ortho.scale = (ortho.scale * factor).clamp(0.08, 2.2);
        }
    } else {
        wheel_events.clear();
    }

    let size = map_state.world_size();
    let pan_speed = 650.0 * ortho.scale * time.delta_secs();
    if !egui_wants_kb {
        if keys.pressed(KeyCode::KeyA) || keys.pressed(KeyCode::ArrowLeft) {
            tf.translation.x -= pan_speed;
        }
        if keys.pressed(KeyCode::KeyD) || keys.pressed(KeyCode::ArrowRight) {
            tf.translation.x += pan_speed;
        }
        if keys.pressed(KeyCode::KeyW) || keys.pressed(KeyCode::ArrowUp) {
            tf.translation.y += pan_speed;
        }
        if keys.pressed(KeyCode::KeyS) || keys.pressed(KeyCode::ArrowDown) {
            tf.translation.y -= pan_speed;
        }
    }

    if !egui_wants_pointer
        && (mouse_buttons.pressed(MouseButton::Middle) || mouse_buttons.pressed(MouseButton::Right))
    {
        for ev in motion_events.read() {
            tf.translation.x -= ev.delta.x * ortho.scale;
            tf.translation.y += ev.delta.y * ortho.scale;
        }
    } else {
        motion_events.clear();
    }

    // Wrap X smoothly inside [-W/2, W/2) and clamp Y inside map bounds.
    while tf.translation.x >= size.x * 0.5 {
        tf.translation.x -= size.x;
    }
    while tf.translation.x < -size.x * 0.5 {
        tf.translation.x += size.x;
    }
    tf.translation.y = tf.translation.y.clamp(-size.y * 0.48, size.y * 0.48);
}

/// Switches map modes via number keys `1`..=`5` (ignored when Ctrl/Alt is held for army groups).
pub fn map_mode_hotkeys_system(
    keys: Res<ButtonInput<KeyCode>>,
    screen: Res<AppScreen>,
    mut contexts: EguiContexts,
    map_state: Option<ResMut<MapState>>,
) {
    if *screen != AppScreen::Playing {
        return;
    }
    let Some(mut state) = map_state else {
        return;
    };
    if keys.pressed(KeyCode::ControlLeft)
        || keys.pressed(KeyCode::ControlRight)
        || keys.pressed(KeyCode::AltLeft)
        || keys.pressed(KeyCode::AltRight)
    {
        return;
    }
    if contexts
        .ctx_mut()
        .map(|c| c.egui_wants_keyboard_input())
        .unwrap_or(false)
    {
        return;
    }
    if keys.just_pressed(KeyCode::Digit1) {
        state.set_mode(MapMode::Political);
    } else if keys.just_pressed(KeyCode::Digit2) {
        state.set_mode(MapMode::Terrain);
    } else if keys.just_pressed(KeyCode::Digit3) {
        state.set_mode(MapMode::Resources);
    } else if keys.just_pressed(KeyCode::Digit4) {
        state.set_mode(MapMode::Supply);
    } else if keys.just_pressed(KeyCode::Digit5) {
        state.set_mode(MapMode::Diplomacy);
    }
}

/// Updates hovered/selected province IDs, handles CountrySelect & frontline pick clicks,
/// LKM drag-box unit selection, PKM march orders, and syncs LUT + shader uniforms.
#[allow(clippy::too_many_arguments)]
pub fn map_pick_and_sync_system(
    windows: Query<&Window>,
    camera_q: Query<(&Camera, &GlobalTransform, &Projection), With<Camera2d>>,
    screen: Res<AppScreen>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    mut contexts: EguiContexts,
    map_state: Option<ResMut<MapState>>,
    mut sim: ResMut<SimResource>,
    loc: Res<crate::loc::LocResource>,
    mut ui_state: ResMut<UiState>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<WorldMapMaterial>>,
) {
    let Some(mut state) = map_state else {
        return;
    };
    let Ok((camera, cam_tf, proj)) = camera_q.single() else {
        return;
    };
    let egui_wants_pointer = contexts
        .ctx_mut()
        .map(|c| c.egui_wants_pointer_input())
        .unwrap_or(false);

    // Prune any selected divisions or armies that no longer exist.
    {
        let mil = sim.0.military();
        ui_state
            .selected_divs
            .retain(|id| mil.divisions.contains_key(id));
    }
    if let Some(aid) = ui_state.selected_army_id
        && !sim.0.command().armies.contains_key(&aid)
    {
        ui_state.selected_army_id = None;
    }

    if *screen == AppScreen::MainMenu {
        state.drag_box_start = None;
        state.drag_box_current = None;
        state.hovered = None;
    } else if !egui_wants_pointer
        && let Ok(window) = windows.single()
        && let Some(cursor_pos) = window.cursor_position()
        && let Ok(world_pos) = camera.viewport_to_world_2d(cam_tf, cursor_pos)
    {
        let hit = state.pick_world(world_pos);
        state.hovered = hit;

        if *screen == AppScreen::CountrySelect {
            state.drag_box_start = None;
            state.drag_box_current = None;
            if mouse_buttons.just_pressed(MouseButton::Left)
                && let Some(pid) = hit
                && let Some(prov) = state.data.provinces.get((pid - 1) as usize)
                && let Some(tag) = prov.owner_tag.clone()
            {
                ui_state.country_select_tag = tag;
                state.selected = Some(pid);
                state.dirty_lut = true;
            }
        } else {
            // Active gameplay (`AppScreen::Playing`).
            match ui_state.order_mode {
                MapOrderMode::PickFrontline(army_id) => {
                    state.drag_box_start = None;
                    state.drag_box_current = None;
                    if mouse_buttons.just_pressed(MouseButton::Left)
                        && let Some(pid) = hit
                    {
                        let ctrl = sim.0.military().controllers.get(&pid).cloned().or_else(|| {
                            state
                                .data
                                .provinces
                                .get((pid - 1) as usize)
                                .and_then(|p| p.owner_tag.clone())
                        });
                        if let Some(enemy_tag) = ctrl
                            && enemy_tag != ui_state.player_tag
                        {
                            let cnt = sim.0.set_army_frontline(army_id, Some(enemy_tag.clone()));
                            ui_state.last_status = Some(format!(
                                "{}: {enemy_tag} ({cnt})",
                                loc.0.t("army-front-set")
                            ));
                        } else {
                            sim.0.set_army_frontline(army_id, None);
                        }
                        ui_state.order_mode = MapOrderMode::Normal;
                    }
                }
                MapOrderMode::PickGoal(army_id) => {
                    state.drag_box_start = None;
                    state.drag_box_current = None;
                    if mouse_buttons.just_pressed(MouseButton::Left)
                        && let Some(pid) = hit
                        && let Some(prov) = state.data.provinces.get((pid - 1) as usize)
                        && prov.kind == ProvinceKind::Land
                    {
                        sim.0.command_mut().set_offensive_goal(army_id, Some(pid));
                        ui_state.last_status =
                            Some(format!("{}: {}", loc.0.t("army-goal-set"), prov.name));
                        ui_state.order_mode = MapOrderMode::Normal;
                    }
                }
                MapOrderMode::Normal => {
                    if mouse_buttons.just_pressed(MouseButton::Left) {
                        state.drag_box_start = Some(cursor_pos);
                        state.drag_box_current = Some(cursor_pos);
                    }
                    if mouse_buttons.pressed(MouseButton::Left) && state.drag_box_start.is_some() {
                        state.drag_box_current = Some(cursor_pos);
                    }
                    if mouse_buttons.just_released(MouseButton::Left)
                        && let Some(start_pos) = state.drag_box_start.take()
                    {
                        state.drag_box_current = None;
                        let shift =
                            keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);
                        if start_pos.distance(cursor_pos) > 8.0 {
                            let min_x = start_pos.x.min(cursor_pos.x);
                            let max_x = start_pos.x.max(cursor_pos.x);
                            let min_y = start_pos.y.min(cursor_pos.y);
                            let max_y = start_pos.y.max(cursor_pos.y);
                            let ref_x = cam_tf.translation().x;
                            let mut boxed_ids = Vec::new();
                            for div in sim.0.military().divisions.values() {
                                if div.owner_tag != ui_state.player_tag {
                                    continue;
                                }
                                let Some(prov) =
                                    state.data.provinces.get((div.province_id - 1) as usize)
                                else {
                                    continue;
                                };
                                let world = state.centroid_to_world(prov.centroid, ref_x);
                                if let Ok(vp) = camera.world_to_viewport(cam_tf, world.extend(0.0))
                                    && vp.x >= min_x
                                    && vp.x <= max_x
                                    && vp.y >= min_y
                                    && vp.y <= max_y
                                {
                                    boxed_ids.push(div.id);
                                }
                            }
                            if shift {
                                for id in boxed_ids {
                                    if !ui_state.selected_divs.contains(&id) {
                                        ui_state.selected_divs.push(id);
                                    }
                                }
                            } else {
                                ui_state.selected_divs = boxed_ids;
                            }
                            ui_state.selected_army_id =
                                ui_state.selected_divs.first().and_then(|id| {
                                    sim.0.command().army_for_division(*id).map(|a| a.id)
                                });
                        } else {
                            state.selected = hit;
                            if let Some(pid) = hit {
                                let friendly_ids: Vec<u64> = sim
                                    .0
                                    .military()
                                    .divisions_in_province(pid)
                                    .into_iter()
                                    .filter(|d| d.owner_tag == ui_state.player_tag)
                                    .map(|d| d.id)
                                    .collect();
                                if shift {
                                    for id in friendly_ids {
                                        if !ui_state.selected_divs.contains(&id) {
                                            ui_state.selected_divs.push(id);
                                        }
                                    }
                                } else {
                                    ui_state.selected_divs = friendly_ids;
                                }
                                ui_state.selected_army_id =
                                    ui_state.selected_divs.first().and_then(|id| {
                                        sim.0.command().army_for_division(*id).map(|a| a.id)
                                    });
                            } else if !shift {
                                ui_state.selected_divs.clear();
                                ui_state.selected_army_id = None;
                            }
                            if state.mode == MapMode::Diplomacy {
                                state.dirty_lut = true;
                            }
                        }
                    }
                }
            }

            if mouse_buttons.just_pressed(MouseButton::Right) {
                state.right_press_pos = Some(cursor_pos);
            }
            if mouse_buttons.just_released(MouseButton::Right)
                && let Some(press_pos) = state.right_press_pos.take()
                && press_pos.distance(cursor_pos) < 6.0
            {
                if ui_state.order_mode != MapOrderMode::Normal {
                    ui_state.order_mode = MapOrderMode::Normal;
                } else if !ui_state.selected_divs.is_empty()
                    && let Some(dest_pid) = hit
                {
                    let count = sim.0.order_move(&ui_state.selected_divs, dest_pid);
                    let pname = state
                        .data
                        .provinces
                        .get((dest_pid - 1) as usize)
                        .map(|p| p.name.as_str())
                        .unwrap_or("?");
                    if count > 0 {
                        ui_state.last_status = Some(format!("-> {pname} ({count})"));
                    } else {
                        ui_state.last_status =
                            Some(format!("{}: {pname}", loc.0.t("status-move-blocked")));
                    }
                }
            }
        }
    } else {
        state.hovered = None;
        if !mouse_buttons.pressed(MouseButton::Right) {
            state.right_press_pos = None;
        }
        if !mouse_buttons.pressed(MouseButton::Left) {
            state.drag_box_start = None;
            state.drag_box_current = None;
        }
    }

    let econ_day = sim.0.economy().days_simulated;
    let control_rev = sim.0.military().control_revision;
    if control_rev != state.last_control_rev {
        state.dirty_lut = true;
    }
    if econ_day != state.last_econ_day && state.mode == MapMode::Resources {
        state.dirty_lut = true;
    }

    if state.dirty_lut {
        let selected_ctrl = state.selected.and_then(|id| {
            sim.0
                .military()
                .controllers
                .get(&id)
                .map(String::as_str)
                .or_else(|| {
                    state
                        .data
                        .provinces
                        .get((id - 1) as usize)
                        .and_then(|p| p.owner_tag.as_deref())
                })
        });
        let bytes = build_lut_bytes(
            &state.data,
            sim.0.economy(),
            sim.0.military(),
            sim.0.diplomacy(),
            256,
            64,
            state.mode,
            selected_ctrl,
        );
        if let Some(mut lut) = images.get_mut(&state.lut_handle) {
            lut.data = Some(bytes);
        }
        state.dirty_lut = false;
        state.last_econ_day = econ_day;
        state.last_control_rev = control_rev;
    }

    let scale = match proj {
        Projection::Orthographic(o) => o.scale,
        _ => 1.0,
    };
    if let Some(mut mat) = materials.get_mut(&state.material_handle) {
        mat.uniforms.hovered_id = state.hovered.unwrap_or(0);
        mat.uniforms.selected_id = state.selected.unwrap_or(0);
        mat.uniforms.camera_scale = scale;
        mat.uniforms.map_mode = state.mode as u32;
    }
}

/// Curated muted 1936 atlas palette matching the Nano Banana war-room map concept.
fn vintage_country_rgb(tag: &str, raw: [u8; 3]) -> [u8; 3] {
    match tag {
        "GER" => [108, 110, 108],
        "ENG" => [184, 128, 124],
        "FRA" => [112, 138, 168],
        "SOV" => [152, 86, 82],
        "ITA" => [122, 146, 112],
        "USA" => [106, 134, 168],
        "JAP" => [198, 158, 142],
        "POL" => [204, 182, 148],
        "CHI" => [198, 174, 112],
        "MAN" => [188, 142, 92],
        "MEN" => [138, 160, 136],
        "SIK" => [118, 146, 122],
        "XSM" => [108, 136, 158],
        "SHX" => [146, 124, 144],
        "PRC" => [168, 76, 68],
        "YUN" => [118, 144, 108],
        "GXC" => [104, 156, 146],
        "SPR" => [198, 174, 104],
        "AUS" => [168, 164, 152],
        "CZE" => [132, 142, 134],
        "BEL" => [196, 170, 122],
        "HOL" => [194, 142, 98],
        "DEN" => [176, 132, 118],
        "SWE" => [138, 154, 174],
        "NOR" => [156, 146, 138],
        "FIN" => [178, 186, 192],
        "SWI" => [184, 118, 112],
        "HUN" => [176, 142, 118],
        "ROM" => [196, 176, 114],
        "YUG" => [136, 148, 164],
        "BUL" => [142, 156, 120],
        "GRE" => [136, 160, 182],
        "TUR" => [166, 168, 134],
        "IRE" => [134, 158, 124],
        _ => {
            // Desaturate and gently warm arbitrary tags into vintage atlas tones.
            let r = f32::from(raw[0]);
            let g = f32::from(raw[1]);
            let b = f32::from(raw[2]);
            let lum = 0.299 * r + 0.587 * g + 0.114 * b;
            [
                (lum * 0.30 + r * 0.64 + 12.0).clamp(0.0, 255.0) as u8,
                (lum * 0.30 + g * 0.64 + 10.0).clamp(0.0, 255.0) as u8,
                (lum * 0.30 + b * 0.64 + 6.0).clamp(0.0, 255.0) as u8,
            ]
        }
    }
}

/// Computes label anchors inside each country's contiguous capital homeland cluster so
/// colonial empires label Great Britain / France / Italy instead of mid-ocean centroids.
fn compute_country_labels(data: &WorldMapData) -> Vec<CountryLabel> {
    use std::collections::{HashSet, VecDeque};

    let mut labels = Vec::with_capacity(data.countries.len());
    for c in &data.countries {
        let owned: Vec<usize> = data
            .provinces
            .iter()
            .enumerate()
            .filter(|(_, p)| p.kind == ProvinceKind::Land && p.owner_tag.as_deref() == Some(&c.tag))
            .map(|(i, _)| i)
            .collect();
        if owned.is_empty() {
            continue;
        }

        // BFS from the country's capital province (or largest owned province) within the same country.
        let seed_pid = c.capital_province.unwrap_or(data.provinces[owned[0]].id);
        let mut cluster: Vec<usize> = Vec::new();
        let mut visited: HashSet<u32> = HashSet::new();
        let mut q: VecDeque<u32> = VecDeque::new();
        if let Some(p) = data.provinces.get(seed_pid.saturating_sub(1) as usize)
            && p.owner_tag.as_deref() == Some(&c.tag)
        {
            visited.insert(p.id);
            q.push_back(p.id);
        }
        while let Some(pid) = q.pop_front() {
            let idx = (pid - 1) as usize;
            let Some(p) = data.provinces.get(idx) else {
                continue;
            };
            cluster.push(idx);
            for &nb in &p.neighbors {
                if !visited.contains(&nb)
                    && let Some(np) = data.provinces.get(nb.saturating_sub(1) as usize)
                    && np.kind == ProvinceKind::Land
                    && np.owner_tag.as_deref() == Some(&c.tag)
                {
                    visited.insert(nb);
                    q.push_back(nb);
                }
            }
        }
        let active = if cluster.len() >= 2 { &cluster } else { &owned };

        // Pick a homeland center weighted by pixel area and measure bounding span for font sizing.
        let mut sum_x = 0.0f64;
        let mut sum_y = 0.0f64;
        let mut total_w = 0.0f64;
        let mut min_x = f32::MAX;
        let mut max_x = f32::MIN;
        let mut min_y = f32::MAX;
        let mut max_y = f32::MIN;
        let ref_x = data.provinces[active[0]].centroid[0] as f64;
        let mw = data.map_width as f64;

        for &idx in active {
            let p = &data.provinces[idx];
            let mut px = p.centroid[0] as f64;
            if px - ref_x > mw * 0.5 {
                px -= mw;
            } else if px - ref_x < -mw * 0.5 {
                px += mw;
            }
            let py = p.centroid[1] as f64;
            let wt = f64::from(p.pixel_count.max(1));
            sum_x += px * wt;
            sum_y += py * wt;
            total_w += wt;
            min_x = min_x.min(px as f32);
            max_x = max_x.max(px as f32);
            min_y = min_y.min(py as f32);
            max_y = max_y.max(py as f32);
        }
        if total_w <= 0.0 {
            continue;
        }
        let avg_x = (sum_x / total_w).rem_euclid(mw) as u32;
        let avg_y = (sum_y / total_w).clamp(0.0, (data.map_height - 1) as f64) as u32;
        let span_px = (max_x - min_x).min((max_y - min_y) * 2.2).max(16.0);

        labels.push(CountryLabel {
            name: c.name.to_uppercase(),
            centroid: [avg_x, avg_y],
            span_px,
        });
    }
    labels
}

#[allow(clippy::too_many_arguments)]
fn build_lut_bytes(
    data: &WorldMapData,
    econ: &EconomyState,
    mil: &MilitaryState,
    dip: &DiplomacyState,
    lut_width: u32,
    lut_height: u32,
    mode: MapMode,
    selected_owner: Option<&str>,
) -> Vec<u8> {
    let lut_slots = (lut_width as usize) * (lut_height as usize);
    let mut bytes = vec![0u8; lut_slots * 4];
    let mut country_colors: HashMap<&str, [u8; 3]> = HashMap::with_capacity(data.countries.len());
    let mut country_indices: HashMap<&str, u8> = HashMap::with_capacity(data.countries.len());
    for (i, c) in data.countries.iter().enumerate() {
        country_colors.insert(c.tag.as_str(), vintage_country_rgb(&c.tag, c.color));
        country_indices.insert(c.tag.as_str(), (i + 1).min(255) as u8);
    }

    for prov in &data.provinces {
        if (prov.id as usize) >= lut_slots {
            continue;
        }
        let controller_tag = mil
            .controllers
            .get(&prov.id)
            .map(String::as_str)
            .or(prov.owner_tag.as_deref());
        let occupied =
            prov.kind == ProvinceKind::Land && controller_tag != prov.owner_tag.as_deref();
        let ctrl_idx = if prov.kind == ProvinceKind::Land {
            controller_tag
                .and_then(|t| country_indices.get(t).copied())
                .unwrap_or(0)
        } else {
            0
        };

        let rgb = match prov.kind {
            ProvinceKind::Sea => [58, 76, 92],
            ProvinceKind::Land => match mode {
                MapMode::Political => {
                    let base = controller_tag
                        .and_then(|t| country_colors.get(t).copied())
                        .unwrap_or([148, 144, 134]);
                    if occupied {
                        // Subtle warm parchment tint so occupied territory stands out cleanly.
                        [
                            base[0].saturating_add(24),
                            base[1].saturating_add(14),
                            base[2].saturating_sub(14),
                        ]
                    } else if prov.is_capital {
                        [
                            base[0].saturating_add(22),
                            base[1].saturating_add(19),
                            base[2].saturating_add(14),
                        ]
                    } else {
                        base
                    }
                }
                MapMode::Terrain => {
                    let raw = prov.terrain.display_rgb();
                    [
                        ((u16::from(raw[0]) * 4 + 138) / 5) as u8,
                        ((u16::from(raw[1]) * 4 + 136) / 5) as u8,
                        ((u16::from(raw[2]) * 4 + 124) / 5) as u8,
                    ]
                }
                MapMode::Resources => {
                    if let Some(pe) = econ.provinces.get(&prov.id) {
                        if pe.base_ic >= 2 {
                            [198, 102, 72] // Major IC hub (copper-terracotta)
                        } else if pe.deposits.oil > SimFixed::ZERO {
                            [196, 166, 78] // Oil (ochre)
                        } else if pe.deposits.rares > SimFixed::ZERO {
                            [92, 158, 126] // Rare materials (jade)
                        } else if pe.deposits.metal > SimFixed::ZERO {
                            [106, 138, 174] // Metal (steel blue)
                        } else if pe.deposits.energy > SimFixed::ZERO {
                            [166, 138, 96] // Energy/coal (bronze)
                        } else if pe.base_ic > 0 {
                            [178, 118, 92] // Light IC
                        } else {
                            [106, 110, 106]
                        }
                    } else {
                        [106, 110, 106]
                    }
                }
                MapMode::Supply => {
                    if mil.supplied_provinces.contains(&prov.id) {
                        if prov.is_capital {
                            [82, 168, 112]
                        } else {
                            [114, 158, 104]
                        }
                    } else {
                        [178, 86, 76]
                    }
                }
                MapMode::Diplomacy => {
                    if let Some(sel) = selected_owner
                        && let Some(ctrl) = controller_tag
                    {
                        if ctrl == sel {
                            [96, 158, 112] // Selected country
                        } else if mil.are_at_war(sel, ctrl) {
                            [176, 78, 72] // At war
                        } else if dip.is_ally(sel, ctrl) {
                            [98, 146, 188] // Same faction / ally
                        } else if dip.has_access(ctrl, sel) {
                            [112, 168, 158] // Military access granted
                        } else if let Some(fid) = dip.country_faction(ctrl)
                            && let Some(f) = dip.factions.get(fid)
                        {
                            vintage_country_rgb(ctrl, f.color)
                        } else {
                            [134, 134, 130]
                        }
                    } else if let Some(ctrl) = controller_tag
                        && let Some(fid) = dip.country_faction(ctrl)
                        && let Some(f) = dip.factions.get(fid)
                    {
                        vintage_country_rgb(ctrl, f.color)
                    } else {
                        [134, 134, 130]
                    }
                }
            },
        };

        let off = (prov.id as usize) * 4;
        bytes[off] = rgb[0];
        bytes[off + 1] = rgb[1];
        bytes[off + 2] = rgb[2];
        // Alpha stores the dynamic controller index (0 for sea) so shader borders follow frontlines.
        bytes[off + 3] = ctrl_idx;
    }
    bytes
}
