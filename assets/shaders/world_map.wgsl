struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) world_position: vec4<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(5) @interpolate(flat) instance_index: u32,
};

struct MapUniforms {
    map_size: vec2<f32>,
    hovered_id: u32,
    selected_id: u32,
    camera_scale: f32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

@group(2) @binding(0) var<uniform> uniforms: MapUniforms;
@group(2) @binding(1) var id_tex: texture_2d<f32>;
@group(2) @binding(2) var lut_tex: texture_2d<f32>;

fn decode_pixel(px: i32, py: i32, w: i32, h: i32) -> vec4<u32> {
    let wx = ((px % w) + w) % w;
    let wy = clamp(py, 0, h - 1);
    let raw = textureLoad(id_tex, vec2<i32>(wx, wy), 0);
    let r = u32(round(raw.r * 255.0));
    let g = u32(round(raw.g * 255.0));
    let b = u32(round(raw.b * 255.0));
    let a = u32(round(raw.a * 255.0));
    let prov_id = r | (g << 8u);
    return vec4<u32>(prov_id, b, a, 0u);
}

fn lut_country(prov_id: u32) -> u32 {
    if (prov_id == 0u) {
        return 0u;
    }
    let coord = vec2<i32>(i32(prov_id & 255u), i32(prov_id >> 8u));
    return u32(round(textureLoad(lut_tex, coord, 0).a * 255.0));
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let w = i32(uniforms.map_size.x);
    let h = i32(uniforms.map_size.y);

    // Wrap horizontally so panning across the Pacific antimeridian is seamless.
    let u = fract(in.uv.x);
    let v = clamp(in.uv.y, 0.0, 0.99999);
    let px = i32(floor(u * uniforms.map_size.x));
    let py = i32(floor(v * uniforms.map_size.y));

    let cur = decode_pixel(px, py, w, h);
    let prov_id = cur.x;
    let is_land = cur.z > 127u;

    if (prov_id == 0u) {
        return vec4<f32>(0.015, 0.045, 0.095, 1.0);
    }

    let lut_coord = vec2<i32>(i32(prov_id & 255u), i32(prov_id >> 8u));
    let lut_sample = textureLoad(lut_tex, lut_coord, 0);
    var color = lut_sample.rgb;
    let country_id = u32(round(lut_sample.a * 255.0));

    // Slight highlight for hovered and selected provinces.
    if (prov_id == uniforms.selected_id) {
        color = mix(color, vec3<f32>(0.98, 0.86, 0.42), 0.38);
    } else if (prov_id == uniforms.hovered_id) {
        color = mix(color, vec3<f32>(1.0, 0.96, 0.82), 0.18);
    }

    // Scale border sample step slightly with zoom so borders remain crisp zoomed out.
    let step = clamp(i32(round(uniforms.camera_scale * 0.45)), 1, 3);
    let n_l = decode_pixel(px - step, py, w, h);
    let n_r = decode_pixel(px + step, py, w, h);
    let n_u = decode_pixel(px, py - step, w, h);
    let n_d = decode_pixel(px, py + step, w, h);

    var coast_edge = false;
    var country_edge = false;
    var prov_edge = false;

    for (var i = 0; i < 4; i++) {
        var nb = n_l;
        if (i == 1) { nb = n_r; }
        if (i == 2) { nb = n_u; }
        if (i == 3) { nb = n_d; }

        let nb_land = nb.z > 127u;
        if (nb_land != is_land) {
            coast_edge = true;
        } else if (nb.x != prov_id) {
            if (lut_country(nb.x) != country_id) {
                country_edge = true;
            } else {
                prov_edge = true;
            }
        }
    }

    if (coast_edge) {
        color = vec3<f32>(0.015, 0.025, 0.045);
    } else if (country_edge) {
        color = vec3<f32>(0.025, 0.022, 0.020);
    } else if (prov_edge) {
        if (is_land) {
            color = color * 0.68;
        } else {
            color = mix(color, vec3<f32>(0.18, 0.30, 0.46), 0.30);
        }
    }

    // Highlight selected province rim softly.
    if (prov_id == uniforms.selected_id && (coast_edge || country_edge || prov_edge)) {
        color = vec3<f32>(1.0, 0.85, 0.25);
    }

    return vec4<f32>(color, 1.0);
}
