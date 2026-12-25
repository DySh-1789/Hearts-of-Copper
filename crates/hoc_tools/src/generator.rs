use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;

use anyhow::{Context, Result, bail};
use hoc_data::map::{CountryMeta, ProvinceKind, ProvinceMeta, TerrainType, WorldMapData};
use image::{Rgb, RgbImage};
use shapefile::dbase::FieldValue;
use shapefile::{Shape, ShapeReader};
use tracing::info;
use voronoice::{BoundingBox, Point, VoronoiBuilder};

use crate::countries_1936::{
    CountryDef, denmark_greenland_def, guangxi_def, is_metropolitan_gwcode, manchukuo_def,
    mengjiang_def, prc_def, resolve_gwcode_1936, shanxi_def, sinkiang_def, xibei_san_ma_def,
    yunnan_def,
};
use crate::projection::MillerProjection;
use crate::raster::{fill_rings_clipped, fill_rings_even_odd};

/// Options controlling world map generation.
pub struct GenOptions {
    pub cshapes_shp: std::path::PathBuf,
    pub ne_land_shp: std::path::PathBuf,
    pub out_dir: std::path::PathBuf,
    pub width: u32,
    pub height: u32,
    pub land_target: usize,
    pub sea_target: usize,
    pub preview_path: Option<std::path::PathBuf>,
}

struct CountryAccum {
    def: CountryDef,
    capital_px: Option<(f64, f64)>,
    pixel_count: u64,
    weighted_area: f64,
    bbox: [u32; 4], // min_x, min_y, max_x, max_y
    sample_pts: Vec<(u32, u32, f64)>,
}

