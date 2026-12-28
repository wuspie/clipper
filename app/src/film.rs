//! The small pictures the recorder takes now and then: laid along the buffer in the save window. And
//! the face of each clip: one picture out of its file, shown small in the list and large when the
//! clip is unfolded.
//!
//! All of them come and are kept in YUV 4:2:0, as `recorder/src/frames.rs` tells, so whether they are
//! shown in colour is chosen each time they are drawn.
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
/// How many times larger than in the list a face is kept, and its size.
const FACE_FINE: usize = 4;
pub const FACE: (usize, usize) = (W * FACE_FINE, H * FACE_FINE);

/// The bytes of a picture of `size` in YUV 4:2:0.
pub const fn bytes((w, h): (usize, usize)) -> usize {
    w * h * 3 / 2
}

/// A picture whose sides are even.
#[derive(Clone, Copy)]
struct Yuv<'a> {
    size: (usize, usize),
    bright: &'a [u8],
    /// The blue and the red difference, at half the size. Faces of older versions have none.
    color: Option<(&'a [u8], &'a [u8])>,
}

impl<'a> Yuv<'a> {
    fn new(all: &'a [u8], size: (usize, usize)) -> Option<Yuv<'a>> {
        let (bright, rest) = all.split_at_checked(size.0 * size.1)?;
        let color = (!rest.is_empty()).then(|| rest.split_at(rest.len() / 2));
        (rest.is_empty() || all.len() == bytes(size)).then_some(Yuv { size, bright, color })
    }

    /// The same picture, `fine` times smaller.
    fn small(&self, fine: usize) -> Vec<u8> {
        let mut out = small(self.bright, self.size.0, fine);
        if let Some((blue, red)) = self.color {
            out.extend(small(blue, self.size.0 / 2, fine));
            out.extend(small(red, self.size.0 / 2, fine));
        }
        out
    }

    /// Red, green and blue at a place that may be between pixels, `gain` times brighter.
    fn at(&self, x: f32, y: f32, gain: f32, color: bool) -> [u8; 3] {
        let (w, h) = self.size;
        let bright = between(self.bright, (w, h), x, y);
        let Some((blue, red)) = self.color.filter(|_| color) else { return [(bright * gain) as u8; 3] };
        // Each pixel of these is in the middle of four.
        let of = |plane: &[u8]| between(plane, (w / 2, h / 2), x / 2.0 - 0.25, y / 2.0 - 0.25) - 128.0;
        let (blue, red) = (of(blue), of(red));
        [bright + 1.5748 * red, bright - 0.1873 * blue - 0.4681 * red, bright + 1.8556 * blue].map(|v| (v * gain) as u8)
    }
}

/// What a plane has at a place between its pixels.
fn between(plane: &[u8], (w, h): (usize, usize), x: f32, y: f32) -> f32 {
    let (x, y) = (x.max(0.0), y.max(0.0));
    let (x0, y0) = (x as usize, y as usize);
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let get = |x: usize, y: usize| f32::from(plane[y.min(h - 1) * w + x.min(w - 1)]);
    let top = get(x0, y0) * (1.0 - fx) + get(x0 + 1, y0) * fx;
    let bottom = get(x0, y0 + 1) * (1.0 - fx) + get(x0 + 1, y0 + 1) * fx;
    top * (1.0 - fy) + bottom * fy
}

/// A plane `w` wide, `fine` times smaller.
fn small(plane: &[u8], w: usize, fine: usize) -> Vec<u8> {
    let (to_w, to_h) = (w / fine, plane.len() / w / fine);
    let mean = |i: usize| {
        let (x, y) = (i % to_w * fine, i / to_w * fine);
        let sum: usize = (0..fine * fine).map(|j| usize::from(plane[(y + j / fine) * w + x + j % fine])).sum();
        (sum / (fine * fine)) as u8
    };
    (0..to_w * to_h).map(mean).collect()
}

#[derive(Clone)]
pub struct Frame {
    /// Seconds before the mark.
    pub ago: f64,
    small: Vec<u8>,
    /// The same, as large as it came.
    large: Vec<u8>,
}

impl Frame {
    /// From the recorder, which writes the bytes in hexadecimal.
    pub fn new(ago: f64, hex: &str) -> Option<Frame> {
        let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
        let all: Option<Vec<u8>> = hex.as_bytes().chunks(2).map(|c| Some(digit(c[0])? << 4 | digit(*c.get(1)?)?)).collect();
        Frame::of(ago, all?)
    }

