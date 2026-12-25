mod countries_1936;
mod generator;
mod projection;
mod raster;

use std::path::PathBuf;

use anyhow::{Result, bail};
use tracing::info;

use generator::{GenOptions, generate_world_map};
use projection::{MAP_HEIGHT, MAP_WIDTH};

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let mut args = std::env::args().skip(1);
    let mut cshapes_shp: Option<PathBuf> = None;
    let mut ne_land_shp: Option<PathBuf> = None;
    let mut out_dir = PathBuf::from("assets/map");
    let mut preview_path: Option<PathBuf> = None;
    let mut land_target: usize = 8000;
    let mut sea_target: usize = 500;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--cshapes" => {
                cshapes_shp = Some(PathBuf::from(args.next().unwrap_or_default()));
            }
            "--ne-land" => {
                ne_land_shp = Some(PathBuf::from(args.next().unwrap_or_default()));
            }
            "--out-dir" => {
                out_dir = PathBuf::from(args.next().unwrap_or_default());
            }
            "--preview" => {
                preview_path = Some(PathBuf::from(args.next().unwrap_or_default()));
            }
            "--land-target" => {
                land_target = args.next().unwrap_or_default().parse()?;
            }
            "--sea-target" => {
                sea_target = args.next().unwrap_or_default().parse()?;
            }
            "--help" | "-h" => {
                println!(
                    "hoc_tools — Hearts of Copper map generator\n\
                     Usage:\n\
                       hoc_tools --cshapes <CShapes-2.0.shp> --ne-land <ne_50m_land.shp> \\\n\
                         [--out-dir assets/map] [--land-target 1000] [--sea-target 200] [--preview path.png]"
                );
                return Ok(());
            }
            other => bail!("unknown argument: {other}"),
        }
    }

    let (Some(cshapes_shp), Some(ne_land_shp)) = (cshapes_shp, ne_land_shp) else {
        info!(
            width = MAP_WIDTH,
            height = MAP_HEIGHT,
            "missing --cshapes / --ne-land; pass --help for usage"
        );
        return Ok(());
    };

    let map = generate_world_map(&GenOptions {
        cshapes_shp,
        ne_land_shp,
        out_dir,
        width: MAP_WIDTH,
        height: MAP_HEIGHT,
        land_target,
        sea_target,
        preview_path,
    })?;

    info!(
        countries = map.countries.len(),
        land = map.land_count(),
        sea = map.sea_count(),
        "world map generation complete"
    );
    Ok(())
}
