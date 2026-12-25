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
use hoc_data::map::{ProvinceKind, TerrainType, WorldMapData, pack_rgb};
use hoc_sim::{EconomyState, SimFixed};
use serde::Deserialize;

use crate::{EconConfigFallback, SimResource};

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
    pub _pad0: u32,
    pub _pad1: u32,
    pub _pad2: u32,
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
    pub lut_handle: Handle<Image>,
    pub material_handle: Handle<WorldMapMaterial>,
    pub mode: MapMode,
    pub hovered: Option<u32>,
    pub selected: Option<u32>,
    pub dirty_lut: bool,
    pub last_econ_day: u64,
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

    // Initialize deterministic graph + economy in the headless simulation.
    sim.0.initialize_world(&data, &econ_cfg.0);

    let lut_width = 256u32;
    let lut_height = 64u32;
    let lut_bytes = build_lut_bytes(
        &data,
        sim.0.economy(),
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
        _pad0: 0,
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
        "world map initialized"
    );

    commands.insert_resource(MapState {
        data,
        width: w,
        height: h,
        id_grid,
        lut_handle,
        material_handle,
        mode: MapMode::Political,
        hovered: None,
        selected: None,
        dirty_lut: false,
        last_econ_day: 0,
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

/// Switches map modes via number keys `1`..=`5`.
pub fn map_mode_hotkeys_system(
    keys: Res<ButtonInput<KeyCode>>,
    mut contexts: EguiContexts,
    map_state: Option<ResMut<MapState>>,
) {
    let Some(mut state) = map_state else {
        return;
    };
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

/// Updates hovered/selected province IDs from the cursor and syncs LUT + shader uniforms.
#[allow(clippy::too_many_arguments)]
pub fn map_pick_and_sync_system(
    windows: Query<&Window>,
    camera_q: Query<(&Camera, &GlobalTransform, &Projection), With<Camera2d>>,
    mouse_buttons: Res<ButtonInput<MouseButton>>,
    mut contexts: EguiContexts,
    map_state: Option<ResMut<MapState>>,
    sim: Res<SimResource>,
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

    if !egui_wants_pointer
        && let Ok(window) = windows.single()
        && let Some(cursor_pos) = window.cursor_position()
        && let Ok(world_pos) = camera.viewport_to_world_2d(cam_tf, cursor_pos)
    {
        let hit = state.pick_world(world_pos);
        state.hovered = hit;
        if mouse_buttons.just_pressed(MouseButton::Left) {
            state.selected = hit;
            if state.mode == MapMode::Diplomacy {
                state.dirty_lut = true;
            }
        }
    } else {
        state.hovered = None;
    }

    let econ_day = sim.0.economy().days_simulated;
    if econ_day != state.last_econ_day && matches!(state.mode, MapMode::Resources | MapMode::Supply)
    {
        state.dirty_lut = true;
        state.last_econ_day = econ_day;
    }

    if state.dirty_lut {
        let selected_owner = state
            .selected
            .and_then(|id| state.data.provinces.get((id - 1) as usize))
            .and_then(|p| p.owner_tag.as_deref());
        let bytes = build_lut_bytes(
            &state.data,
            sim.0.economy(),
            256,
            64,
            state.mode,
            selected_owner,
        );
        if let Some(mut lut) = images.get_mut(&state.lut_handle) {
            lut.data = Some(bytes);
        }
        state.dirty_lut = false;
        state.last_econ_day = econ_day;
    }

    let scale = match proj {
        Projection::Orthographic(o) => o.scale,
        _ => 1.0,
    };
    if let Some(mut mat) = materials.get_mut(&state.material_handle) {
        mat.uniforms.hovered_id = state.hovered.unwrap_or(0);
        mat.uniforms.selected_id = state.selected.unwrap_or(0);
        mat.uniforms.camera_scale = scale;
    }
}

fn build_lut_bytes(
    data: &WorldMapData,
    econ: &EconomyState,
    lut_width: u32,
    lut_height: u32,
    mode: MapMode,
    selected_owner: Option<&str>,
) -> Vec<u8> {
    let lut_slots = (lut_width as usize) * (lut_height as usize);
    let mut bytes = vec![0u8; lut_slots * 4];
    let mut country_colors: HashMap<&str, [u8; 3]> = HashMap::with_capacity(data.countries.len());
    for c in &data.countries {
        country_colors.insert(c.tag.as_str(), c.color);
    }

    for prov in &data.provinces {
        if (prov.id as usize) >= lut_slots {
            continue;
        }
        let rgb = match prov.kind {
            ProvinceKind::Sea => match mode {
                MapMode::Terrain => [26, 62, 102],
                MapMode::Resources => [30, 56, 86],
                MapMode::Supply => [32, 68, 104],
                MapMode::Diplomacy => [42, 66, 94],
                MapMode::Political => [36, 74, 118],
            },
            ProvinceKind::Land => match mode {
                MapMode::Political => {
                    let base = prov
                        .owner_tag
                        .as_deref()
                        .and_then(|t| country_colors.get(t).copied())
                        .unwrap_or([138, 138, 138]);
                    if prov.is_capital {
                        [
                            base[0].saturating_add(36),
                            base[1].saturating_add(32),
                            base[2].saturating_add(24),
                        ]
                    } else {
                        base
                    }
                }
                MapMode::Terrain => prov.terrain.display_rgb(),
                MapMode::Resources => {
                    if let Some(pe) = econ.provinces.get(&prov.id) {
                        if pe.base_ic >= 2 {
                            [224, 92, 56] // Major IC hub
                        } else if pe.deposits.oil > SimFixed::ZERO {
                            [214, 178, 42] // Oil
                        } else if pe.deposits.rares > SimFixed::ZERO {
                            [72, 182, 128] // Rare materials
                        } else if pe.deposits.metal > SimFixed::ZERO {
                            [96, 138, 192] // Metal
                        } else if pe.deposits.energy > SimFixed::ZERO {
                            [184, 148, 86] // Energy/coal
                        } else if pe.base_ic > 0 {
                            [198, 118, 92] // Light IC
                        } else {
                            [94, 100, 96]
                        }
                    } else {
                        [94, 100, 96]
                    }
                }
                MapMode::Supply => {
                    let ic = econ.provinces.get(&prov.id).map(|p| p.base_ic).unwrap_or(0);
                    if prov.is_capital || ic >= 2 {
                        [62, 198, 92]
                    } else if prov.is_coastal || ic > 0 || prov.victory_points > 0 {
                        [142, 186, 82]
                    } else if matches!(prov.terrain, TerrainType::Desert | TerrainType::Mountain) {
                        [178, 86, 62]
                    } else {
                        [196, 164, 72]
                    }
                }
                MapMode::Diplomacy => {
                    let owner = prov.owner_tag.as_deref();
                    if selected_owner.is_some() && owner == selected_owner {
                        [76, 178, 96]
                    } else if matches!(
                        owner,
                        Some("GER" | "SOV" | "ENG" | "FRA" | "ITA" | "USA" | "JAP")
                    ) {
                        [188, 156, 84]
                    } else {
                        [126, 128, 132]
                    }
                }
            },
        };

        let off = (prov.id as usize) * 4;
        bytes[off] = rgb[0];
        bytes[off + 1] = rgb[1];
        bytes[off + 2] = rgb[2];
        bytes[off + 3] = 255;
    }
    bytes
}
