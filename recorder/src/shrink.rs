//! A smaller copy of a saved clip, to send where files are limited. This is another task of the same
//! program, started as `--shrink <JSON>`: it records nothing. It takes the picture and the first track
//! of sound, which is the mix, and leaves the others out.
//!
//! A card of NVIDIA does it several times faster, in one go. Where it cannot, the processor encodes
//! the picture twice, as only that gives the best one that fits. Lines of JSON on stdout
//! tell how far it is, and then what came out or what went wrong. It ends with its stdin.
use std::ffi::{CString, c_char, c_int, c_void};
use std::io::Read;
use std::ptr::{null, null_mut};

use serde::Deserialize;
use serde_json::json;

use crate::frames::{self, CHILDREN, AVFormatContext, AVFrame, AVPacket, AVStream, Clip};
use crate::{AUDIO_KBPS, emit};

#[derive(Deserialize)]
struct Job {
    from: String,
    to: String,
    /// Where the first pass leaves its notes for the second.
    notes: String,
    secs: f64,
    /// The most the copy may take, in bytes.
    limit: f64,
}

#[link(name = "avformat-62", kind = "raw-dylib")]
unsafe extern "C" {
    fn avformat_alloc_output_context2(ctx: *mut *mut AVFormatContext, format: *const c_void, name: *const c_char, file: *const c_char) -> c_int;
    fn avformat_new_stream(ctx: *mut AVFormatContext, codec: *const c_void) -> *mut AVStream;
    fn avformat_write_header(ctx: *mut AVFormatContext, options: *mut *mut c_void) -> c_int;
    fn av_interleaved_write_frame(ctx: *mut AVFormatContext, packet: *mut AVPacket) -> c_int;
    fn av_write_trailer(ctx: *mut AVFormatContext) -> c_int;
    fn av_guess_frame_rate(ctx: *mut AVFormatContext, stream: *mut AVStream, frame: *mut AVFrame) -> Rational;
    fn avio_open(io: *mut *mut c_void, url: *const c_char, flags: c_int) -> c_int;
    fn avio_closep(io: *mut *mut c_void) -> c_int;
}

#[link(name = "avcodec-62", kind = "raw-dylib")]
unsafe extern "C" {
    fn avcodec_find_encoder_by_name(name: *const c_char) -> *const c_void;
    fn avcodec_send_frame(ctx: *mut c_void, frame: *const AVFrame) -> c_int;
    fn avcodec_receive_packet(ctx: *mut c_void, packet: *mut AVPacket) -> c_int;
    fn avcodec_parameters_from_context(parameters: *mut c_void, ctx: *const c_void) -> c_int;
    fn avcodec_parameters_copy(to: *mut c_void, from: *const c_void) -> c_int;
    fn avcodec_free_context(ctx: *mut *mut c_void);
    fn av_packet_rescale_ts(packet: *mut AVPacket, from: Rational, to: Rational);
}

#[link(name = "avutil-60", kind = "raw-dylib")]
unsafe extern "C" {
    fn av_opt_set_q(object: *mut c_void, name: *const c_char, value: Rational, flags: c_int) -> c_int;
    fn av_dict_set(dict: *mut *mut c_void, key: *const c_char, value: *const c_char, flags: c_int) -> c_int;
    fn av_frame_unref(frame: *mut AVFrame);
}