/// Generates `provinces.png` and `world_map.ron` from Natural Earth and CShapes 2.0 shapefiles.
pub fn generate_world_map(opts: &GenOptions) -> Result<WorldMapData> {
    let w = opts.width;
    let h = opts.height;
    let total_px = (w as usize) * (h as usize);
    let proj = MillerProjection::world(w, h);

    info!(width = w, height = h, "rasterizing Natural Earth land mask");
    let mut land_mask = vec![false; total_px];
    rasterize_land_mask(&opts.ne_land_shp, &proj, &mut land_mask)?;

    let land_pixels = land_mask.iter().filter(|&&b| b).count();
    info!(
        land_pixels,
        sea_pixels = total_px - land_pixels,
        "land mask ready"
    );

    info!("rasterizing CShapes 2.0 borders for 1936-01-01");
    let (mut country_grid, mut countries) =
        rasterize_cshapes_1936(&opts.cshapes_shp, &proj, &land_mask)?;

    // Greenland is omitted from CShapes 2.0; assign unassigned land in Greenland bbox to DEN.
    let den_idx = ensure_country(&mut countries, denmark_greenland_def());
    let mut greenland_filled = 0usize;
    for y in 0..h {
        for x in 0..w {
            let idx = (y as usize) * (w as usize) + (x as usize);
            if land_mask[idx] && country_grid[idx] == 0 {
                let (lon, lat) = proj.unproject(f64::from(x) + 0.5, f64::from(y) + 0.5);
                if lat >= 58.5 && (-74.0..=-10.0).contains(&lon) {
                    country_grid[idx] = den_idx;
                    greenland_filled += 1;
                }
            }
        }
    }
    if greenland_filled > 0 {
        info!(greenland_filled, "assigned Greenland pixels to DEN");
    }

    // Snap slight coastline discrepancies between Natural Earth 50m and CShapes 2.0 via BFS.
    let snapped = bfs_fill_unassigned_land(&land_mask, &mut country_grid, w, h, 80);
    info!(
        snapped,
        "snapped coastal land pixels to nearest 1936 country"
    );

    // Any remaining remote unassigned land pixels become ocean to avoid ownerless specks.
    let mut dropped_specks = 0usize;
    for idx in 0..total_px {
        if land_mask[idx] && country_grid[idx] == 0 {
            land_mask[idx] = false;
            dropped_specks += 1;
        }
    }
    if dropped_specks > 0 {
        info!(
            dropped_specks,
            "converted tiny unowned remote islets to ocean"
        );
    }

    // Carve Manchukuo (MAN), Mengjiang (MEN), and the 1936 Chinese warlord cliques
    // out of CShapes China (gwcode 710).
    if let Some(chi_pos) = countries.iter().position(|c| c.def.tag == "CHI") {
        let chi_id = (chi_pos + 1) as u16;
        let mut carve_chi = |def: CountryDef, cap: (f64, f64), poly: &[(f64, f64)]| -> usize {
            let ring: Vec<(f64, f64)> = poly
                .iter()
                .map(|&(lon, lat)| proj.project(lon, lat))
                .collect();
            let cid = ensure_country(&mut countries, def);
            countries[(cid - 1) as usize].capital_px = Some(proj.project(cap.0, cap.1));
            let mut count = 0usize;
            fill_rings_even_odd(&[ring], w, h, |x, y| {
                let idx = (y as usize) * (w as usize) + (x as usize);
                if country_grid[idx] == chi_id {
                    country_grid[idx] = cid;
                    count += 1;
                }
            });
            count
        };

        let man_px = carve_chi(
            manchukuo_def(),
            (125.32, 43.82), // Hsinking / Changchun
            &[
                (115.6, 40.6),
                (119.3, 40.0),
                (122.4, 39.2),
                (124.8, 39.7),
                (129.0, 42.3),
                (131.5, 43.0),
                (135.5, 45.0),
                (135.5, 54.0),
                (118.0, 54.0),
                (114.5, 49.5),
                (114.5, 45.5),
                (115.6, 41.2),
            ],
        );
        let men_px = carve_chi(
            mengjiang_def(),
            (114.88, 40.82), // Kalgan / Zhangjiakou
            &[
                (105.6, 39.4),
                (111.5, 39.8),
                (115.6, 40.6),
                (117.6, 44.5),
                (117.2, 47.0),
                (110.5, 45.5),
                (105.6, 43.0),
            ],
        );
        let sik_px = carve_chi(
            sinkiang_def(),
            (87.62, 43.82), // Urumqi
            &[
                (72.0, 50.5),
                (97.5, 50.5),
                (97.5, 42.6),
                (96.0, 41.0),
                (94.0, 39.5),
                (92.0, 38.0),
                (90.0, 36.5),
                (88.0, 34.0),
                (72.0, 34.0),
            ],
        );
        let xsm_px = carve_chi(
            xibei_san_ma_def(),
            (103.83, 36.06), // Lanzhou
            &[
                (88.0, 34.0),
                (89.0, 32.2),
                (95.5, 32.2),
                (99.0, 32.6),
                (102.6, 33.4),
                (105.2, 34.5),
                (106.8, 36.5),
                (107.6, 38.8),
                (105.6, 39.4),
                (105.6, 45.0),
                (97.5, 45.0),
                (97.5, 42.6),
                (96.0, 41.0),
                (94.0, 39.5),
                (92.0, 38.0),
                (90.0, 36.5),
            ],
        );
        let shx_px = carve_chi(
            shanxi_def(),
            (112.55, 37.87), // Taiyuan
            &[
                (110.2, 40.6),
                (114.6, 40.6),
                (114.2, 38.0),
                (113.6, 36.0),
                (112.8, 34.8),
                (110.2, 34.7),
            ],
        );
        let prc_px = carve_chi(
            prc_def(),
            (109.49, 36.59), // Yan'an
            &[
                (106.8, 36.5),
                (107.6, 38.8),
                (105.6, 39.4),
                (105.6, 40.2),
                (110.2, 40.2),
                (110.2, 35.5),
                (108.0, 35.3),
            ],
        );
        let yun_px = carve_chi(
            yunnan_def(),
            (102.71, 25.04), // Kunming
            &[
                (96.5, 29.2),
                (100.8, 28.5),
                (103.5, 27.6),
                (104.8, 26.2),
                (105.8, 24.4),
                (106.4, 22.8),
                (105.0, 20.8),
                (96.5, 20.8),
            ],
        );
        let gxc_px = carve_chi(
            guangxi_def(),
            (108.37, 22.82), // Nanning
            &[
                (104.8, 24.2),
                (106.8, 25.4),
                (109.5, 26.2),
                (112.2, 25.6),
                (114.6, 25.2),
                (117.2, 24.0),
                (117.5, 17.5),
                (104.5, 17.5),
            ],
        );
        info!(
            man_px,
            men_px,
            sik_px,
            xsm_px,
            shx_px,
            prc_px,
            yun_px,
            gxc_px,
            "carved MAN, MEN, and Chinese warlord cliques (SIK, XSM, SHX, PRC, YUN, GXC)"
        );
    }

    // Gather per-country area, bounding box, and sample points for weighted Voronoi seeding.
    gather_country_stats(&country_grid, &proj, &mut countries);
    let counts = allocate_province_counts(&countries, opts.land_target);
    let total_land_alloc: usize = counts.iter().sum();
    info!(
        countries = countries.len(),
        target = opts.land_target,
        allocated = total_land_alloc,
        "allocated land provinces per country"
    );

    let mut prov_grid = vec![0u32; total_px];
    let mut prov_defs: Vec<(ProvinceKind, Option<String>)> =
        Vec::with_capacity(opts.land_target + opts.sea_target + 16);
    prov_defs.push((ProvinceKind::Sea, None)); // index 0 reserved

    // Partition each country into balanced Voronoi land provinces respecting 1936 borders.
    for (ci, acc) in countries.iter().enumerate() {
        let country_id = (ci + 1) as u16;
        let k = counts[ci];
        if k == 0 || acc.pixel_count == 0 {
            continue;
        }
        let tag = acc.def.tag.to_string();
        let base_prov_id = prov_defs.len() as u32;
        for _ in 0..k {
            prov_defs.push((ProvinceKind::Land, Some(tag.clone())));
        }
        partition_country_voronoi(
            country_id,
            k,
            acc,
            base_prov_id,
            &country_grid,
            &mut prov_grid,
            w,
            h,
        );
    }

    // Ensure every land pixel inside country_grid has a valid province ID (fill rare seam pixels).
    let land_seams =
        fill_unassigned_masked(&mut prov_grid, &land_mask, true, Some(&country_grid), w, h);
    if land_seams > 0 {
        info!(land_seams, "filled land province seam pixels");
    }

    // Partition ocean into ~sea_target Voronoi sea zones with antimeridian wraparound.
    info!(
        sea_target = opts.sea_target,
        "partitioning sea zones with voronoice"
    );
    let sea_base_id = prov_defs.len() as u32;
    let sea_count = partition_sea_voronoi(
        opts.sea_target,
        sea_base_id,
        &land_mask,
        &mut prov_grid,
        &proj,
    )?;
    for _ in 0..sea_count {
        prov_defs.push((ProvinceKind::Sea, None));
    }
    let sea_seams = fill_unassigned_masked(&mut prov_grid, &land_mask, false, None, w, h);
    if sea_seams > 0 {
        info!(sea_seams, "filled sea zone seam pixels");
    }

    info!("computing centroids, adjacency graph, colors, terrain, and capitals");
    let (map_data, compact_id_map) =
        build_world_map_data(w, h, &proj, &prov_grid, &prov_defs, &countries);

    std::fs::create_dir_all(&opts.out_dir)
        .with_context(|| format!("failed to create {}", opts.out_dir.display()))?;

    // Write lossless unique-RGB province bitmap (8192x3584).
    let provinces_png = opts.out_dir.join("provinces.png");
    let mut img = RgbImage::new(w, h);
    for y in 0..h {
        let row_off = (y as usize) * (w as usize);
        for x in 0..w {
            let raw_id = prov_grid[row_off + (x as usize)];
            let compact = compact_id_map.get(raw_id as usize).copied().unwrap_or(0);
            let rgb = if compact > 0 {
                map_data.provinces[(compact - 1) as usize].rgb
            } else {
                [0, 0, 0]
            };
            img.put_pixel(x, y, Rgb(rgb));
        }
    }
    img.save(&provinces_png)
        .with_context(|| format!("failed to save {}", provinces_png.display()))?;
    info!(path = %provinces_png.display(), "wrote provinces.png");

    // Write world_map.ron metadata.
    let ron_path = opts.out_dir.join("world_map.ron");
    let ron_text = map_data.to_ron_string()?;
    std::fs::write(&ron_path, ron_text)
        .with_context(|| format!("failed to write {}", ron_path.display()))?;
    info!(
        path = %ron_path.display(),
        countries = map_data.countries.len(),
        land = map_data.land_count(),
        sea = map_data.sea_count(),
        "wrote world_map.ron"
    );

    if let Some(preview_path) = &opts.preview_path {
        write_political_preview(preview_path, w, h, &prov_grid, &compact_id_map, &map_data)?;
    }

    Ok(map_data)
}

fn rasterize_land_mask(shp_path: &Path, proj: &MillerProjection, mask: &mut [bool]) -> Result<()> {
    let mut reader = ShapeReader::from_path(shp_path)
        .with_context(|| format!("failed to open {}", shp_path.display()))?;
    let w = proj.width;
    let h = proj.height;

    for shape_res in reader.iter_shapes() {
        let shape = shape_res?;
        let rings = project_shape_rings(&shape, proj);
        if rings.is_empty() {
            continue;
        }
        fill_rings_even_odd(&rings, w, h, |x, y| {
            mask[(y as usize) * (w as usize) + (x as usize)] = true;
        });
    }
    Ok(())
}

