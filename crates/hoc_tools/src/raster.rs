/// Scanline even-odd polygon rasterizer operating on projected pixel-space rings.
/// Correctly handles multipolygons and interior holes.
pub fn fill_rings_even_odd(
    rings: &[Vec<(f64, f64)>],
    width: u32,
    height: u32,
    mut plot: impl FnMut(u32, u32),
) {
    if rings.is_empty() || width == 0 || height == 0 {
        return;
    }

    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for ring in rings {
        for &(_, y) in ring {
            if y < min_y {
                min_y = y;
            }
            if y > max_y {
                max_y = y;
            }
        }
    }

    if !min_y.is_finite() || !max_y.is_finite() {
        return;
    }

    let y_start = min_y.floor().max(0.0) as i32;
    let y_end = max_y.ceil().min(f64::from(height) - 1.0) as i32;
    if y_start > y_end {
        return;
    }

    let mut intersections: Vec<f64> = Vec::with_capacity(64);
    let w_f = f64::from(width);

    for yi in y_start..=y_end {
        let sy = f64::from(yi) + 0.5;
        intersections.clear();

        for ring in rings {
            let n = ring.len();
            if n < 3 {
                continue;
            }
            let mut prev = ring[n - 1];
            for &curr in ring {
                let (x0, y0) = prev;
                let (x1, y1) = curr;
                prev = curr;

                // Ignore edges spanning the antimeridian wrap (> 60% of map width) to avoid horizontal bands.
                if (x1 - x0).abs() > w_f * 0.6 {
                    continue;
                }

                let straddles = (y0 <= sy && y1 > sy) || (y1 <= sy && y0 > sy);
                if straddles {
                    let t = (sy - y0) / (y1 - y0);
                    intersections.push(x0 + t * (x1 - x0));
                }
            }
        }

        if intersections.len() < 2 {
            continue;
        }
        intersections.sort_by(f64::total_cmp);

        let y = yi as u32;
        for pair in intersections.as_chunks::<2>().0 {
            let x_start = pair[0].ceil().max(0.0) as i32;
            let x_end = (pair[1].floor().min(f64::from(width) - 1.0)) as i32;
            if x_start <= x_end {
                for xi in x_start..=x_end {
                    plot(xi as u32, y);
                }
            }
        }
    }
}

/// Same as `fill_rings_even_odd`, clipped to a sub-rectangle `[bx0..=bx1, by0..=by1]`.
pub fn fill_rings_clipped(
    rings: &[Vec<(f64, f64)>],
    map_width: u32,
    bx0: u32,
    by0: u32,
    bx1: u32,
    by1: u32,
    mut plot: impl FnMut(u32, u32),
) {
    if rings.is_empty() || bx0 > bx1 || by0 > by1 {
        return;
    }

    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for ring in rings {
        for &(_, y) in ring {
            if y < min_y {
                min_y = y;
            }
            if y > max_y {
                max_y = y;
            }
        }
    }

    if !min_y.is_finite() || !max_y.is_finite() {
        return;
    }

    let y_start = min_y.floor().max(f64::from(by0)) as i32;
    let y_end = max_y.ceil().min(f64::from(by1)) as i32;
    if y_start > y_end {
        return;
    }

    let mut intersections: Vec<f64> = Vec::with_capacity(32);
    let w_f = f64::from(map_width);

    for yi in y_start..=y_end {
        let sy = f64::from(yi) + 0.5;
        intersections.clear();

        for ring in rings {
            let n = ring.len();
            if n < 3 {
                continue;
            }
            let mut prev = ring[n - 1];
            for &curr in ring {
                let (x0, y0) = prev;
                let (x1, y1) = curr;
                prev = curr;

                if (x1 - x0).abs() > w_f * 0.6 {
                    continue;
                }

                if (y0 <= sy && y1 > sy) || (y1 <= sy && y0 > sy) {
                    let t = (sy - y0) / (y1 - y0);
                    intersections.push(x0 + t * (x1 - x0));
                }
            }
        }

        if intersections.len() < 2 {
            continue;
        }
        intersections.sort_by(f64::total_cmp);

        let y = yi as u32;
        for pair in intersections.as_chunks::<2>().0 {
            let x_start = pair[0].ceil().max(f64::from(bx0)) as i32;
            let x_end = pair[1].floor().min(f64::from(bx1)) as i32;
            if x_start <= x_end {
                for xi in x_start..=x_end {
                    plot(xi as u32, y);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_square_with_hole() {
        let outer = vec![(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
        let inner = vec![(3.0, 3.0), (7.0, 3.0), (7.0, 7.0), (3.0, 7.0)];
        let mut count = 0usize;
        let mut center_filled = false;
        fill_rings_even_odd(&[outer, inner], 16, 16, |x, y| {
            count += 1;
            if x == 5 && y == 5 {
                center_filled = true;
            }
        });
        assert!(!center_filled);
        // 6 full rows (0..=2, 7..=9) of 11 px + 4 split rows (3..=6) of (0..=3, 7..=10) = 66 + 32 = 98.
        assert_eq!(count, 98);
    }
}