    /// Of a picture as large as `COMES`.
    pub fn of(ago: f64, large: Vec<u8>) -> Option<Frame> {
        let small = Yuv::new(&large, COMES).filter(|p| p.color.is_some())?.small(FINE);
        Some(Frame { ago, small, large })
    }

    fn bright(&self) -> &[u8] {
        &self.small[..W * H]
    }
}

/// How much there is to see: nothing in an even picture.
fn contrast(grey: &[u8]) -> f64 {
    let n = grey.len() as f64;
    let mean = grey.iter().map(|v| f64::from(*v)).sum::<f64>() / n;
    grey.iter().map(|v| (f64::from(*v) - mean).powi(2)).sum::<f64>() / n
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
    if r <= 0.0 {
        return 1.0;
    }
    let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
    let (dx, dy) = ((r - px).max(px - w as f32 + r).max(0.0), (r - py).max(py - h as f32 + r).max(0.0));
    (r - (dx * dx + dy * dy).sqrt() + 0.5).clamp(0.0, 1.0)
}

fn bitmap(w: usize, h: usize, radius: f32, color: impl Fn(usize, usize) -> [u8; 3]) -> Option<Bitmap> {
    let mut pixels = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let [r, g, b] = color(x, y);
            pixels.extend([r, g, b, (inside(x, y, w, h, radius) * 255.0) as u8]);
        }
    }
    Bitmap::from_rgba(w as u32, h as u32, pixels)
}

/// How many pictures there are in a strip for a place `w` by `h`.
pub fn cells(w: f32, h: f32) -> usize {
    ((w * 2.0) as usize * H / ((h * 2.0) as usize * W)).max(1)
}

/// The buffer as a strip of pictures with dark lines between them, its start on the left, for a
/// place `w` by `h`.
pub fn strip(frames: &[Frame], secs: f64, w: f32, h: f32, color: bool) -> Option<Bitmap> {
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
    let gain = gain(shown.iter().map(|f| f.bright()));
    let shown: Vec<Yuv<'_>> = shown.iter().filter_map(|f| Yuv::new(&f.small, (W, H))).collect();
    bitmap(w, h, 0.0, |x, y| {
        let at = x as f32 * cells as f32 / w as f32;
        let cell = (at as usize).min(cells - 1);
        let line = (at - at.round()).abs() * w as f32 / cells as f32;
        if line < 1.5 && (1..cells).contains(&(at.round() as usize)) {
            return [11; 3];
        }
        shown[cell].at((at - cell as f32) * (W - 1) as f32, y as f32 * (H - 1) as f32 / h as f32, gain, color)
    })
}

/// Which of `frames` shows what was there `ago`.
pub fn nearest(frames: &[Frame], ago: f64) -> Option<usize> {
    (0..frames.len()).min_by(|a, b| (frames[*a].ago - ago).abs().total_cmp(&(frames[*b].ago - ago).abs()))
}

/// One of `frames` to look at closely, as bright as it is in the strip.
pub fn large(frames: &[Frame], which: usize, color: bool) -> Option<Bitmap> {
    picture(frames, COMES, &frames.get(which)?.large, CORNERS, color)
}

/// Of the corners of a large picture, in its pixels.
const CORNERS: f32 = 12.0;

/// A picture of any size with corners of `radius`, as bright as `frames` are in their strip.
pub fn picture(frames: &[Frame], size: (usize, usize), all: &[u8], radius: f32, color: bool) -> Option<Bitmap> {
    let picture = Yuv::new(all, size)?;
    let gain = if frames.is_empty() { gain(std::iter::once(picture.bright)) } else { gain(frames.iter().map(Frame::bright)) };
    bitmap(size.0, size.1, radius, |x, y| picture.at(x as f32, y as f32, gain, color))
}

