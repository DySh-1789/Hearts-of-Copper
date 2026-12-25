use std::f64::consts::PI;

/// Target pixel dimensions for the world province bitmap.
pub const MAP_WIDTH: u32 = 8192;
pub const MAP_HEIGHT: u32 = 3584;

/// Southern latitude cutoff (omits empty Antarctica to preserve HoI-style framing).
pub const LAT_MIN_DEG: f64 = -57.0;

/// Miller cylindrical projection parameters matched exactly to `MAP_WIDTH x MAP_HEIGHT`.
#[derive(Debug, Clone, Copy)]
pub struct MillerProjection {
    pub width: u32,
    pub height: u32,
    pub y_min: f64,
    pub y_max: f64,
}

impl MillerProjection {
    pub fn world(width: u32, height: u32) -> Self {
        let y_min = miller_y(LAT_MIN_DEG.to_radians());
        // Keep exact isotropic Miller scale (x spans 2*PI radians).
        let y_span = (2.0 * PI) * (f64::from(height) / f64::from(width));
        Self {
            width,
            height,
            y_min,
            y_max: y_min + y_span,
        }
    }

    /// Projects geographic `(lon_deg, lat_deg)` into pixel coordinates `(px, py)` (top-down).
    pub fn project(&self, lon_deg: f64, lat_deg: f64) -> (f64, f64) {
        let x = ((lon_deg + 180.0) / 360.0) * f64::from(self.width);
        let clamped_lat = lat_deg.clamp(-85.0, 85.0);
        let my = miller_y(clamped_lat.to_radians());
        let y = ((self.y_max - my) / (self.y_max - self.y_min)) * f64::from(self.height);
        (x, y)
    }

    /// Inverts pixel coordinates `(px, py)` back into `(lon_deg, lat_deg)`.
    pub fn unproject(&self, px: f64, py: f64) -> (f64, f64) {
        let lon_deg = (px / f64::from(self.width)) * 360.0 - 180.0;
        let my = self.y_max - (py / f64::from(self.height)) * (self.y_max - self.y_min);
        let lat_rad = 2.5 * ((0.8 * my).exp().atan() - PI * 0.25);
        (lon_deg, lat_rad.to_degrees())
    }
}

#[inline]
fn miller_y(lat_rad: f64) -> f64 {
    1.25 * (PI * 0.25 + 0.4 * lat_rad).tan().ln()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_berlin_and_tokyo() {
        let proj = MillerProjection::world(MAP_WIDTH, MAP_HEIGHT);
        for (lon, lat) in [
            (13.405, 52.52),
            (139.69, 35.69),
            (-77.04, 38.90),
            (0.0, 0.0),
        ] {
            let (px, py) = proj.project(lon, lat);
            let (lon2, lat2) = proj.unproject(px, py);
            assert!((lon - lon2).abs() < 1e-6);
            assert!((lat - lat2).abs() < 1e-6);
        }
    }

    #[test]
    fn top_latitude_includes_northern_siberia_and_scandinavia() {
        let proj = MillerProjection::world(MAP_WIDTH, MAP_HEIGHT);
        let (_, lat_top) = proj.unproject(0.0, 0.0);
        assert!(
            lat_top > 74.0,
            "expected northern framing > 74N, got {lat_top}"
        );
    }
}