#[link(name = "swscale-9", kind = "raw-dylib")]
unsafe extern "C" {
    #[allow(clippy::too_many_arguments)]
    fn sws_getContext(w: c_int, h: c_int, format: c_int, to_w: c_int, to_h: c_int, to_format: c_int, flags: c_int, before: *mut c_void, after: *mut c_void, more: *const f64) -> *mut c_void;
    fn sws_scale_frame(ctx: *mut c_void, to: *mut AVFrame, from: *const AVFrame) -> c_int;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Rational {
    num: c_int,
    den: c_int,
}

fn unit([num, den]: [c_int; 2]) -> Rational {
    Rational { num, den }
}

const SOUND: c_int = 1;
const WRITE: c_int = 2;
const YUV420P: c_int = 0;
const NV12: c_int = 23;
const BICUBIC: c_int = 4;

/// The most that a second of picture is given: more is not seen.
const MOST: f64 = 12e6;
/// The least that still shows something.
const LEAST: f64 = 200e3;
/// Bits for a pixel of a frame, below which a smaller picture looks better.
const DENSE: f64 = 0.036;
/// How much of the limit is aimed at. The rest is for the index and what the encoder misses by.
const AIM: f64 = 0.95;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Plan {
    bitrate: f64,
    size: (i32, i32),
    fps: i32,
}

/// How to encode `secs` of a picture so that it fits in `limit` bytes with the sound. `None` if it
/// is too long for that.
fn plan(secs: f64, limit: f64, (w, h): (i32, i32), fps: i32) -> Option<Plan> {
    let bitrate = (limit * AIM * 8.0 / secs.max(0.1) - AUDIO_KBPS as f64 * 1000.0).min(MOST);
    if bitrate < LEAST {
        return None;
    }
    let sizes = [(h, 60), (1080, 60), (720, 60), (720, 30), (480, 30), (360, 30)];
    let all = sizes.into_iter().filter(|s| s.0 <= h).map(|(tall, most)| {
        // H.264 wants even sides.
        let wide = (f64::from(w) * f64::from(tall) / f64::from(h) / 2.0).round() as i32 * 2;
        Plan { bitrate, size: (wide, tall / 2 * 2), fps: fps.min(most) }
    });
    let pixels = |p: &Plan| f64::from(p.size.0) * f64::from(p.size.1) * f64::from(p.fps);
    all.clone().find(|p| bitrate / pixels(p) >= DENSE).or_else(|| all.min_by(|a, b| pixels(a).total_cmp(&pixels(b))))
}

fn text(t: &str) -> Result<CString, String> {
    CString::new(t).map_err(|e| e.to_string())
}

fn check(code: c_int, what: &str) -> Result<(), String> {
    if code < 0 { Err(format!("{what}: {code}")) } else { Ok(()) }
}

const UNREAD: &str = "the clip cannot be read";
const NO_H264: &str = "H.264 cannot be encoded";
const UNWRITTEN: &str = "the copy cannot be written";

/// One way through the clip.
#[derive(Clone, Copy, PartialEq)]
enum Pass {
    /// All of it on the card.
    Card,
    /// The first of two on the processor, which only leaves notes.
    First,
    Second,
}

struct Encoder(*mut c_void);

impl Encoder {
    fn open(p: &Plan, notes: &str, pass: Pass) -> Result<Encoder, String> {
        unsafe {
            let card = pass == Pass::Card;
            let codec = avcodec_find_encoder_by_name(if card { c"h264_nvenc" } else { c"libx264" }.as_ptr());
            if codec.is_null() {
                return Err(NO_H264.into());
            }
            let e = Encoder(frames::avcodec_alloc_context3(codec));
            let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 8);
            let mut options = vec![
                (c"video_size", format!("{}x{}", p.size.0, p.size.1)),
                (c"pixel_format", if card { "nv12" } else { "yuv420p" }.into()),
                (c"b", format!("{}", p.bitrate as i64)),
                (c"g", format!("{}", p.fps * 4)),
                (c"color_range", "tv".into()),
                (c"colorspace", "bt709".into()),
                (c"color_primaries", "bt709".into()),
                (c"color_trc", "bt709".into()),
                (c"profile", "high".into()),
            ];
            if card {
                options.extend([
                    (c"flags", "+global_header".into()),
                    (c"preset", "p6".into()),
                    (c"tune", "hq".into()),
                    (c"rc", "vbr".into()),
                    (c"maxrate", format!("{}", (p.bitrate * 2.0) as i64)),
                    (c"bufsize", format!("{}", (p.bitrate * 4.0) as i64)),
                    (c"multipass", "fullres".into()),
                    (c"spatial-aq", "1".into()),
                    (c"temporal-aq", "1".into()),
                    (c"rc-lookahead", "32".into()),
                    (c"bf", "3".into()),
                ]);
            } else {
                options.extend([
                    (c"flags", format!("+global_header+pass{}", if pass == Pass::First { 1 } else { 2 })),
                    (c"threads", threads.to_string()),
                    (c"preset", "medium".into()),
                    (c"stats", notes.to_owned()),
                ]);
            }
            for (name, value) in options {
                check(frames::av_opt_set(e.0, name.as_ptr(), text(&value)?.as_ptr(), CHILDREN), &format!("{NO_H264}: {}", name.to_string_lossy()))?;
            }
            check(av_opt_set_q(e.0, c"time_base".as_ptr(), unit([1, p.fps]), 0), NO_H264)?;
            check(frames::avcodec_open2(e.0, codec, null_mut()), NO_H264)?;
            Ok(e)
        }
    }

    /// Encodes a frame, or with none the last ones, and gives each packet that is ready to `take`.
    fn encode(&mut self, frame: *const AVFrame, packet: *mut AVPacket, mut take: impl FnMut(*mut AVPacket) -> Result<(), String>) -> Result<(), String> {
        unsafe {
            check(avcodec_send_frame(self.0, frame), NO_H264)?;
            while avcodec_receive_packet(self.0, packet) == 0 {
                take(packet)?;
                frames::av_packet_unref(packet);
            }
        }
        Ok(())
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        // The notes are only whole once it is closed.
        unsafe { avcodec_free_context(&mut self.0) };
    }
}

