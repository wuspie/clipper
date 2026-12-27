//! The small grey pictures the recorder takes now and then: laid along the buffer in the save
//! window, and one of them kept as the face of each clip.
use std::fs;
use std::path::{Path, PathBuf};

use cpui::Bitmap;

use crate::config::base;

const W: usize = 128;
const H: usize = 72;
/// How many times larger the recorder makes them.
const FINE: usize = 2;
/// The size they come in.
pub const COMES: (usize, usize) = (W * FINE, H * FINE);

#[derive(Clone)]
pub struct Frame {
    /// Seconds before the mark.
    pub ago: f64,
    grey: Vec<u8>,
    /// The same, as large as it came.
    large: Vec<u8>,
}

impl Frame {
    /// From the recorder, which writes the pixels in hexadecimal.
    pub fn new(ago: f64, hex: &str) -> Option<Frame> {
        let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
        let grey: Option<Vec<u8>> = hex.as_bytes().chunks(2).map(|c| Some(digit(c[0])? << 4 | digit(*c.get(1)?)?)).collect();
        grey.filter(|g| g.len() == W * H * FINE * FINE).map(|large| Frame::of(ago, large))
    }

    /// Of `COMES` pixels.
    pub fn of(ago: f64, large: Vec<u8>) -> Frame {
        let small = |i: usize| {
            let (x, y) = (i % W * FINE, i / W * FINE);
            let sum: usize = (0..FINE * FINE).map(|j| usize::from(large[(y + j / FINE) * W * FINE + x + j % FINE])).sum();
            (sum / (FINE * FINE)) as u8
        };
        Frame { ago, grey: (0..W * H).map(small).collect(), large }
    }

    /// How much there is to see: nothing in an even picture.
    fn contrast(&self) -> f64 {
        let n = self.grey.len() as f64;
        let mean = self.grey.iter().map(|v| f64::from(*v)).sum::<f64>() / n;
        self.grey.iter().map(|v| (f64::from(*v) - mean).powi(2)).sum::<f64>() / n
    }
}

/// How much brighter to show pictures, so that a dark game or desktop can be made out: their
/// brightest parts, but for a few pixels, become light.
fn gain<'a>(greys: impl Iterator<Item = &'a [u8]>) -> f32 {
    let mut counts = [0usize; 256];
    greys.flatten().for_each(|v| counts[usize::from(*v)] += 1);
    let few = counts.iter().sum::<usize>() / 50;
    let mut above = 0;
    let light = (0..256).rev().find(|v| {
        above += counts[*v];
        above > few
    });
    (215.0 / light.unwrap_or(255).max(1) as f32).clamp(1.0, 2.4)
}

/// How much of the pixel at `x`, `y` is inside a box of `w` by `h` with corners of `r`.
fn inside(x: usize, y: usize, w: usize, h: usize, r: f32) -> f32 {
    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
    let (dx, dy) = ((r - px).max(px - w as f32 + r).max(0.0), (r - py).max(py - h as f32 + r).max(0.0));
    (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0)
}

fn bitmap(w: usize, h: usize, radius: f32, grey: impl Fn(usize, usize) -> u8) -> Option<Bitmap> {
    let mut pixels = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let v = grey(x, y);
            pixels.extend([v, v, v, (inside(x, y, w, h, radius) * 255.0) as u8]);
        }
    }
    Bitmap::from_rgba(w as u32, h as u32, pixels)
}

/// Of the corners of the strip.
pub const RADIUS: f32 = 9.0;

/// How many pictures there are in a strip for a place `w` by `h`.
pub fn cells(w: f32, h: f32) -> usize {
    ((w * 2.0) as usize * H / ((h * 2.0) as usize * W)).max(1)
}

/// The buffer as a strip of pictures, its start on the left, for a place `w` by `h`.
pub fn strip(frames: &[Frame], secs: f64, w: f32, h: f32) -> Option<Bitmap> {
    if frames.is_empty() || secs <= 0.0 {
        return None;
    }
    let cells = cells(w, h);
    // Twice as fine, for screens of a higher scale.
    let (w, h) = ((w * 2.0) as usize, (h * 2.0) as usize);
    let shown: Vec<&Frame> = (0..cells)
        .filter_map(|i| {
            let ago = secs * (1.0 - (i as f64 + 0.5) / cells as f64);
            nearest(frames, ago).map(|i| &frames[i])
        })
        .collect();
    let gain = gain(shown.iter().map(|f| &f.grey[..]));
    bitmap(w, h, RADIUS * 2.0, |x, y| {
        let at = x as f32 * cells as f32 / w as f32;
        let cell = (at as usize).min(cells - 1);
        let (u, v) = ((at - cell as f32) * (W - 1) as f32, y as f32 * (H - 1) as f32 / h as f32);
        let (u0, v0) = (u as usize, v as usize);
        let (fu, fv) = (u - u0 as f32, v - v0 as f32);
        let get = |x: usize, y: usize| f32::from(shown[cell].grey[y.min(H - 1) * W + x.min(W - 1)]);
        let top = get(u0, v0) * (1.0 - fu) + get(u0 + 1, v0) * fu;
        let bottom = get(u0, v0 + 1) * (1.0 - fu) + get(u0 + 1, v0 + 1) * fu;
        ((top * (1.0 - fv) + bottom * fv) * gain) as u8
    })
}

