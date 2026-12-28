//! Pictures out of a saved clip, for the app to show while it is trimmed. This is another task of
//! the same program, started as `--frames <clip>`: it records nothing and ends with its stdin.
//!
//! Each line of stdin asks for what is shown at a moment, and is answered on stdout with the
//! width and the height as two little-endian `u32` and that many bytes of brightness; both are zero
//! if there is no such picture.
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::{BufRead, Write};
use std::ptr::{null, null_mut};

use serde::Deserialize;

#[derive(Deserialize)]
struct Ask {
    /// Seconds from the start.
    at: f64,
    w: usize,
    h: usize,
}

// The start of the structs of FFmpeg 8 (avformat 62, avcodec 62, avutil 60), as far as they are
// used: check them again when the bundled OBS version brings another.
#[repr(C)]
pub struct AVFormatContext {
    _before: [*mut c_void; 4],
    pub pb: *mut c_void,
    _flags: c_int,
    pub nb_streams: u32,
    pub streams: *mut *mut AVStream,
}

#[repr(C)]
pub struct AVStream {
    _class: *const c_void,
    _index: c_int,
    _id: c_int,
    pub codecpar: *mut c_void,
    _priv: *mut c_void,
    pub time_base: [c_int; 2],
}

#[repr(C)]
pub struct AVPacket {
    _buf: *mut c_void,
    _pts: i64,
    pub dts: i64,
    _data: *mut u8,
    _size: c_int,
    pub stream_index: c_int,
}

#[repr(C)]
pub struct AVFrame {
    data: [*mut u8; 8],
    linesize: [c_int; 8],
    _extended: *mut c_void,
    pub width: c_int,
    pub height: c_int,
    _samples: c_int,
    pub format: c_int,
    _picture: c_int,
    _aspect: [c_int; 2],
    pub pts: i64,
}

#[link(name = "avformat-62", kind = "raw-dylib")]
unsafe extern "C" {
    pub fn avformat_open_input(ctx: *mut *mut AVFormatContext, url: *const c_char, format: *const c_void, options: *mut *mut c_void) -> c_int;
    pub fn avformat_find_stream_info(ctx: *mut AVFormatContext, options: *mut *mut c_void) -> c_int;
    fn av_find_best_stream(ctx: *mut AVFormatContext, kind: c_int, wanted: c_int, related: c_int, decoder: *mut *const c_void, flags: c_int) -> c_int;
    pub fn av_read_frame(ctx: *mut AVFormatContext, packet: *mut AVPacket) -> c_int;
    fn av_seek_frame(ctx: *mut AVFormatContext, stream: c_int, at: i64, flags: c_int) -> c_int;
}

#[link(name = "avcodec-62", kind = "raw-dylib")]
unsafe extern "C" {
    fn avcodec_find_decoder_by_name(name: *const c_char) -> *const c_void;
    pub fn avcodec_alloc_context3(codec: *const c_void) -> *mut c_void;
    fn avcodec_parameters_to_context(ctx: *mut c_void, parameters: *const c_void) -> c_int;
    pub fn avcodec_open2(ctx: *mut c_void, codec: *const c_void, options: *mut *mut c_void) -> c_int;
    fn avcodec_send_packet(ctx: *mut c_void, packet: *const AVPacket) -> c_int;
    fn avcodec_receive_frame(ctx: *mut c_void, frame: *mut AVFrame) -> c_int;
    fn avcodec_flush_buffers(ctx: *mut c_void);
    pub fn av_packet_alloc() -> *mut AVPacket;
    pub fn av_packet_unref(packet: *mut AVPacket);
}

#[link(name = "avutil-60", kind = "raw-dylib")]
unsafe extern "C" {
    pub fn av_frame_alloc() -> *mut AVFrame;
    pub fn av_opt_set(object: *mut c_void, name: *const c_char, value: *const c_char, flags: c_int) -> c_int;
    fn av_opt_set_int(object: *mut c_void, name: *const c_char, value: i64, flags: c_int) -> c_int;
    fn av_get_pix_fmt_name(format: c_int) -> *const c_char;
}

/// Looks for an option in the codec's own too.
pub const CHILDREN: c_int = 1;
const VIDEO: c_int = 0;
const BACKWARD: c_int = 1;
const AGAIN: c_int = -11;
const NO_TIME: i64 = i64::MIN;

pub struct Clip {
    pub file: *mut AVFormatContext,
    decoder: *mut c_void,
    pub stream: c_int,
    /// Seconds in a unit of its time.
    unit: f64,
    packet: *mut AVPacket,
    /// A frame, when it is shown, and the one after it, which tells for how long.
    shown: (*mut AVFrame, Option<f64>),
    pub next: (*mut AVFrame, Option<f64>),
}

impl Clip {
    pub fn open(path: &str) -> Option<Clip> {
        Clip::open_with(path, None)
    }