/// The copy being written, and the sound that goes into it as it is.
struct Copy {
    file: *mut AVFormatContext,
    video: *mut AVStream,
    audio: Option<(*mut AVFormatContext, c_int, *mut AVStream)>,
    /// A packet of sound that was read and not written yet, and its second.
    packet: *mut AVPacket,
    ahead: Option<f64>,
}

impl Copy {
    fn create(job: &Job, encoder: &Encoder, fps: i32) -> Result<Copy, String> {
        unsafe {
            let (from, to) = (text(&job.from)?, text(&job.to)?);
            let mut file = null_mut();
            check(avformat_alloc_output_context2(&mut file, null(), c"mp4".as_ptr(), to.as_ptr()), UNWRITTEN)?;
            let video = avformat_new_stream(file, null());
            check(avcodec_parameters_from_context((*video).codecpar, encoder.0), UNWRITTEN)?;
            (*video).time_base = [1, fps];

            let mut source = null_mut();
            check(frames::avformat_open_input(&mut source, from.as_ptr(), null(), null_mut()), UNREAD)?;
            check(frames::avformat_find_stream_info(source, null_mut()), UNREAD)?;
            // The kind is what its parameters begin with. The first one is the mix.
            let first = (0..(*source).nb_streams as usize).find(|i| *(**(*source).streams.add(*i)).codecpar.cast::<c_int>() == SOUND);
            let mut audio = None;
            if let Some(i) = first {
                let (theirs, ours) = (*(*source).streams.add(i), avformat_new_stream(file, null()));
                check(avcodec_parameters_copy((*ours).codecpar, (*theirs).codecpar), UNWRITTEN)?;
                (*ours).time_base = (*theirs).time_base;
                audio = Some((source, i as c_int, ours));
            }
            check(avio_open(&mut (*file).pb, to.as_ptr(), WRITE), UNWRITTEN)?;
            // The index first, so that it plays while it is still being loaded.
            let mut options = null_mut();
            av_dict_set(&mut options, c"movflags".as_ptr(), c"faststart".as_ptr(), 0);
            check(avformat_write_header(file, &mut options), UNWRITTEN)?;
            let mut copy = Copy { file, video, audio, packet: frames::av_packet_alloc(), ahead: None };
            copy.read_sound();
            Ok(copy)
        }
    }

    /// Reads the next packet of the sound.
    fn read_sound(&mut self) {
        self.ahead = None;
        let Some((source, stream, _)) = self.audio else { return };
        unsafe {
            while frames::av_read_frame(source, self.packet) >= 0 {
                if (*self.packet).stream_index == stream {
                    let [num, den] = (**(*source).streams.add(stream as usize)).time_base;
                    self.ahead = Some((*self.packet).dts as f64 * f64::from(num) / f64::from(den));
                    return;
                }
                frames::av_packet_unref(self.packet);
            }
        }
    }