fn rasterize_cshapes_1936(
    shp_path: &Path,
    proj: &MillerProjection,
    land_mask: &[bool],
) -> Result<(Vec<u16>, Vec<CountryAccum>)> {
    let mut reader = shapefile::Reader::from_path(shp_path)
        .with_context(|| format!("failed to open {}", shp_path.display()))?;
    let w = proj.width;
    let h = proj.height;
    let mut grid = vec![0u16; (w as usize) * (h as usize)];
    let mut countries: Vec<CountryAccum> = Vec::new();

    for rec_res in reader.iter_shapes_and_records() {
        let (shape, record) = rec_res?;
        let start = read_ymd(&record, "gwsyear", "gwsmonth", "gwsday")?;
        let end = read_ymd(&record, "gweyear", "gwemonth", "gweday")?;
        // Half-open [start, end) avoids duplicate polygons on boundary dates like 1936-01-01.
        if !(start <= (1936, 1, 1) && (1936, 1, 1) < end) {
            continue;
        }

        let gwcode = read_int(&record, "gwcode").unwrap_or(-1);
        let raw_name = read_str(&record, "cntry_name").unwrap_or_default();
        let def = resolve_gwcode_1936(gwcode, &raw_name);
        let cid = ensure_country(&mut countries, def);

        if is_metropolitan_gwcode(gwcode)
            && let (Some(clon), Some(clat)) = (
                read_float(&record, "caplong"),
                read_float(&record, "caplat"),
            )
        {
            countries[(cid - 1) as usize].capital_px = Some(proj.project(clon, clat));
        }

        let rings = project_shape_rings(&shape, proj);
        fill_rings_even_odd(&rings, w, h, |x, y| {
            let idx = (y as usize) * (w as usize) + (x as usize);
            if land_mask[idx] {
                grid[idx] = cid;
            }
        });
    }

    if countries.is_empty() {
        bail!("no CShapes polygons matched 1936-01-01");
    }
    Ok((grid, countries))
}

fn ensure_country(countries: &mut Vec<CountryAccum>, def: CountryDef) -> u16 {
    if let Some(pos) = countries.iter().position(|c| c.def.tag == def.tag) {
        return (pos + 1) as u16;
    }
    countries.push(CountryAccum {
        def,
        capital_px: None,
        pixel_count: 0,
        weighted_area: 0.0,
        bbox: [u32::MAX, u32::MAX, 0, 0],
        sample_pts: Vec::new(),
    });
    countries.len() as u16
}

fn project_shape_rings(shape: &Shape, proj: &MillerProjection) -> Vec<Vec<(f64, f64)>> {
    match shape {
        Shape::Polygon(poly) => poly
            .rings()
            .iter()
            .map(|r| r.points().iter().map(|p| proj.project(p.x, p.y)).collect())
            .collect(),
        Shape::PolygonZ(poly) => poly
            .rings()
            .iter()
            .map(|r| r.points().iter().map(|p| proj.project(p.x, p.y)).collect())
            .collect(),
        Shape::PolygonM(poly) => poly
            .rings()
            .iter()
            .map(|r| r.points().iter().map(|p| proj.project(p.x, p.y)).collect())
            .collect(),
        _ => Vec::new(),
    }
}

fn read_str(record: &shapefile::dbase::Record, field: &str) -> Option<String> {
    match record.get(field)? {
        FieldValue::Character(Some(s)) => Some(s.trim().to_string()),
        _ => None,
    }
}

fn read_float(record: &shapefile::dbase::Record, field: &str) -> Option<f64> {
    match record.get(field)? {
        FieldValue::Numeric(Some(v)) => Some(*v),
        FieldValue::Float(Some(v)) => Some(f64::from(*v)),
        FieldValue::Double(v) => Some(*v),
        FieldValue::Integer(v) => Some(f64::from(*v)),
        _ => None,
    }
}

fn read_int(record: &shapefile::dbase::Record, field: &str) -> Option<i32> {
    read_float(record, field).map(|v| v.round() as i32)
}

fn read_ymd(
    record: &shapefile::dbase::Record,
    yf: &str,
    mf: &str,
    df: &str,
) -> Result<(i32, u8, u8)> {
    let y = read_int(record, yf).context("missing year field in CShapes DBF")?;
    let m = read_int(record, mf).unwrap_or(1).clamp(1, 12) as u8;
    let d = read_int(record, df).unwrap_or(1).clamp(1, 31) as u8;
    Ok((y, m, d))
}

fn bfs_fill_unassigned_land(
    land_mask: &[bool],
    country_grid: &mut [u16],
    w: u32,
    h: u32,
    max_dist: u32,
) -> usize {
    let wu = w as usize;
    let hu = h as usize;
    let mut queue: VecDeque<(u32, u32, u32)> = VecDeque::new();

    for y in 0..hu {
        for x in 0..wu {
            let idx = y * wu + x;
            let cid = country_grid[idx];
            if cid == 0 {
                continue;
            }
            let x_l = if x == 0 { wu - 1 } else { x - 1 };
            let x_r = if x + 1 == wu { 0 } else { x + 1 };
            let touches_unassigned = (land_mask[y * wu + x_l] && country_grid[y * wu + x_l] == 0)
                || (land_mask[y * wu + x_r] && country_grid[y * wu + x_r] == 0)
                || (y > 0 && land_mask[(y - 1) * wu + x] && country_grid[(y - 1) * wu + x] == 0)
                || (y + 1 < hu
                    && land_mask[(y + 1) * wu + x]
                    && country_grid[(y + 1) * wu + x] == 0);
            if touches_unassigned {
                queue.push_back((x as u32, y as u32, 0));
            }
        }
    }

    let mut filled = 0usize;
    while let Some((x, y, dist)) = queue.pop_front() {
        if dist >= max_dist {
            continue;
        }
        let cid = country_grid[(y as usize) * wu + (x as usize)];
        let neighbors = [
            (if x == 0 { w - 1 } else { x - 1 }, y),
            (if x + 1 == w { 0 } else { x + 1 }, y),
            (x, y.saturating_sub(1)),
            (x, (y + 1).min(h - 1)),
        ];
        for (nx, ny) in neighbors {
            let nidx = (ny as usize) * wu + (nx as usize);
            if land_mask[nidx] && country_grid[nidx] == 0 {
                country_grid[nidx] = cid;
                filled += 1;
                queue.push_back((nx, ny, dist + 1));
            }
        }
    }
    filled
}

fn smoothstep(edge0: f64, edge1: f64, x: f64) -> f64 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smoothly returns `1.0` outside `[lon0..lon1, lat0..lat1]` and `min_val` deep inside,
/// blending over `feather` degrees to avoid stretched Voronoi needles along straight lines.
fn sparse_mask(lon: f64, lat: f64, bounds: [f64; 4], feather: f64, min_val: f64) -> f64 {
    let [lon0, lon1, lat0, lat1] = bounds;
    let fx0 = smoothstep(lon0 - feather, lon0 + feather, lon);
    let fx1 = smoothstep(lon1 + feather, lon1 - feather, lon);
    let fy0 = smoothstep(lat0 - feather, lat0 + feather, lat);
    let fy1 = smoothstep(lat1 + feather, lat1 - feather, lat);
    let inside = fx0 * fx1 * fy0 * fy1;
    1.0 - inside * (1.0 - min_val)
}