/// Which of `frames` shows what was there `ago`.
pub fn nearest(frames: &[Frame], ago: f64) -> Option<usize> {
    (0..frames.len()).min_by(|a, b| (frames[*a].ago - ago).abs().total_cmp(&(frames[*b].ago - ago).abs()))
}

/// One of `frames` to look at closely, as bright as it is in the strip.
pub fn large(frames: &[Frame], which: usize) -> Option<Bitmap> {
    let gain = gain(frames.iter().map(|f| &f.grey[..]));
    let grey = &frames.get(which)?.large;
    bitmap(W * FINE, H * FINE, 12.0, |x, y| (f32::from(grey[y * W * FINE + x]) * gain) as u8)
}

/// A picture of any size, as bright as `frames` are in their strip.
pub fn picture(frames: &[Frame], (w, h): (usize, usize), grey: &[u8]) -> Option<Bitmap> {
    let gain = if frames.is_empty() { gain(std::iter::once(grey)) } else { gain(frames.iter().map(|f| &f.grey[..])) };
    (grey.len() == w * h).then(|| bitmap(w, h, 12.0, |x, y| (f32::from(grey[y * w + x]) * gain) as u8))?
}

/// The picture to know a clip of the last `secs` by: the richest of the last moments, which are
/// what it was saved for.
pub fn face(frames: &[Frame], secs: f64) -> Option<Vec<u8>> {
    let recent = frames.iter().filter(|f| f.ago <= secs.min(15.0));
    let best = recent.max_by(|a, b| a.contrast().total_cmp(&b.contrast()));
    best.or_else(|| frames.iter().min_by(|a, b| a.ago.total_cmp(&b.ago))).map(|f| f.grey.clone())
}

/// Where the face of the clip at `path` is kept.
fn face_file(path: &Path) -> PathBuf {
    let hash = path.to_string_lossy().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    base().join("thumbs").join(format!("{hash:016x}.grey"))
}

pub fn save_face(path: &Path, grey: &[u8]) -> std::io::Result<()> {
    let file = face_file(path);
    fs::create_dir_all(base().join("thumbs"))?;
    fs::write(file, grey)
}

pub fn drop_face(path: &Path) {
    let _ = fs::remove_file(face_file(path));
}

/// For a clip that is now at `new`.
pub fn move_face(old: &Path, new: &Path) {
    // Only a picture for the list.
    let _ = fs::rename(face_file(old), face_file(new));
}

/// Gives the clip at `new` the face of the one at `old`.
pub fn copy_face(old: &Path, new: &Path) {
    // Only a picture for the list.
    let _ = fs::copy(face_file(old), face_file(new));
}

pub fn load_face(path: &Path) -> Option<Bitmap> {
    fs::read(face_file(path)).ok().and_then(|g| face_bitmap(&g))
}

pub fn face_bitmap(grey: &[u8]) -> Option<Bitmap> {
    if grey.len() != W * H {
        return None;
    }
    let gain = gain(std::iter::once(grey));
    bitmap(W, H, 14.0, |x, y| (f32::from(grey[y * W + x]) * gain) as u8)
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A made-up scene that differs from one moment to the next.
    pub fn scene(ago: f64) -> Frame {
        let grey = (0..W * H * FINE * FINE).map(|i| {
            let half = FINE as f64;
            let (x, y) = ((i % (W * FINE)) as f64 / half - 64.0 - (ago * 0.37).sin() * 30.0, (i / (W * FINE)) as f64 / half);
            let hill = 38.0 + (x * 0.06 + ago).sin() * 9.0 + (x * 0.13).cos() * 4.0;
            if y > hill { (40.0 + (x * 3.0 + y * 5.0).sin() * 14.0) as u8 } else { (190.0 - y * 1.6 - ago * 0.15) as u8 }
        });
        Frame::of(ago, grey.collect())
    }

    #[test]
    fn pictures_come_and_go() {
        assert!(Frame::new(1.0, "00ff").is_none() && Frame::new(1.0, "zz").is_none());
        let f = Frame::new(1.0, &"0a".repeat(W * H * FINE * FINE)).unwrap();
        assert_eq!((f.grey[0], f.contrast()), (10, 0.0));
        let frames = [scene(60.0), f];
        assert_eq!(strip(&frames, 60.0, 640.0, 28.0).unwrap().size(), (1280, 56));
        // The even one is no face while there is a better one in the clip, but the clip is short.
        assert_eq!(face(&frames, 60.0).unwrap()[0], 10);
        assert!(strip(&[], 60.0, 640.0, 28.0).is_none() && face(&[], 5.0).is_none());
    }
}
