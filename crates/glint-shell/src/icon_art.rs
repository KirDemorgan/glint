//! The app mark, drawn analytically. Plain arithmetic with no dependencies, so the build script
//! can include this file to bake the executable's icon.

/// The app mark: a blue rounded tile with a white viewfinder, as straight-alpha BGRA rows,
/// top row first. Drawn analytically so it stays crisp at any tray size.
#[must_use]
pub fn app_icon_pixels(size: u32) -> Vec<u8> {
    let edge = f64::from(size);
    let radius = edge * 0.24;
    let stroke = (edge * 0.085).max(1.0);
    let inset = edge * 0.27;
    let arm = edge * 0.16;
    let dot = (edge * 0.075).max(1.5);
    let center = edge / 2.0;

    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let tile = coverage(rounded_box(px - center, py - center, center, radius));
            let t = py / edge;
            let blue = mix([255.0, 132.0, 10.0], [230.0, 92.0, 94.0], t);
            let mark = coverage(viewfinder(px, py, edge, inset, arm, stroke))
                .max(coverage(((px - center).hypot(py - center)) - dot));
            let color = mix(blue, [255.0; 3], mark);
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "channels are clamped to 0..=255"
            )]
            let byte = |v: f64| v.round().clamp(0.0, 255.0) as u8;
            pixels.extend_from_slice(&[
                byte(color[0]),
                byte(color[1]),
                byte(color[2]),
                byte(tile * 255.0),
            ]);
        }
    }
    pixels
}

/// Signed distance to a centred rounded square of half-size `half`.
fn rounded_box(x: f64, y: f64, half: f64, radius: f64) -> f64 {
    let qx = x.abs() - half + radius;
    let qy = y.abs() - half + radius;
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - radius
}

/// Distance to the four L-shaped corner brackets of the viewfinder.
fn viewfinder(px: f64, py: f64, side: f64, inset: f64, arm: f64, stroke: f64) -> f64 {
    let (lo, hi) = (inset, side - inset);
    let corners = [
        (lo, lo, 1.0, 1.0),
        (hi, lo, -1.0, 1.0),
        (lo, hi, 1.0, -1.0),
        (hi, hi, -1.0, -1.0),
    ];
    corners
        .iter()
        .map(|&(cx, cy, dx, dy)| {
            let horizontal = segment(px, py, cx, cy, cx + dx * arm, cy);
            let vertical = segment(px, py, cx, cy, cx, cy + dy * arm);
            horizontal.min(vertical) - stroke / 2.0
        })
        .fold(f64::INFINITY, f64::min)
}

fn segment(px: f64, py: f64, ax: f64, ay: f64, bx: f64, by: f64) -> f64 {
    let (vx, vy) = (bx - ax, by - ay);
    let t = (((px - ax) * vx + (py - ay) * vy) / (vx * vx + vy * vy)).clamp(0.0, 1.0);
    (px - ax - vx * t).hypot(py - ay - vy * t)
}

fn coverage(distance: f64) -> f64 {
    (0.5 - distance).clamp(0.0, 1.0)
}

fn mix(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