fn land_density(lon: f64, lat: f64) -> f64 {
    // Base theater density with smooth ramps (no hard seams).
    let mut d = 0.85_f64;

    // Core Europe boost (soft transition to European USSR & Balkans).
    let eu_core = smoothstep(-14.0, -6.0, lon)
        * smoothstep(38.0, 26.0, lon)
        * smoothstep(33.0, 39.0, lat)
        * smoothstep(66.0, 58.0, lat);
    let eu_broad = smoothstep(-14.0, -6.0, lon)
        * smoothstep(66.0, 50.0, lon)
        * smoothstep(32.0, 38.0, lat)
        * smoothstep(73.0, 62.0, lat);
    d = d.max(0.85 + 4.2 * eu_broad + 5.0 * eu_core);

    // Secondary theaters: Eastern China, Japan/Korea, India, Eastern USA, Maghreb/Levant.
    let e_asia = smoothstep(98.0, 110.0, lon)
        * smoothstep(148.0, 140.0, lon)
        * smoothstep(16.0, 24.0, lat)
        * smoothstep(50.0, 42.0, lat);
    let india = smoothstep(64.0, 72.0, lon)
        * smoothstep(96.0, 88.0, lon)
        * smoothstep(6.0, 12.0, lat)
        * smoothstep(36.0, 28.0, lat);
    let e_usa = smoothstep(-106.0, -90.0, lon)
        * smoothstep(-64.0, -72.0, lon)
        * smoothstep(23.0, 29.0, lat)
        * smoothstep(53.0, 45.0, lat);
    let med_south = smoothstep(-12.0, -4.0, lon)
        * smoothstep(46.0, 36.0, lon)
        * smoothstep(26.0, 32.0, lat)
        * smoothstep(40.0, 35.0, lat);
    d = d.max(0.85 + 2.2 * e_asia.max(india).max(e_usa).max(med_south));

    // Smoothly attenuate the 6 requested sparse regions:
    // 1. Siberia & Russian Far East
    d *= sparse_mask(lon, lat, [58.0, 185.0, 52.0, 85.0], 7.0, 0.04);
    d *= sparse_mask(lon, lat, [118.0, 185.0, 48.0, 85.0], 6.0, 0.06);
    // 2. Sahara desert
    d *= sparse_mask(lon, lat, [-18.0, 38.0, 14.0, 31.0], 5.0, 0.05);
    // 3. Western China (Xinjiang, Tibet, Qinghai, western Gansu) — spare northern India slightly
    let in_india =
        smoothstep(68.0, 74.0, lon) * smoothstep(95.0, 89.0, lon) * smoothstep(35.0, 27.0, lat);
    let wc_factor = sparse_mask(lon, lat, [74.0, 106.0, 28.0, 50.0], 6.0, 0.05);
    d *= 1.0 - (1.0 - wc_factor) * (1.0 - 0.8 * in_india);
    // 4. Northern Canada & Greenland
    d *= sparse_mask(lon, lat, [-145.0, -48.0, 54.0, 85.0], 6.0, 0.04);
    d *= sparse_mask(lon, lat, [-76.0, -8.0, 58.0, 85.0], 5.0, 0.04);
    // 5. Amazon basin
    d *= sparse_mask(lon, lat, [-75.0, -46.0, -14.0, 6.0], 6.0, 0.05);
    // 6. Australia (very sparse interior, modest coasts)
    d *= sparse_mask(lon, lat, [110.0, 156.0, -42.0, -9.0], 4.0, 0.25);
    d *= sparse_mask(lon, lat, [116.0, 146.0, -34.0, -14.0], 5.0, 0.20);
    // Arabian desert
    d *= sparse_mask(lon, lat, [37.0, 60.0, 13.0, 31.0], 4.0, 0.14);

    d.max(0.03)
}

fn sea_density(lon: f64, lat: f64) -> f64 {
    // Mediterranean, Baltic, North Sea, English Channel, Black Sea.
    if (-10.0..=42.0).contains(&lon) && (30.0..=64.0).contains(&lat) {
        return 4.5;
    }
    // Caribbean, East/South China Seas, Sea of Japan, Red Sea, Persian Gulf.
    if ((-98.0..=-58.0).contains(&lon) && (10.0..=30.0).contains(&lat))
        || ((104.0..=146.0).contains(&lon) && (0.0..=46.0).contains(&lat))
        || ((32.0..=60.0).contains(&lon) && (12.0..=30.0).contains(&lat))
    {
        return 2.4;
    }
    0.55
}

fn gather_country_stats(
    country_grid: &[u16],
    proj: &MillerProjection,
    countries: &mut [CountryAccum],
) {
    let w = proj.width as usize;
    let h = proj.height as usize;
    for y in 0..h {
        let row = y * w;
        let lat_cache_y = y as f64 + 0.5;
        for x in 0..w {
            let cid = country_grid[row + x];
            if cid == 0 {
                continue;
            }
            let acc = &mut countries[(cid - 1) as usize];
            acc.pixel_count += 1;
            let xu = x as u32;
            let yu = y as u32;
            acc.bbox[0] = acc.bbox[0].min(xu);
            acc.bbox[1] = acc.bbox[1].min(yu);
            acc.bbox[2] = acc.bbox[2].max(xu);
            acc.bbox[3] = acc.bbox[3].max(yu);

            if x % 4 == 0 && y % 4 == 0 {
                let (lon, lat) = proj.unproject(x as f64 + 0.5, lat_cache_y);
                let cos_lat = lat.to_radians().cos().max(0.12);
                let density = land_density(lon, lat);
                let area_weight = density * cos_lat * cos_lat;
                acc.weighted_area += area_weight * 16.0;
                // Keep linear-scale seed weight so sparse areas truly stay large relative to dense ones.
                acc.sample_pts.push((xu, yu, (density * cos_lat).max(0.01)));
            }
        }
    }

    // Ensure tiny countries (smaller than stride 4) still get a weighted area and sample point.
    for y in 0..h {
        let row = y * w;
        for x in 0..w {
            let cid = country_grid[row + x];
            if cid == 0 {
                continue;
            }
            let acc = &mut countries[(cid - 1) as usize];
            if acc.sample_pts.is_empty() {
                let (lon, lat) = proj.unproject(x as f64 + 0.5, y as f64 + 0.5);
                let d = land_density(lon, lat);
                acc.weighted_area = d * (acc.pixel_count as f64);
                acc.sample_pts.push((x as u32, y as u32, d.max(0.01)));
            }
        }
    }
}

