//! The icon of Clipper, drawn by the app for its windows and the tray, and by `build.rs` for the
//! files of the programs. Only the standard library, as `build.rs` has no other.
//! `assets/icon.svg` is the same picture for the README.

/// The timeline bar as a mark: a dim past and a bright end. On a black tile, to show on a light
/// taskbar as well as a dark one. RGBA, `size` pixels wide and tall.
pub fn draw(size: u32) -> Vec<u8> {
    let scale = size as f32 / 64.0;
    // On whole pixels, or the edges of the bars would be a blur when it is small. As far from the
    // bottom as from the top, which rounding each by itself would not keep.
    let place = |x0: f32, x1: f32, top: f32, r: f32| {
        let top = (top * scale).round();
        [(x0 * scale).round(), top, (x1 * scale).round(), size as f32 - top, r * scale]
    };
    let (tile, past, kept) = (place(0.0, 64.0, 0.0, 16.0), place(11.0, 27.0, 26.0, 6.0), place(31.0, 53.0, 18.0, 7.0));
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let v = 11.0 + (cover(x, y, past) * 0.42).max(cover(x, y, kept)) * 234.0;
            pixels.extend([v as u8, v as u8, v as u8, (cover(x, y, tile) * 255.0) as u8]);
        }
    }
    pixels
}

/// How much of a pixel is inside of a rectangle with round corners: left, top, right, bottom, radius.
fn cover(x: u32, y: u32, [x0, y0, x1, y1, r]: [f32; 5]) -> f32 {
    // Four times finer than a pixel, for smooth edges.
    let hits = (0..16u8).filter(|i| {
        let (px, py) = (x as f32 + f32::from(i % 4) / 4.0 + 0.125, y as f32 + f32::from(i / 4) / 4.0 + 0.125);
        let (dx, dy) = ((x0 + r - px).max(px - x1 + r).max(0.0), (y0 + r - py).max(py - y1 + r).max(0.0));
        dx * dx + dy * dy <= r * r
    });
    hits.count() as f32 / 16.0
}