    /// Writes the sound up to a moment.
    fn sound(&mut self, until: f64) -> Result<(), String> {
        while self.ahead.is_some_and(|at| at <= until)
            && let Some((source, stream, ours)) = self.audio
        {
            unsafe {
                av_packet_rescale_ts(self.packet, unit((**(*source).streams.add(stream as usize)).time_base), unit((*ours).time_base));
                (*self.packet).stream_index = 1;
                check(av_interleaved_write_frame(self.file, self.packet), UNWRITTEN)?;
            }
            self.read_sound();
        }
        Ok(())
    }

    fn picture(&mut self, packet: *mut AVPacket, fps: i32) -> Result<(), String> {
        unsafe {
            self.sound((*packet).dts as f64 / f64::from(fps))?;
            av_packet_rescale_ts(packet, unit([1, fps]), unit((*self.video).time_base));
            (*packet).stream_index = 0;
            check(av_interleaved_write_frame(self.file, packet), UNWRITTEN)
        }
    }

    fn finish(mut self) -> Result<(), String> {
        self.sound(f64::MAX)?;
        unsafe {
            check(av_write_trailer(self.file), UNWRITTEN)?;
            check(avio_closep(&mut (*self.file).pb), UNWRITTEN)
        }
    }
}

/// Goes through the clip once. All but the first pass write the copy. `tell` gets how much is done,
/// from 0 to 1.
fn go(job: &Job, p: &Plan, pass: Pass, mut tell: impl FnMut(f64)) -> Result<(), String> {
    let card = pass == Pass::Card;
    // A card that encodes may still not decode what the clip has.
    let on_card = if card { Clip::open_on_card(&job.from, p.size) } else { None };
    let mut clip = on_card.or_else(|| Clip::open(&job.from)).ok_or(UNREAD)?;
    let mut encoder = Encoder::open(p, &job.notes, pass)?;
    let mut copy = if pass == Pass::First { None } else { Some(Copy::create(job, &encoder, p.fps)?) };
    let format = if card { NV12 } else { YUV420P };
    let (packet, small) = unsafe { (frames::av_packet_alloc(), frames::av_frame_alloc()) };
    let mut take = |packet| copy.as_mut().map_or(Ok(()), |c| c.picture(packet, p.fps));
    let mut scaler: *mut c_void = null_mut();
    let mut last = -1;
    loop {
        clip.advance();
        let Some(at) = clip.next.1 else { break };
        // Of frames that fall into one, the first.
        let n = (at * f64::from(p.fps) + 0.01).floor() as i64;
        if n <= last {
            continue;
        }
        last = n;
        unsafe {
            let frame = clip.next.0;
            if scaler.is_null() {
                scaler = sws_getContext((*frame).width, (*frame).height, (*frame).format, p.size.0, p.size.1, format, BICUBIC, null_mut(), null_mut(), null());
                if scaler.is_null() {
                    return Err(UNREAD.into());
                }
            }
            // New memory each time, as the encoder may still hold the last.
            av_frame_unref(small);
            ((*small).width, (*small).height, (*small).format) = (p.size.0, p.size.1, format);
            check(sws_scale_frame(scaler, small, frame), UNREAD)?;
            (*small).pts = n;
        }
        encoder.encode(small, packet, &mut take)?;
        tell((at / job.secs.max(0.1)).min(1.0));
    }
    // A decoder on the card may give up midway, and then the processor gets its turn.
    if last < 0 || (card && (last as f64) < (job.secs - 1.0) * f64::from(p.fps)) {
        return Err(UNREAD.into());
    }
    encoder.encode(null(), packet, &mut take)?;
    copy.map_or(Ok(()), Copy::finish)
}