/// The moments of a clip of `secs` its face is chosen from: the last ones, which are what it was
/// saved for.
pub fn moments(secs: f64) -> Vec<f64> {
    let last: Vec<f64> = [1.0, 4.0, 7.0, 10.0, 13.0].iter().map(|ago| secs - ago).filter(|at| *at >= 0.0).collect();
    if last.is_empty() { vec![secs / 2.0] } else { last }
}

/// The picture to know a clip by, of those as large as a face.
pub fn richest(pictures: impl Iterator<Item = Vec<u8>>) -> Option<Vec<u8>> {
    let bright = |p: &Vec<u8>| contrast(&p[..FACE.0 * FACE.1]);
    pictures.max_by(|a, b| bright(a).total_cmp(&bright(b)))
}

/// Where the face of the clip at `path` is kept. Older versions kept only the brightness, which the
/// name is from.
fn face_file(path: &Path) -> PathBuf {
    let hash = path.to_string_lossy().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    base().join("thumbs").join(format!("{hash:016x}.grey"))
}

pub fn save_face(path: &Path, face: &[u8]) -> std::io::Result<()> {
    let file = face_file(path);
    fs::create_dir_all(base().join("thumbs"))?;
    fs::write(file, face)
}

pub fn drop_face(path: &Path) {
    let _ = fs::remove_file(face_file(path));
}

/// For a clip that is now at `new`.
pub fn move_face(old: &Path, new: &Path) {
    // Only a picture for the list.
    let _ = fs::rename(face_file(old), face_file(new));
}

/// Whether the face of a clip is of an older version and lacks what is to be shown: its `color`, or
/// the `large` size.
pub fn is_old(path: &Path, color: bool, large: bool) -> bool {
    fs::metadata(face_file(path)).is_ok_and(|m| match m.len() as usize {
        n if n == W * H => color || large,
        n => color && n == FACE.0 * FACE.1,
    })
}

/// The face of a clip for the list. Those of older versions may have only the size for that.
pub fn load_face(path: &Path, color: bool) -> Option<Bitmap> {
    let mut face = fs::read(face_file(path)).ok()?;
    if face.len() != W * H {
        face = Yuv::new(&face, FACE)?.small(FACE_FINE);
    }
    let face = Yuv::new(&face, (W, H))?;
    let gain = gain(std::iter::once(face.bright));
    bitmap(W, H, 14.0, |x, y| face.at(x as f32, y as f32, gain, color))
}

/// The corners of a face that is shown on a card, which is smaller than one unfolded.
const CARD_CORNERS: f32 = 20.0;

/// The face of a clip for a card. A small one of an older version is better than none.
pub fn load_card(path: &Path, color: bool) -> Option<Bitmap> {
    let face = fs::read(face_file(path)).ok()?;
    picture(&[], FACE, &face, CARD_CORNERS, color).or_else(|| load_face(path, color))
}