    /// Decodes on a card of NVIDIA, which gives frames of this size. `None` where it cannot.
    pub fn open_on_card(path: &str, size: (i32, i32)) -> Option<Clip> {
        Clip::open_with(path, Some(size))
    }

    fn open_with(path: &str, card: Option<(i32, i32)>) -> Option<Clip> {
        let path = CString::new(path).ok()?;
        // Nothing is freed on the way out: the program ends if this fails, and when it is done.
        unsafe {
            let mut file = null_mut();
            if avformat_open_input(&mut file, path.as_ptr(), null(), null_mut()) < 0 || avformat_find_stream_info(file, null_mut()) < 0 {
                return None;
            }
            let mut codec = null();
            let stream = av_find_best_stream(file, VIDEO, -1, -1, &mut codec, 0);
            if stream < 0 || stream as u32 >= (*file).nb_streams {
                return None;
            }
            if card.is_some() {
                let all = [(c"h264", c"h264_cuvid"), (c"hevc", c"hevc_cuvid"), (c"av1", c"av1_cuvid"), (c"libaom-av1", c"av1_cuvid")];
                let name = all.iter().find(|n| codec == avcodec_find_decoder_by_name(n.0.as_ptr()))?.1;
                codec = avcodec_find_decoder_by_name(name.as_ptr());
            // FFmpeg's own decoder of AV1 only works through a video card.
            } else if codec == avcodec_find_decoder_by_name(c"av1".as_ptr()) {
                codec = avcodec_find_decoder_by_name(c"libaom-av1".as_ptr());
            }
            let info = *(*file).streams.add(stream as usize);
            let decoder = avcodec_alloc_context3(codec);
            if decoder.is_null() || avcodec_parameters_to_context(decoder, (*info).codecpar) < 0 {
                return None;
            }
            if let Some((w, h)) = card {
                let size = CString::new(format!("{w}x{h}")).ok()?;
                if av_opt_set(decoder, c"resize".as_ptr(), size.as_ptr(), CHILDREN) < 0 {
                    return None;
                }
            }
            // A game may be running.
            let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 6);
            av_opt_set_int(decoder, c"threads".as_ptr(), threads as i64, 0);
            if avcodec_open2(decoder, codec, null_mut()) < 0 {
                return None;
            }
            let [num, den] = (*info).time_base;
            let unit = f64::from(num) / f64::from(den);
            Some(Clip { file, decoder, stream, unit, packet: av_packet_alloc(), shown: (av_frame_alloc(), None), next: (av_frame_alloc(), None) })
        }
    }

    /// Decodes one more frame into `next`.
    pub fn advance(&mut self) {
        self.next.1 = None;
        unsafe {
            loop {
                match avcodec_receive_frame(self.decoder, self.next.0) {
                    0 if (*self.next.0).pts != NO_TIME => {
                        self.next.1 = Some((*self.next.0).pts as f64 * self.unit);
                        return;
                    }
                    0 => {}
                    AGAIN => {
                        if av_read_frame(self.file, self.packet) < 0 {
                            // The end: what is still in the decoder comes out.
                            avcodec_send_packet(self.decoder, null());
                            continue;
                        }
                        if (*self.packet).stream_index == self.stream {
                            avcodec_send_packet(self.decoder, self.packet);
                        }
                        av_packet_unref(self.packet);
                    }
                    _ => return,
                }
            }
        }
    }

    /// Makes `shown` what is on the screen at `at`. False if there is nothing.
    fn find(&mut self, at: f64) -> bool {
        // Times are rounded on their way here.
        let at = at.max(0.0) + 0.0005;
        let before = |t: Option<f64>| t.is_some_and(|t| t <= at);
        let ahead = self.next.1.is_some_and(|t| at - t < 2.0);
        if !before(self.shown.1) || (before(self.next.1) && !ahead) {
            // Keyframes are looked up by when they are decoded, which is before they are shown: the
            // one found may be shown only after `at`.
            for back in [0.0, 1.0, 3.0, 10.0, f64::MAX] {
                let from = (at - back).max(0.0);
                unsafe {
                    av_seek_frame(self.file, self.stream, (from / self.unit) as i64, BACKWARD);
                    avcodec_flush_buffers(self.decoder);
                }
                self.shown.1 = None;
                self.advance();
                if before(self.next.1) || from == 0.0 {
                    break;
                }
            }
        }
        while before(self.next.1) || (self.shown.1.is_none() && self.next.1.is_some()) {
            std::mem::swap(&mut self.shown, &mut self.next);
            self.advance();
        }
        self.shown.1.is_some()
    }

    fn grey(&mut self, ask: &Ask) -> Option<Vec<u8>> {
        if !self.find(ask.at) {
            return None;
        }
        unsafe {
            let frame = &*self.shown.0;
            let name = av_get_pix_fmt_name(frame.format);
            let limited = match (!name.is_null()).then(|| CStr::from_ptr(name).to_bytes())? {
                b"yuv420p" | b"nv12" => true,
                b"yuvj420p" => false,
                _ => return None,
            };
            let (w, h, line) = (usize::try_from(frame.width).ok()?, usize::try_from(frame.height).ok()?, usize::try_from(frame.linesize[0]).ok()?);
            if frame.data[0].is_null() || w == 0 || h == 0 || line < w {
                return None;
            }
            let pixels = std::slice::from_raw_parts(frame.data[0], line * (h - 1) + w);
            let (small, at) = fit((w, h), (ask.w, ask.h));
            Some(framed(&shrink(pixels, line, (w, h), small, limited), small, at, (ask.w, ask.h)))
        }
    }
}