fn allocate_province_counts(countries: &[CountryAccum], target: usize) -> Vec<usize> {
    let active: Vec<usize> = countries
        .iter()
        .enumerate()
        .filter(|(_, c)| c.pixel_count > 0)
        .map(|(i, _)| i)
        .collect();
    let mut counts = vec![0usize; countries.len()];
    if active.is_empty() {
        return counts;
    }

    let weights: Vec<f64> = countries
        .iter()
        .map(|c| {
            if c.pixel_count == 0 {
                0.0
            } else {
                c.weighted_area.max(1.0).powf(0.88)
            }
        })
        .collect();
    let total_w: f64 = weights.iter().sum();

    let min_each = 1usize;
    let remaining = target.saturating_sub(active.len() * min_each);

    let mut fracs: Vec<(usize, f64)> = Vec::new();
    let mut assigned = 0usize;
    for &idx in &active {
        let exact = if total_w > 0.0 {
            (remaining as f64) * (weights[idx] / total_w)
        } else {
            0.0
        };
        let base = exact.floor() as usize;
        // Allow ~7x7 px minimum provinces at 8192x3584 so dense European powers keep full resolution.
        let max_allowed = (countries[idx].pixel_count / 45)
            .max(1)
            .min(countries[idx].sample_pts.len().max(1) as u64) as usize;
        let val = (min_each + base).min(max_allowed);
        counts[idx] = val;
        assigned += val;
        if val < max_allowed {
            fracs.push((idx, exact - exact.floor()));
        }
    }

    fracs.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let mut cursor = 0usize;
    while assigned < target && !fracs.is_empty() {
        let idx = fracs[cursor % fracs.len()].0;
        let max_allowed = (countries[idx].pixel_count / 45)
            .max(1)
            .min(countries[idx].sample_pts.len().max(1) as u64) as usize;
        if counts[idx] < max_allowed {
            counts[idx] += 1;
            assigned += 1;
        }
        cursor += 1;
        if cursor > fracs.len() * 400 {
            break;
        }
    }

    counts
}

/// Picks `k` well-spaced points from weighted `candidates` `(x, y, weight)`.
/// Maximizes `min_dist_sq * weight` so dense theaters get tight provinces and sparse regions stay vast.
fn farthest_point_samples(
    candidates: &[(u32, u32, f64)],
    k: usize,
    wrap_width: Option<f64>,
) -> Vec<Point> {
    if candidates.is_empty() || k == 0 {
        return Vec::new();
    }
    let k = k.min(candidates.len());

    // Stratify pool so high-density metropolitan areas (Britain, France, E. China, European USSR)
    // are never starved by vast low-density colonies or Siberia.
    let mut high = Vec::new();
    let mut low = Vec::new();
    for &c in candidates {
        if c.2 >= 1.2 {
            high.push(c);
        } else {
            low.push(c);
        }
    }

    let high_step = (high.len() / 5500).max(1);
    let low_step = (low.len() / 2500).max(1);
    let mut pool: Vec<(f64, f64, f64)> =
        Vec::with_capacity(high.len() / high_step + low.len() / low_step + 2);
    for &(x, y, w) in high.iter().step_by(high_step) {
        pool.push((f64::from(x) + 0.5, f64::from(y) + 0.5, w));
    }
    for &(x, y, w) in low.iter().step_by(low_step) {
        pool.push((f64::from(x) + 0.5, f64::from(y) + 0.5, w));
    }
    if pool.len() < k {
        pool.clear();
        let step = (candidates.len() / k.max(1)).max(1);
        for &(x, y, w) in candidates.iter().step_by(step) {
            pool.push((f64::from(x) + 0.5, f64::from(y) + 0.5, w));
        }
    }
    let k = k.min(pool.len());

    let dist_sq = |a: (f64, f64), b: (f64, f64)| -> f64 {
        let mut dx = (a.0 - b.0).abs();
        if let Some(ww) = wrap_width {
            dx = dx.min(ww - dx);
        }
        let dy = a.1 - b.1;
        dx * dx + dy * dy
    };

    // Start from the highest-weight point near the center of that stratum.
    let first_idx = pool
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.2.total_cmp(&b.1.2))
        .map(|(i, _)| i)
        .unwrap_or(0);

    let mut chosen = Vec::with_capacity(k);
    chosen.push((pool[first_idx].0, pool[first_idx].1));
    let mut min_d2: Vec<f64> = pool
        .iter()
        .map(|p| dist_sq((p.0, p.1), chosen[0]))
        .collect();

    for _ in 1..k {
        let mut best_i = 0usize;
        let mut best_score = -1.0f64;
        for (i, &d2) in min_d2.iter().enumerate() {
            let score = d2 * pool[i].2;
            if score > best_score {
                best_score = score;
                best_i = i;
            }
        }
        let next = (pool[best_i].0, pool[best_i].1);
        chosen.push(next);
        for (i, p) in pool.iter().enumerate() {
            let d = dist_sq((p.0, p.1), next);
            if d < min_d2[i] {
                min_d2[i] = d;
            }
        }
    }

    chosen.into_iter().map(|(x, y)| Point { x, y }).collect()
}

