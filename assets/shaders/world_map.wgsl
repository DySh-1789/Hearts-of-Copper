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
    // Active MapMode index: 0 Political, 1 Terrain, 2 Resources, 3 Supply, 4 Diplomacy.
    map_mode: u32,
    _pad1: u32,
    _pad2: u32,
};

@group(2) @binding(0) var<uniform> uniforms: MapUniforms;
@group(2) @binding(1) var id_tex: texture_2d<f32>;
@group(2) @binding(2) var lut_tex: texture_2d<f32>;

fn decode_pixel(px: i32, py: i32, w: i32, h: i32) -> vec3<u32> {
    let wx = ((px % w) + w) % w;
    let wy = clamp(py, 0, h - 1);
    let raw = textureLoad(id_tex, vec2<i32>(wx, wy), 0);
    let r = u32(round(raw.r * 255.0));
    let g = u32(round(raw.g * 255.0));
    let a = u32(round(raw.a * 255.0));
    let prov_id = r | (g << 8u);
    return vec3<u32>(prov_id, a, 0u);
}

fn lut_sample(prov_id: u32) -> vec4<f32> {
    if (prov_id == 0u) {
        return vec4<f32>(0.015, 0.045, 0.095, 0.0);
    }
    let coord = vec2<i32>(i32(prov_id & 255u), i32(prov_id >> 8u));
    return textureLoad(lut_tex, coord, 0);
}

fn lut_country(prov_id: u32) -> u32 {
    if (prov_id == 0u) {
        return 0u;
    }
    return u32(round(lut_sample(prov_id).a * 255.0));
}