/// How large a picture is and where it begins when all of it is shown in the middle of a place of
/// other proportions.
fn fit((w, h): (usize, usize), (to_w, to_h): (usize, usize)) -> ((usize, usize), (usize, usize)) {
    // Rounded to the nearest pixel, and there is always one.
    let side = |side: usize, to: usize, from: usize| ((side * to + from / 2) / from).max(1);
    let small = if w * to_h > h * to_w { (to_w, side(h, to_w, w).min(to_h)) } else { (side(w, to_h, h).min(to_w), to_h) };
    (small, (to_w.saturating_sub(small.0) / 2, to_h.saturating_sub(small.1) / 2))
}

/// A picture of `w` by `h` at a place in a larger black one.
fn framed(grey: &[u8], (w, h): (usize, usize), (x, y): (usize, usize), (to_w, to_h): (usize, usize)) -> Vec<u8> {
    let mut out = vec![0; to_w * to_h];
    if out.is_empty() {
        return out;
    }
    for (from, to) in grey.chunks_exact(w).zip(out.chunks_exact_mut(to_w).skip(y).take(h)) {
        to[x..x + w].copy_from_slice(from);
    }
    out
}

/// The brightness of a picture at another size, each pixel the mean of those it is made of.
fn shrink(pixels: &[u8], line: usize, (w, h): (usize, usize), (to_w, to_h): (usize, usize), limited: bool) -> Vec<u8> {
    let span = |i: usize, from: usize, to: usize| {
        let start = i * from / to;
        start..((i + 1) * from / to).max(start + 1)
    };
    let mut out = Vec::with_capacity(to_w * to_h);
    for y in 0..to_h {
        for x in 0..to_w {
            let (across, down) = (span(x, w, to_w), span(y, h, to_h));
            let count = across.len() * down.len();
            let sum: usize = down.map(|y| pixels[y * line..][across.clone()].iter().map(|v| usize::from(*v)).sum::<usize>()).sum();
            let mean = sum as f32 / count as f32;
            out.push(if limited { (mean - 16.0) * 255.0 / 219.0 } else { mean } as u8);
        }
    }
    out
}

pub fn serve(path: &str) {
    use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass};
    unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) };
    let Some(mut clip) = Clip::open(path) else { std::process::exit(1) };
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Ok(ask) = serde_json::from_str::<Ask>(&line) else { break };
        let grey = clip.grey(&ask).unwrap_or_default();
        let (w, h) = if grey.is_empty() { (0, 0) } else { (ask.w as u32, ask.h as u32) };
        let sent = out.write_all(&w.to_le_bytes()).and_then(|()| out.write_all(&h.to_le_bytes())).and_then(|()| out.write_all(&grey)).and_then(|()| out.flush());
        if sent.is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_shrink_by_their_means() {
        // Two rows of four with one byte of padding; black and white of video are 16 and 235.
        let pixels = [16, 16, 235, 235, 9, 16, 16, 235, 235];
        assert_eq!(shrink(&pixels, 5, (4, 2), (2, 1), true), [0, 255]);
        assert_eq!(shrink(&pixels, 5, (4, 2), (1, 1), false), [125]);
        assert_eq!(shrink(&[7, 8], 2, (2, 1), (4, 2), false), [7, 7, 8, 8, 7, 7, 8, 8]);
    }

    #[test]
    fn pictures_of_other_proportions_get_bars() {
        for size in [(1280, 720), (1920, 1080), (2560, 1440)] {
            assert_eq!([(512, 288), (256, 144), (576, 324)].map(|to| fit(size, to)), [((512, 288), (0, 0)), ((256, 144), (0, 0)), ((576, 324), (0, 0))]);
        }
        assert_eq!(fit((3440, 1440), (512, 288)), ((512, 214), (0, 37)));
        assert_eq!(fit((606, 1080), (512, 288)), ((162, 288), (175, 0)));
        assert_eq!(fit((4096, 2), (512, 288)).0, (512, 1));
        assert_eq!(framed(&[5, 6], (2, 1), (1, 1), (4, 3)), [0, 0, 0, 0, 0, 5, 6, 0, 0, 0, 0, 0]);
    }
}
