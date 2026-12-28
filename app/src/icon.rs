//! The icon of Clipper, drawn by the app for its windows and the tray, and by `build.rs` for the
//! files of the programs. Only the standard library, as `build.rs` has no other.
//! `assets/icon.svg` is the same picture for the README.

/// Film as a mark: a dim past that comes in over the left edge, and the bright piece cut off its
/// end. On a black tile, to show on a light taskbar as well as a dark one. RGBA, `size` pixels wide
/// and tall.
pub fn draw(size: u32) -> Vec<u8> {
    let scale = size as f32 / 64.0;
    // On whole pixels, or the edges would be a blur when it is small. As far from the bottom as from
    // the top, which rounding each by itself would not keep.
    let place = |x0: f32, x1: f32, top: f32, r: f32| {
        let top = (top * scale).round();
        [(x0 * scale).round(), top, (x1 * scale).round(), size as f32 - top, r * scale]
    };
    // A hole in the upper row; the lower row is its reflection.
    let hole = |x: f32, top: f32| [x, top, x + 4.0, top + 4.0].map(|v| (v * scale).round());
    let (tile, past, kept) = (place(0.0, 64.0, 0.0, 16.0), place(-8.0, 24.0, 20.0, 4.0), place(28.0, 56.0, 12.0, 5.0));
    let past_holes = [0.0, 8.0, 16.0].map(|x| hole(x, 24.0));
    let kept_holes = [32.0, 40.0, 48.0].map(|x| hole(x, 16.0));
    let film = |x: u32, y: u32, piece: [f32; 5], holes: &[[f32; 4]]| {
        let upper = y.min(size - 1 - y);
        let open = holes.iter().map(|&[x0, y0, x1, y1]| cover(x, upper, [x0, y0, x1, y1, 1.2 * scale])).fold(0.0, f32::max);
        cover(x, y, piece) * (1.0 - open)
    };
    let mut pixels = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let v = 11.0 + (film(x, y, past, &past_holes) * 0.42).max(film(x, y, kept, &kept_holes)) * 234.0;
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