/// The same picture as large as it is kept, and as bright.
pub fn load_large(path: &Path, color: bool) -> Option<Bitmap> {
    fs::read(face_file(path)).ok().and_then(|face| picture(&[], FACE, &face, CORNERS, color))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A made-up scene that differs from one moment to the next: green hills under a blue sky.
    pub fn scene(ago: f64) -> Frame {
        let hill = |i: usize, w: usize, fine: f64| {
            let (x, y) = ((i % w) as f64 / fine - 64.0 - (ago * 0.37).sin() * 30.0, (i / w) as f64 / fine);
            (x, y, y > 38.0 + (x * 0.06 + ago).sin() * 9.0 + (x * 0.13).cos() * 4.0)
        };
        let (w, h, fine) = (W * FINE, H * FINE, FINE as f64);
        let bright = (0..w * h).map(|i| match hill(i, w, fine) {
            (x, y, true) => (40.0 + (x * 3.0 + y * 5.0).sin() * 14.0) as u8,
            (_, y, false) => (190.0 - y * 1.6 - ago * 0.15) as u8,
        });
        let half = |land: u8, sky: u8| (0..w * h / 4).map(move |i| if hill(i, w / 2, fine / 2.0).2 { land } else { sky });
        Frame::of(ago, bright.chain(half(116, 160)).chain(half(116, 108)).collect()).unwrap()
    }

    #[test]
    fn pictures_come_and_go() {
        assert!(Frame::new(1.0, "00ff").is_none() && Frame::new(1.0, "zz").is_none());
        // Brightness alone is not what the recorder sends.
        assert!(Frame::new(1.0, &"0a".repeat(COMES.0 * COMES.1)).is_none());
        let f = Frame::new(1.0, &"0a".repeat(bytes(COMES))).unwrap();
        assert_eq!((f.bright()[0], f.bright().len(), contrast(f.bright())), (10, W * H, 0.0));
        let frames = [scene(60.0), f];
        assert_eq!(strip(&frames, 60.0, 640.0, 28.0, true).unwrap().size(), (1280, 56));
        assert!(strip(&[], 60.0, 640.0, 28.0, true).is_none());
        // With square corners it is solid everywhere.
        assert_eq!((inside(0, 0, 8, 8, 0.0), inside(4, 4, 8, 8, 0.0), inside(0, 0, 8, 8, 4.0)), (1.0, 1.0, 0.0));
    }

    #[test]
    fn colour_is_shown_only_when_it_is_asked_for() {
        // Red of BT.709, and grey.
        let all = [[54; 4], [128; 4]].concat().into_iter().chain([99, 128, 255, 128]).collect::<Vec<u8>>();
        let p = Yuv::new(&all, (4, 2)).unwrap();
        // The rows are of both: the left half of the first is red.
        let [r, g, b] = p.at(0.0, 0.0, 1.0, true);
        assert!(r > 250 && g < 3 && b < 3, "{r} {g} {b}");
        assert_eq!((p.at(0.0, 0.0, 1.0, false), p.at(3.0, 1.0, 1.0, true)), ([54; 3], [128; 3]));
        // Without colours there is nothing else to show.
        assert_eq!(Yuv::new(&all[..8], (4, 2)).unwrap().at(0.0, 0.0, 2.0, true), [108; 3]);
        assert!(Yuv::new(&all[..9], (4, 2)).is_none() && Yuv::new(&all[..7], (4, 2)).is_none());
    }

    #[test]
    fn a_face_is_one_picture_in_two_sizes() {
        assert_eq!((moments(60.0), moments(5.0), moments(0.5)), (vec![59.0, 56.0, 53.0, 50.0, 47.0], vec![4.0, 1.0], vec![0.25]));
        let half: Vec<u8> = (0..bytes(FACE)).map(|i| if i % FACE.0 < FACE.0 / 2 { 20 } else { 100 }).collect();
        let face = richest([vec![90; half.len()], half.clone(), vec![0; half.len()]].into_iter()).unwrap();
        assert!(face == half && richest(std::iter::empty()).is_none());

        let path = std::env::temp_dir().join(format!("clipper-face-{}.mp4", std::process::id()));
        assert!(!is_old(&path, true, true));
        save_face(&path, &face).unwrap();
        for color in [false, true] {
            assert_eq!((load_face(&path, color).unwrap().size(), load_large(&path, color).unwrap().size()), ((128, 72), (512, 288)));
        }
        assert!(!is_old(&path, true, true));
        // Of older versions: only brightness, and before that only small.
        save_face(&path, &face[..FACE.0 * FACE.1]).unwrap();
        assert!(is_old(&path, true, false) && !is_old(&path, false, true));
        assert!(load_face(&path, true).is_some() && load_large(&path, true).is_some());
        save_face(&path, &[7; W * H]).unwrap();
        assert!(is_old(&path, true, false) && is_old(&path, false, true) && !is_old(&path, false, false));
        assert!(load_face(&path, true).is_some() && load_card(&path, true).is_some() && load_large(&path, true).is_none());
        drop_face(&path);
        assert!(load_face(&path, false).is_none());
    }
}