#[allow(clippy::too_many_arguments)]
fn partition_country_voronoi(
    country_id: u16,
    k: usize,
    acc: &CountryAccum,
    base_prov_id: u32,
    country_grid: &[u16],
    prov_grid: &mut [u32],
    w: u32,
    h: u32,
) {
    let [bx0, by0, bx1, by1] = acc.bbox;
    if k == 1 || acc.sample_pts.len() <= 1 {
        for y in by0..=by1 {
            let row = (y as usize) * (w as usize);
            for x in bx0..=bx1 {
                if country_grid[row + (x as usize)] == country_id {
                    prov_grid[row + (x as usize)] = base_prov_id;
                }
            }
        }
        return;
    }

    let mut sites = farthest_point_samples(&acc.sample_pts, k, None);
    // Avoid collinear degeneracies with tiny deterministic perturbation.
    for (i, s) in sites.iter_mut().enumerate() {
        let h_val = ((i as u64).wrapping_mul(2654435761) ^ u64::from(country_id)) & 0xFF;
        s.x += (h_val as f64 / 255.0 - 0.5) * 0.25;
        s.y += (((h_val * 31) & 0xFF) as f64 / 255.0 - 0.5) * 0.25;
    }

    if sites.len() == 2 {
        let (ax, ay) = (sites[0].x, sites[0].y);
        let (bx, by) = (sites[1].x, sites[1].y);
        for y in by0..=by1 {
            let py = f64::from(y) + 0.5;
            let row = (y as usize) * (w as usize);
            for x in bx0..=bx1 {
                let idx = row + (x as usize);
                if country_grid[idx] == country_id {
                    let px = f64::from(x) + 0.5;
                    let da = (px - ax) * (px - ax) + (py - ay) * (py - ay);
                    let db = (px - bx) * (px - bx) + (py - by) * (py - by);
                    prov_grid[idx] = if da <= db {
                        base_prov_id
                    } else {
                        base_prov_id + 1
                    };
                }
            }
        }
        return;
    }

    let pad = 64.0;
    let cx = (f64::from(bx0) + f64::from(bx1)) * 0.5;
    let cy = (f64::from(by0) + f64::from(by1)) * 0.5;
    let bw = (f64::from(bx1 - bx0 + 1) + pad * 2.0).max(16.0);
    let bh = (f64::from(by1 - by0 + 1) + pad * 2.0).max(16.0);
    let bbox = BoundingBox::new(Point { x: cx, y: cy }, bw, bh);

    if let Some(voronoi) = VoronoiBuilder::default()
        .set_sites(sites.clone())
        .set_bounding_box(bbox)
        .build()
    {
        for (i, cell) in voronoi.iter_cells().enumerate() {
            let pid = base_prov_id + (i as u32);
            let ring: Vec<(f64, f64)> = cell.iter_vertices().map(|p| (p.x, p.y)).collect();
            fill_rings_clipped(&[ring], w, bx0, by0, bx1, by1, |x, y| {
                let idx = (y as usize) * (w as usize) + (x as usize);
                if country_grid[idx] == country_id {
                    prov_grid[idx] = pid;
                }
            });
        }
        let _ = h;
    } else {
        // Fallback: direct nearest-site distance inside the country bbox.
        for y in by0..=by1 {
            let py = f64::from(y) + 0.5;
            let row = (y as usize) * (w as usize);
            for x in bx0..=bx1 {
                let idx = row + (x as usize);
                if country_grid[idx] != country_id {
                    continue;
                }
                let px = f64::from(x) + 0.5;
                let mut best = 0u32;
                let mut best_d = f64::INFINITY;
                for (i, s) in sites.iter().enumerate() {
                    let d = (px - s.x) * (px - s.x) + (py - s.y) * (py - s.y);
                    if d < best_d {
                        best_d = d;
                        best = i as u32;
                    }
                }
                prov_grid[idx] = base_prov_id + best;
            }
        }
    }
}

fn partition_sea_voronoi(
    sea_target: usize,
    base_prov_id: u32,
    land_mask: &[bool],
    prov_grid: &mut [u32],
    proj: &MillerProjection,
) -> Result<usize> {
    let w = proj.width;
    let h = proj.height;
    let wf = f64::from(w);
    let hf = f64::from(h);

    // Weighted deterministic ocean sampling using stride 24 + density acceptance.
    let mut candidates = Vec::new();
    for y in (12..h - 12).step_by(24) {
        for x in (12..w - 12).step_by(24) {
            let idx = (y as usize) * (w as usize) + (x as usize);
            if land_mask[idx] {
                continue;
            }
            let (lon, lat) = proj.unproject(f64::from(x) + 0.5, f64::from(y) + 0.5);
            let dens = sea_density(lon, lat);
            let hash = ((u64::from(x) * 73856093) ^ (u64::from(y) * 19349663)) % 1000;
            if (hash as f64 / 1000.0) < (dens / 4.5).min(1.0) {
                candidates.push((x, y, dens));
            }
        }
    }

    let primary_sites = farthest_point_samples(&candidates, sea_target, Some(wf));
    let n_primary = primary_sites.len();
    if n_primary < 3 {
        bail!("not enough ocean sample points for sea zones");
    }

    // Add mirrored left/right ghost sites so sea zones wrap cleanly across the antimeridian.
    let mut all_sites = Vec::with_capacity(n_primary * 3);
    for (i, s) in primary_sites.iter().enumerate() {
        let jitter = ((i as u64).wrapping_mul(1103515245) & 0xFF) as f64 / 255.0 - 0.5;
        all_sites.push(Point {
            x: s.x + jitter * 0.5,
            y: s.y + jitter * 0.35,
        });
    }
    let margin = wf * 0.2;
    for i in 0..n_primary {
        let sx = all_sites[i].x;
        let sy = all_sites[i].y;
        if sx < margin {
            all_sites.push(Point { x: sx + wf, y: sy });
        } else if sx > wf - margin {
            all_sites.push(Point { x: sx - wf, y: sy });
        }
    }

    let bbox = BoundingBox::new(
        Point {
            x: wf * 0.5,
            y: hf * 0.5,
        },
        wf * 1.6,
        hf * 1.2,
    );
    let voronoi = VoronoiBuilder::default()
        .set_sites(all_sites)
        .set_bounding_box(bbox)
        .build()
        .context("failed to build sea Voronoi diagram")?;

    for (i, cell) in voronoi.iter_cells().enumerate().take(n_primary) {
        let pid = base_prov_id + (i as u32);
        let ring: Vec<(f64, f64)> = cell.iter_vertices().map(|p| (p.x, p.y)).collect();
        fill_rings_clipped(&[ring], w, 0, 0, w - 1, h - 1, |x, y| {
            let idx = (y as usize) * (w as usize) + (x as usize);
            if !land_mask[idx] {
                prov_grid[idx] = pid;
            }
        });
    }

    Ok(n_primary)
}

fn fill_unassigned_masked(
    prov_grid: &mut [u32],
    land_mask: &[bool],
    target_is_land: bool,
    country_grid: Option<&[u16]>,
    w: u32,
    h: u32,
) -> usize {
    let wu = w as usize;
    let hu = h as usize;
    let mut filled = 0usize;
    let mut queue = VecDeque::new();

    for y in 0..hu {
        for x in 0..wu {
            let idx = y * wu + x;
            if land_mask[idx] != target_is_land || prov_grid[idx] == 0 {
                continue;
            }
            let xl = if x == 0 { wu - 1 } else { x - 1 };
            let xr = if x + 1 == wu { 0 } else { x + 1 };
            let c_ok = |nidx: usize| -> bool {
                land_mask[nidx] == target_is_land
                    && prov_grid[nidx] == 0
                    && country_grid.is_none_or(|cg| cg[nidx] == cg[idx])
            };
            if c_ok(y * wu + xl)
                || c_ok(y * wu + xr)
                || (y > 0 && c_ok((y - 1) * wu + x))
                || (y + 1 < hu && c_ok((y + 1) * wu + x))
            {
                queue.push_back((x as u32, y as u32));
            }
        }
    }

    while let Some((x, y)) = queue.pop_front() {
        let idx = (y as usize) * wu + (x as usize);
        let pid = prov_grid[idx];
        let neighbors = [
            (if x == 0 { w - 1 } else { x - 1 }, y),
            (if x + 1 == w { 0 } else { x + 1 }, y),
            (x, y.saturating_sub(1)),
            (x, (y + 1).min(h - 1)),
        ];
        for (nx, ny) in neighbors {
            let nidx = (ny as usize) * wu + (nx as usize);
            let same_country = country_grid.is_none_or(|cg| cg[nidx] == cg[idx]);
            if land_mask[nidx] == target_is_land && prov_grid[nidx] == 0 && same_country {
                prov_grid[nidx] = pid;
                filled += 1;
                queue.push_back((nx, ny));
            }
        }
    }
    filled
}

