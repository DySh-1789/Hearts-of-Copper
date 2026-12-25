use anyhow::Result;
use geo::Point as GeoPoint;
use image::RgbImage;
use imageproc::drawing::draw_filled_rect_mut;
use imageproc::rect::Rect;
use tracing::info;
use voronoice::{BoundingBox, Point, VoronoiBuilder};

/// Target dimensions for the Miller-projected province bitmap.
pub const MAP_WIDTH: u32 = 8192;
pub const MAP_HEIGHT: u32 = 3584;

/// Verifies that the map-generation toolchain crates link and operate cleanly.
fn smoke_check_pipeline() -> Result<usize> {
    let sites = vec![
        Point { x: 10.0, y: 10.0 },
        Point { x: 50.0, y: 15.0 },
        Point { x: 30.0, y: 50.0 },
        Point { x: 80.0, y: 60.0 },
    ];
    let bbox = BoundingBox::new(Point { x: 50.0, y: 50.0 }, 100.0, 100.0);
    let voronoi = VoronoiBuilder::default()
        .set_sites(sites)
        .set_bounding_box(bbox)
        .build()
        .ok_or_else(|| anyhow::anyhow!("failed to build smoke-test Voronoi diagram"))?;

    let mut img = RgbImage::new(64, 64);
    draw_filled_rect_mut(
        &mut img,
        Rect::at(0, 0).of_size(16, 16),
        image::Rgb([12, 34, 56]),
    );
    let _centroid = GeoPoint::new(13.405_f64, 52.52_f64);
    let _shape_type = shapefile::ShapeType::Polygon;

    Ok(voronoi.iter_cells().count())
}

fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .init();

    let cell_count = smoke_check_pipeline()?;
    info!(
        width = MAP_WIDTH,
        height = MAP_HEIGHT,
        smoke_cells = cell_count,
        "hoc_tools map generator skeleton ready (Milestone 2 will add Natural Earth + CShapes ingestion)"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pipeline_smoke_check_succeeds() {
        assert_eq!(smoke_check_pipeline().expect("smoke check"), 4);
    }
}