fn shrink(job: &Job) -> Result<serde_json::Value, String> {
    let mut clip = Clip::open(&job.from).ok_or(UNREAD)?;
    clip.advance();
    let (size, fps) = unsafe {
        let frame = &*clip.next.0;
        let Rational { num, den } = av_guess_frame_rate(clip.file, *(*clip.file).streams.add(clip.stream as usize), null_mut());
        ((frame.width, frame.height), (f64::from(num) / f64::from(den.max(1))).round() as i32)
    };
    if clip.next.1.is_none() || size.0 < 2 || size.1 < 2 || fps < 1 {
        return Err(UNREAD.into());
    }
    drop(clip);
    let mut p = plan(job.secs, job.limit, size, fps).ok_or("the clip is too long for this size")?;
    let mut told = -1;
    let mut tell = |done: f64| {
        let percent = (done * 100.0) as i32;
        // Begins again when what came out did not fit.
        if percent != told {
            told = percent;
            emit(json!({ "ev": "percent", "percent": percent }));
        }
    };
    let size = || std::fs::metadata(&job.to).map(|m| m.len() as f64).map_err(|e| format!("{UNWRITTEN}: {e}"));
    let done = |p: &Plan, bytes: f64| json!({ "ev": "done", "bytes": bytes as u64, "height": p.size.1, "fps": p.fps });
    let asked = p.bitrate;
    for _ in 0..2 {
        // Whatever is wrong with the card, the processor may still do it.
        if go(job, &p, Pass::Card, &mut tell).is_err() {
            break;
        }
        let bytes = size()?;
        if bytes <= job.limit {
            return Ok(done(&p, bytes));
        }
        p.bitrate *= job.limit * AIM / bytes;
    }
    p.bitrate = asked;
    // The first pass is the faster one.
    const FIRST: f64 = 0.4;
    go(job, &p, Pass::First, |done| tell(done * FIRST))?;
    for _ in 0..3 {
        go(job, &p, Pass::Second, |done| tell(FIRST + done * (1.0 - FIRST)))?;
        let bytes = size()?;
        if bytes <= job.limit {
            return Ok(done(&p, bytes));
        }
        // Rarely a short or a still clip comes out larger than asked for.
        p.bitrate *= job.limit * AIM / bytes;
    }
    Err("the clip is too long for this size".into())
}

pub fn run(job: &str) {
    use windows_sys::Win32::System::Threading::{BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass};
    unsafe { SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS) };
    std::thread::spawn(|| {
        // The app is gone or wants no copy any more.
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        std::process::exit(1);
    });
    let result = serde_json::from_str(job).map_err(|e| e.to_string()).and_then(|job| shrink(&job));
    emit(result.unwrap_or_else(|e| json!({ "ev": "failed", "error": e })));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_clips_get_smaller_pictures() {
        let of = |secs| plan(secs, 20e6, (1920, 1080), 60).map(|p| (p.size, p.fps));
        assert_eq!(of(10.0), Some(((1920, 1080), 60)));
        assert_eq!(of(30.0), Some(((1920, 1080), 60)));
        assert_eq!(of(60.0), Some(((1280, 720), 60)));
        assert_eq!(of(120.0), Some(((1280, 720), 30)));
        assert_eq!(of(180.0), Some(((854, 480), 30)));
        assert_eq!(of(400.0), Some(((640, 360), 30)));
        assert_eq!(of(600.0), None);
        // Of other proportions, which stay as they are.
        assert_eq!(plan(10.0, 20e6, (2580, 1080), 60).map(|p| p.size), Some((2580, 1080)));
        assert_eq!(plan(400.0, 20e6, (4096, 1152), 60).map(|p| p.size), Some((1280, 360)));
        assert_eq!(plan(600.0, 40e6, (606, 1080), 60).map(|p| p.size), Some((404, 720)));
        // It is never made larger, and all of it with the sound fits.
        assert_eq!(plan(10.0, 20e6, (1280, 720), 30).map(|p| (p.size, p.fps)), Some(((1280, 720), 30)));
        for secs in [5.0, 60.0, 300.0] {
            let p = plan(secs, 20e6, (2560, 1440), 60).unwrap();
            assert!((p.bitrate + AUDIO_KBPS as f64 * 1000.0) * secs / 8.0 <= 20e6 * AIM + 1.0 && p.bitrate <= MOST);
        }
    }
}