fn build_world_map_data(
    w: u32,
    h: u32,
    proj: &MillerProjection,
    prov_grid: &[u32],
    prov_defs: &[(ProvinceKind, Option<String>)],
    countries_acc: &[CountryAccum],
) -> (WorldMapData, Vec<u32>) {
    let n_raw = prov_defs.len();
    let mut pixel_counts = vec![0u64; n_raw];
    let mut sum_x = vec![0u64; n_raw];
    let mut sum_y = vec![0u64; n_raw];
    let mut adj: Vec<BTreeSet<u32>> = vec![BTreeSet::new(); n_raw];

    let wu = w as usize;
    let hu = h as usize;
    for y in 0..hu {
        let row = y * wu;
        for x in 0..wu {
            let id = prov_grid[row + x] as usize;
            if id == 0 {
                continue;
            }
            pixel_counts[id] += 1;
            sum_x[id] += x as u64;
            sum_y[id] += y as u64;

            // Right neighbor (wraps across antimeridian).
            let rx = if x + 1 == wu { 0 } else { x + 1 };
            let rid = prov_grid[row + rx] as usize;
            if rid != 0 && rid != id {
                adj[id].insert(rid as u32);
                adj[rid].insert(id as u32);
            }
            // Bottom neighbor.
            if y + 1 < hu {
                let bid = prov_grid[(y + 1) * wu + x] as usize;
                if bid != 0 && bid != id {
                    adj[id].insert(bid as u32);
                    adj[bid].insert(id as u32);
                }
            }
        }
    }

    // Compact IDs to remove any zero-pixel cells (land first, then sea).
    let mut compact_map = vec![0u32; n_raw];
    let mut next_id = 1u32;
    let mut used_colors = BTreeSet::new();
    let mut provinces = Vec::new();

    for raw_id in 1..n_raw {
        if pixel_counts[raw_id] > 0 {
            compact_map[raw_id] = next_id;
            next_id += 1;
        }
    }

    for raw_id in 1..n_raw {
        let cid = compact_map[raw_id];
        if cid == 0 {
            continue;
        }
        let (kind, ref owner_tag) = prov_defs[raw_id];
        let count = pixel_counts[raw_id];
        let cx = (sum_x[raw_id] / count) as u32;
        let cy = (sum_y[raw_id] / count) as u32;
        let (lon, lat) = proj.unproject(f64::from(cx) + 0.5, f64::from(cy) + 0.5);

        let mut neighbors: Vec<u32> = adj[raw_id]
            .iter()
            .filter_map(|&n_raw| {
                let mapped = compact_map[n_raw as usize];
                (mapped != 0).then_some(mapped)
            })
            .collect();
        neighbors.sort();
        neighbors.dedup();

        let is_coastal = kind == ProvinceKind::Land
            && adj[raw_id]
                .iter()
                .any(|&n_raw| prov_defs[n_raw as usize].0 == ProvinceKind::Sea);

        let terrain = match kind {
            ProvinceKind::Sea => TerrainType::Ocean,
            ProvinceKind::Land => classify_terrain(lon, lat),
        };
        let rgb = next_unique_rgb(cid, kind, &mut used_colors);
        let name = match (kind, owner_tag) {
            (ProvinceKind::Land, Some(tag)) => format!("{tag} #{cid}"),
            (ProvinceKind::Sea, _) => format!("Sea Zone #{cid}"),
            _ => format!("Province #{cid}"),
        };

        provinces.push(ProvinceMeta {
            id: cid,
            rgb,
            name,
            kind,
            terrain,
            owner_tag: owner_tag.clone(),
            centroid: [cx, cy],
            pixel_count: count.min(u64::from(u32::MAX)) as u32,
            is_coastal,
            is_capital: false,
            victory_points: 0,
            neighbors,
        });
    }

    // Build country metadata and pick capital provinces from CShapes projected coordinates.
    let mut country_map: BTreeMap<String, CountryMeta> = BTreeMap::new();
    for acc in countries_acc {
        let owned: Vec<usize> = provinces
            .iter()
            .enumerate()
            .filter(|(_, p)| p.owner_tag.as_deref() == Some(acc.def.tag))
            .map(|(i, _)| i)
            .collect();
        if owned.is_empty() {
            continue;
        }

        let cap_idx = if let Some((cpx, cpy)) = acc.capital_px {
            let ix = cpx.round().clamp(0.0, f64::from(w - 1)) as u32;
            let iy = cpy.round().clamp(0.0, f64::from(h - 1)) as u32;
            let raw_hit = prov_grid[(iy as usize) * wu + (ix as usize)] as usize;
            let mapped_hit = compact_map.get(raw_hit).copied().unwrap_or(0);
            if mapped_hit > 0
                && provinces[(mapped_hit - 1) as usize].owner_tag.as_deref() == Some(acc.def.tag)
            {
                (mapped_hit - 1) as usize
            } else {
                *owned
                    .iter()
                    .min_by(|&&a, &&b| {
                        let ca = provinces[a].centroid;
                        let cb = provinces[b].centroid;
                        let da =
                            (f64::from(ca[0]) - cpx).powi(2) + (f64::from(ca[1]) - cpy).powi(2);
                        let db =
                            (f64::from(cb[0]) - cpx).powi(2) + (f64::from(cb[1]) - cpy).powi(2);
                        da.total_cmp(&db)
                    })
                    .unwrap_or(&owned[0])
            }
        } else {
            *owned
                .iter()
                .max_by_key(|&&i| provinces[i].pixel_count)
                .unwrap_or(&owned[0])
        };

        let cap_prov_id = provinces[cap_idx].id;
        provinces[cap_idx].is_capital = true;
        provinces[cap_idx].terrain = TerrainType::Urban;
        provinces[cap_idx].victory_points = if acc.def.is_major { 25 } else { 10 };

        // Give major powers extra VP on a few coastal/large hubs.
        if acc.def.is_major {
            let mut hubs: Vec<usize> = owned
                .iter()
                .copied()
                .filter(|&i| i != cap_idx && provinces[i].is_coastal)
                .collect();
            hubs.sort_by_key(|&i| std::cmp::Reverse(provinces[i].pixel_count));
            for &hi in hubs.iter().take(4) {
                provinces[hi].victory_points = 5;
            }
        }

        country_map.insert(
            acc.def.tag.to_string(),
            CountryMeta {
                tag: acc.def.tag.to_string(),
                name: acc.def.name.to_string(),
                color: acc.def.color,
                capital_province: Some(cap_prov_id),
                is_major: acc.def.is_major,
            },
        );
    }

    let map_data = WorldMapData {
        map_width: w,
        map_height: h,
        projection: "miller".to_string(),
        countries: country_map.into_values().collect(),
        provinces,
    };

    (map_data, compact_map)
}