// Fast deterministic hash & smooth value noise for subtle atlas paper grain and terrain variation.
fn hash21(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 += dot(p3, p3.yzx + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn atlas_fbm(uv: vec2<f32>) -> f32 {
    // Wrap X seamlessly across the antimeridian.
    let w = vec2<f32>(uv.x * 240.0, uv.y * 105.0);
    let n1 = value_noise(vec2<f32>(w.x % 240.0, w.y));
    let n2 = value_noise(vec2<f32>((w.x * 2.5) % 600.0, w.y * 2.5));
    let n3 = value_noise(vec2<f32>((w.x * 6.0) % 1440.0, w.y * 6.0));
    return n1 * 0.55 + n2 * 0.30 + n3 * 0.15;
}

fn oct_offset(i: i32, s_card: i32, s_diag: i32) -> vec2<i32> {
    switch i {
        case 0: { return vec2<i32>(-s_card, 0); }
        case 1: { return vec2<i32>(s_card, 0); }
        case 2: { return vec2<i32>(0, -s_card); }
        case 3: { return vec2<i32>(0, s_card); }
        case 4: { return vec2<i32>(-s_diag, -s_diag); }
        case 5: { return vec2<i32>(s_diag, -s_diag); }
        case 6: { return vec2<i32>(-s_diag, s_diag); }
        default: { return vec2<i32>(s_diag, s_diag); }
    }
}

fn oct_weight(i: i32) -> f32 {
    if (i < 4) {
        return 0.15;
    }
    return 0.10;
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let w = i32(uniforms.map_size.x);
    let h = i32(uniforms.map_size.y);

    // Wrap horizontally so panning across the Pacific antimeridian is seamless.
    let u = fract(in.uv.x);
    let v = clamp(in.uv.y, 0.0, 0.99999);
    let fx = u * uniforms.map_size.x;
    let fy = v * uniforms.map_size.y;
    let px = i32(floor(fx));
    let py = i32(floor(fy));

    let cur = decode_pixel(px, py, w, h);
    let prov_id = cur.x;
    let is_land = cur.y > 127u;

    if (prov_id == 0u) {
        return vec4<f32>(0.025, 0.055, 0.095, 1.0);
    }

    let center_lut = lut_sample(prov_id);
    var color = center_lut.rgb;
    let country_id = u32(round(center_lut.a * 255.0));

    // Gentle atlas paper grain & organic tonal variation across continents and seas.
    let fbm = atlas_fbm(vec2<f32>(u, v));
    let grain = hash21(vec2<f32>(floor(fx * 0.5), floor(fy * 0.5))) - 0.5;

    // Anti-aliased 8-direction border coverage so province, country, and coast edges stay smooth.
    let r_fine = clamp(uniforms.camera_scale * 0.72, 1.0, 2.5);
    let s1 = max(1, i32(round(r_fine)));
    let s1d = max(1, i32(round(r_fine * 0.72)));

    var coast_cov = 0.0;
    var country_cov = 0.0;
    var prov_cov = 0.0;

    // Blend neighbor province RGB subtly on anti-aliased edges for silky color transitions.
    var neighbor_rgb_sum = vec3<f32>(0.0);
    var neighbor_rgb_w = 0.0;

    for (var i = 0; i < 8; i++) {
        let off = oct_offset(i, s1, s1d);
        let nb = decode_pixel(px + off.x, py + off.y, w, h);
        let nb_land = nb.y > 127u;
        let wt = oct_weight(i);
        if (nb_land != is_land) {
            coast_cov += wt;
        } else if (nb.x != prov_id) {
            let nb_lut = lut_sample(nb.x);
            let nb_country = u32(round(nb_lut.a * 255.0));
            if (nb_country != country_id) {
                country_cov += wt;
                neighbor_rgb_sum += nb_lut.rgb * wt;
                neighbor_rgb_w += wt;
            } else {
                prov_cov += wt;
                neighbor_rgb_sum += nb_lut.rgb * (wt * 0.5);
                neighbor_rgb_w += wt * 0.5;
            }
        }
    }

    // Soft color anti-aliasing across province/country transitions (never blends land into ocean).
    if (neighbor_rgb_w > 0.0 && is_land) {
        let aa_amt = clamp(neighbor_rgb_w * 0.55, 0.0, 0.35);
        color = mix(color, neighbor_rgb_sum / neighbor_rgb_w, aa_amt);
    }

    // Wide ring sampling for HoI-style inner country halo & turquoise shallow coastal bathymetry.
    let r_halo = clamp(uniforms.camera_scale * 2.8, 2.5, 9.0);
    let r_shelf = clamp(uniforms.camera_scale * 6.5, 6.0, 22.0);
    let r_deep = clamp(uniforms.camera_scale * 14.0, 14.0, 44.0);
    let rh = i32(round(r_halo));
    let rs = i32(round(r_shelf));
    let rd = i32(round(r_deep));

    if (is_land) {
        // Compute soft inner shadow along coastlines & translucent country border tint band.
        var near_country = 0.0;
        var near_coast = 0.0;
        for (var i = 0; i < 8; i++) {
            let off = oct_offset(i, rh, rh);
            let nb = decode_pixel(px + off.x, py + off.y, w, h);
            let nb_land = nb.y > 127u;
            if (!nb_land) {
                near_coast += 0.125;
            } else if (nb.x != prov_id && lut_country(nb.x) != country_id) {
                near_country += 0.125;
            }
        }

        // Apply subtle paper grain & warm/cool elevation shading depending on mode.
        let relief = (fbm - 0.5) * select(0.11, 0.24, uniforms.map_mode == 1u);
        color = color * (1.0 + relief + grain * 0.032);

        // Classic atlas warm parchment wash in Political mode for readable muted hues.
        if (uniforms.map_mode == 0u) {
            color = mix(color, vec3<f32>(0.42, 0.36, 0.26), 0.06);
        }

        // Translucent darker inner border band inside every nation (classic HoI/Vic readability).
        let halo_strength = smoothstep(0.0, 0.85, near_country) * 0.34;
        color = mix(color, color * 0.42, halo_strength);

        // Soft inner coastal shading giving continents gentle lifted-paper depth.
        let coast_shade = smoothstep(0.0, 0.85, near_coast) * 0.20;
        color = mix(color, color * 0.55, coast_shade);

        // Fade internal province hairlines smoothly when zoomed out so map stays crisp & clean.
        let prov_fade = 1.0 - smoothstep(0.65, 1.45, uniforms.camera_scale);
        let prov_line = smoothstep(0.08, 0.55, prov_cov) * 0.16 * prov_fade;
        color = mix(color, color * 0.52, prov_line);

        // Bold smooth anti-aliased country borders (follows dynamic controller from lut.a!).
        let country_line = smoothstep(0.06, 0.52, country_cov);
        color = mix(color, vec3<f32>(0.022, 0.018, 0.014), country_line * 0.86);

        // Crisp dark-sepia shoreline.
        let coast_line = smoothstep(0.06, 0.48, coast_cov);
        color = mix(color, vec3<f32>(0.018, 0.022, 0.028), coast_line * 0.90);
    } else {
        // Ocean bathymetry: silky coastal shallow-water glow fading into vintage slate-navy.
        var shallow_near = 0.0;
        var shallow_mid = 0.0;
        var shallow_far = 0.0;
        for (var i = 0; i < 8; i++) {
            let off_n = oct_offset(i, rh, rh);
            let d1 = decode_pixel(px + off_n.x, py + off_n.y, w, h);
            if (d1.y > 127u) {
                shallow_near += 0.125;
            }
            let off_m = oct_offset(i, rs, rs);
            let d2 = decode_pixel(px + off_m.x, py + off_m.y, w, h);
            if (d2.y > 127u) {
                shallow_mid += 0.125;
            }
            let off_f = oct_offset(i, rd, rd);
            let d3 = decode_pixel(px + off_f.x, py + off_f.y, w, h);
            if (d3.y > 127u) {
                shallow_far += 0.125;
            }
        }

        let deep_ocean = vec3<f32>(0.042, 0.072, 0.112);
        let mid_ocean = vec3<f32>(0.070, 0.125, 0.175);
        let shallow_ocean = vec3<f32>(0.135, 0.215, 0.260);
        let shelf = clamp(shallow_near * 0.62 + shallow_mid * 0.28 + shallow_far * 0.14, 0.0, 1.0);
        color = mix(deep_ocean, mid_ocean, smoothstep(0.0, 0.55, shelf));
        color = mix(color, shallow_ocean, smoothstep(0.32, 0.95, shelf));

        // Gentle ocean texture ripple & polar slight mist.
        color = color * (1.0 + (fbm - 0.5) * 0.07 + grain * 0.02);

        // Faint nautical latitude/longitude graticule lines every 15 degrees.
        let lon_deg = u * 24.0; // 360 / 15 = 24
        let lat_deg = v * 12.0; // ~12 visual bands
        let g_lon = abs(fract(lon_deg + 0.5) - 0.5) * 24.0 * 14.0;
        let g_lat = abs(fract(lat_deg + 0.5) - 0.5) * 12.0 * 14.0;
        let graticule = (1.0 - smoothstep(0.0, clamp(uniforms.camera_scale * 0.85, 0.65, 2.0), min(g_lon, g_lat))) * 0.09;
        color = mix(color, vec3<f32>(0.22, 0.28, 0.34), graticule);

        // Very subtle maritime sea-zone dividers (fade smoothly when zoomed out).
        let sea_fade = 1.0 - smoothstep(0.55, 1.35, uniforms.camera_scale);
        let sea_line = smoothstep(0.08, 0.58, prov_cov) * 0.12 * sea_fade;
        color = mix(color, vec3<f32>(0.18, 0.26, 0.34), sea_line);

        // Smooth shoreline edge from ocean side as well.
        let coast_line = smoothstep(0.06, 0.50, coast_cov);
        color = mix(color, vec3<f32>(0.018, 0.022, 0.028), coast_line * 0.85);
    }

    // Highlight hovered and selected provinces softly in brushed-copper / aged-gold tones.
    if (prov_id == uniforms.selected_id) {
        color = mix(color, vec3<f32>(0.88, 0.62, 0.24), 0.28);
        let rim = smoothstep(0.05, 0.45, max(coast_cov, max(country_cov, prov_cov)));
        color = mix(color, vec3<f32>(0.98, 0.76, 0.32), rim * 0.92);
    } else if (prov_id == uniforms.hovered_id) {
        color = mix(color, vec3<f32>(0.95, 0.86, 0.66), 0.16);
    }

    return vec4<f32>(color, 1.0);
}