fn classify_terrain(lon: f64, lat: f64) -> TerrainType {
    // Major mountain ranges: Alps, Himalayas/Tibet, Andes, Rockies, Caucasus, Urals.
    if ((5.0..=16.0).contains(&lon) && (44.0..=48.0).contains(&lat))
        || ((72.0..=102.0).contains(&lon) && (27.0..=39.0).contains(&lat))
        || ((-76.0..=-66.0).contains(&lon) && (-48.0..=10.0).contains(&lat))
        || ((-120.0..=-105.0).contains(&lon) && (32.0..=58.0).contains(&lat))
        || ((40.0..=49.0).contains(&lon) && (40.5..=44.5).contains(&lat))
        || ((56.0..=62.0).contains(&lon) && (52.0..=66.0).contains(&lat))
    {
        return TerrainType::Mountain;
    }
    // Major deserts: Sahara, Arabia, Iran/Central Asia, Gobi, Outback, SW US.
    if ((-17.0..=36.0).contains(&lon) && (15.0..=31.0).contains(&lat))
        || ((37.0..=60.0).contains(&lon) && (13.0..=32.0).contains(&lat))
        || ((88.0..=112.0).contains(&lon) && (38.0..=46.0).contains(&lat))
        || ((116.0..=142.0).contains(&lon) && (-31.0..=-19.0).contains(&lat))
        || ((-118.0..=-104.0).contains(&lon) && (23.0..=37.0).contains(&lat))
    {
        return TerrainType::Desert;
    }
    // Major marshes: Pripyat, Amazon basin, Congo basin.
    if ((24.0..=32.0).contains(&lon) && (51.0..=53.0).contains(&lat))
        || ((-70.0..=-52.0).contains(&lon) && (-6.0..=2.0).contains(&lat))
        || ((16.0..=26.0).contains(&lon) && (-4.0..=4.0).contains(&lat))
    {
        return TerrainType::Marsh;
    }
    // Boreal / temperate forest bands & tropical forests.
    if (54.0..=66.0).contains(&lat)
        || (-10.0..=10.0).contains(&lat)
        || ((12.0..=30.0).contains(&lon) && (48.0..=55.0).contains(&lat))
    {
        return TerrainType::Forest;
    }
    // Rolling hills in Balkans, Anatolia, Scandinavia, Appalachians, China interior.
    if ((14.0..=26.0).contains(&lon) && (38.0..=45.0).contains(&lat))
        || ((28.0..=40.0).contains(&lon) && (37.0..=41.5).contains(&lat))
        || ((102.0..=116.0).contains(&lon) && (24.0..=34.0).contains(&lat))
        || ((-85.0..=-74.0).contains(&lon) && (34.0..=44.0).contains(&lat))
    {
        return TerrainType::Hills;
    }
    TerrainType::Plains
}

fn next_unique_rgb(id: u32, kind: ProvinceKind, used: &mut BTreeSet<[u8; 3]>) -> [u8; 3] {
    let mut seed = id.wrapping_mul(2_654_435_761);
    loop {
        let r = ((seed >> 16) & 0xFF) as u8;
        let g = ((seed >> 8) & 0xFF) as u8;
        let b = (seed & 0xFF) as u8;
        let color = match kind {
            // Keep land colors warmer/brighter and sea colors distinctly blue for human editors.
            ProvinceKind::Land => [r.max(48), g.max(40), b.clamp(24, 200)],
            ProvinceKind::Sea => [r.clamp(8, 72), g.clamp(48, 160), b.max(150)],
        };
        if color != [0, 0, 0] && used.insert(color) {
            return color;
        }
        seed = seed.wrapping_add(1_013_904_223);
    }
}

fn write_political_preview(
    out_path: &Path,
    w: u32,
    h: u32,
    prov_grid: &[u32],
    compact_map: &[u32],
    map_data: &WorldMapData,
) -> Result<()> {
    let pw = 1024u32;
    let ph = ((u64::from(pw) * u64::from(h)) / u64::from(w)) as u32;
    let mut country_colors: BTreeMap<&str, [u8; 3]> = BTreeMap::new();
    for c in &map_data.countries {
        country_colors.insert(c.tag.as_str(), c.color);
    }

    let owner_at = |px: u32, py: u32| -> Option<u32> {
        let raw = prov_grid[(py as usize) * (w as usize) + (px as usize)] as usize;
        let cid = compact_map.get(raw).copied().unwrap_or(0);
        (cid > 0).then_some(cid)
    };

    let mut preview = RgbImage::new(pw, ph);
    for y in 0..ph {
        let sy = (u64::from(y) * u64::from(h) / u64::from(ph)) as u32;
        for x in 0..pw {
            let sx = (u64::from(x) * u64::from(w) / u64::from(pw)) as u32;
            let cid = owner_at(sx, sy);
            let rx = (u64::from((x + 1) % pw) * u64::from(w) / u64::from(pw)) as u32;
            let dy = (u64::from((y + 1).min(ph - 1)) * u64::from(h) / u64::from(ph)) as u32;

            let color = match cid {
                None => [24, 52, 84],
                Some(id) => {
                    let p = &map_data.provinces[(id - 1) as usize];
                    let r_id = owner_at(rx, sy);
                    let d_id = owner_at(sx, dy);
                    let mut border_country = false;
                    let mut border_prov = false;
                    for oid in [r_id, d_id].into_iter().flatten() {
                        if oid != id {
                            border_prov = true;
                            let op = &map_data.provinces[(oid - 1) as usize];
                            if op.kind != p.kind || op.owner_tag != p.owner_tag {
                                border_country = true;
                            }
                        }
                    }
                    if border_country {
                        [22, 22, 24]
                    } else if p.kind == ProvinceKind::Sea {
                        if border_prov {
                            [52, 92, 132]
                        } else {
                            [38, 76, 118]
                        }
                    } else {
                        let base = p
                            .owner_tag
                            .as_deref()
                            .and_then(|t| country_colors.get(t).copied())
                            .unwrap_or([140, 140, 140]);
                        if border_prov {
                            [
                                base[0].saturating_sub(28),
                                base[1].saturating_sub(28),
                                base[2].saturating_sub(28),
                            ]
                        } else {
                            base
                        }
                    }
                }
            };
            preview.put_pixel(x, y, Rgb(color));
        }
    }
    preview
        .save(out_path)
        .with_context(|| format!("failed to save preview {}", out_path.display()))?;
    info!(path = %out_path.display(), "wrote political preview image");
    Ok(())
}
