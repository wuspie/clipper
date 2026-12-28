//! Encoded packets of the last minutes, and writing a stretch of them to a file through
//! OBS's own muxer process.
use std::collections::VecDeque;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;

#[derive(Clone)]
pub struct Packet {
    pub data: Arc<[u8]>,
    pub pts: i64,
    pub dts: i64,
    pub timebase: i64,
    pub dts_usec: i64,
    /// When it was captured, on the clock of `os_gettime_ns`, in microseconds.
    pub at: i64,
    pub track: usize,
    pub video: bool,
    pub keyframe: bool,
}

#[derive(Default)]
pub struct Ring {
    pub packets: VecDeque<Packet>,
    pub bytes: usize,
    pub max_usec: i64,
    pub max_bytes: usize,
    /// How many packets were ever put in.
    pub pushed: u64,
}

impl Ring {
    pub fn push(&mut self, packet: Packet) {
        let now = packet.at;
        self.bytes += packet.data.len();
        self.packets.push_back(packet);
        self.pushed += 1;
        while self.bytes > self.max_bytes || self.packets[0].at < now - self.max_usec {
            if !self.drop_front(now) {
                break;
            }
        }
    }

    /// Drops one group of pictures, so the buffer always starts at a keyframe. False if the group
    /// is still needed: the rest would be shorter than `max_usec`, or it is the one being recorded.
    fn drop_front(&mut self, now: i64) -> bool {
        let next = self.packets.iter().skip(1).position(|p| p.video && p.keyframe);
        let Some(next) = next else { return false };
        if self.bytes <= self.max_bytes && self.packets[next + 1].at > now - self.max_usec {
            return false;
        }
        for packet in self.packets.drain(..=next) {
            self.bytes -= packet.data.len();
        }
        true
    }

    /// When the buffer starts for one who looks at it at `until`. What is beyond `max_usec` before
    /// that does not count, or the length of a full buffer would go up and down with every group,
    /// and be longer by the time the encoder is behind.
    pub fn start(&self, until: i64) -> Option<i64> {
        Some(self.packets.front()?.at.max(until.saturating_sub(self.max_usec)))
    }

    pub fn seconds(&self) -> f64 {
        let last = self.packets.back().map_or(0, |p| p.at);
        self.start(last).map_or(0.0, |start| (last - start).max(0) as f64 / 1e6)
    }

    pub fn clear(&mut self) {
        self.packets = VecDeque::new();
        self.bytes = 0;
    }

}

/// What was captured up to a moment. The encoder is behind the screen, so the last of it comes
/// only after that moment.
pub struct Moment {
    pub until: i64,
    pub packets: Vec<Packet>,
    /// How many of the packets ever put into the buffer were looked at.
    seen: u64,
}

impl Moment {
    /// Takes at once what there is, as the buffer drops its start while the end is on its way.
    pub fn new(ring: &Ring, until: i64) -> Moment {
        let mut moment = Moment { until, packets: Vec::new(), seen: 0 };
        moment.take(ring);
        moment
    }

    /// Takes what has come since. True once nothing is missing: packets come in the order of their
    /// time, so that is when a picture after the moment is there.
    pub fn take(&mut self, ring: &Ring) -> bool {
        let new = (ring.pushed - self.seen).min(ring.packets.len() as u64) as usize;
        self.seen = ring.pushed;
        let mut whole = false;
        for p in ring.packets.range(ring.packets.len() - new..) {
            if p.at <= self.until {
                self.packets.push(p.clone());
            } else {
                whole |= p.video;
            }
        }
        whole
    }
}

/// The last `usec` of `packets`, starting at the keyframe at or before that moment, with times
/// from zero. Also gives the length in seconds, to the end of the last picture.
pub fn cut(packets: &[Packet], until: i64, usec: i64) -> Option<(Vec<Packet>, f64)> {
    let start = until - usec;
    let keys = || packets.iter().filter(|p| p.video && p.keyframe);
    let first = keys().rfind(|p| p.at <= start).or_else(|| keys().next())?;
    let (pts0, from) = (first.pts, first.pts * 1_000_000 / first.timebase);
    // Pictures are not in the order they are shown in, and each lasts one unit of their time.
    let (dts0, last) = (first.dts, packets.iter().filter(|p| p.video).map(|p| p.pts).max()?);
    let seconds = (last + 1 - pts0) as f64 / first.timebase as f64;
    let mut out: Vec<Packet> = packets
        .iter()
        .filter(|p| if p.video { p.dts >= dts0 } else { p.pts * 1_000_000 / p.timebase >= from })
        .cloned()
        .collect();
    for p in &mut out {
        let offset = if p.video { pts0 } else { from * p.timebase / 1_000_000 };
        p.pts -= offset;
        p.dts -= offset;
        p.dts_usec = p.dts * 1_000_000 / p.timebase;
    }
    out.sort_by_key(|p| p.dts_usec);
    Some((out, seconds))
}

/// What the muxer is told about the streams.
#[derive(Clone)]
pub struct Streams {
    pub video_codec: String,
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub video_header: Vec<u8>,
    pub audio: Vec<AudioTrack>,
}

#[derive(Clone)]
pub struct AudioTrack {
    pub name: &'static str,
    pub bitrate: i64,
    pub frame_size: usize,
    pub priming: u32,
    pub header: Vec<u8>,
}

fn write_packet(out: &mut impl Write, pts: i64, dts: i64, track: usize, video: bool, key: bool, data: &[u8]) -> std::io::Result<()> {
    // struct ffm_packet_info
    let mut info = [0u8; 32];
    info[0..8].copy_from_slice(&pts.to_le_bytes());
    info[8..16].copy_from_slice(&dts.to_le_bytes());
    info[16..20].copy_from_slice(&(data.len() as u32).to_le_bytes());
    info[20..24].copy_from_slice(&(track as u32).to_le_bytes());
    info[24..28].copy_from_slice(&(!video as u32).to_le_bytes());
    info[28] = key as u8;
    out.write_all(&info)?;
    out.write_all(data)
}

pub fn write_file(path: &Path, s: &Streams, packets: &[Packet]) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?.with_file_name("obs-ffmpeg-mux.exe");
    let mut cmd = Command::new(exe);
    cmd.arg(path).arg("1").arg(s.audio.len().to_string()).arg(&s.video_codec);
    // Bitrate (unknown), size, BT.709 limited range, left chroma, no HDR, frame rate, codec tag.
    let tag = if s.video_codec == "hevc" { u32::from_le_bytes(*b"hvc1") } else { 0 };
    for n in [0, s.width, s.height, 1, 1, 1, 1, 1, 0, s.fps, 1, tag] {
        cmd.arg(n.to_string());
    }
    cmd.arg("aac");
    for a in &s.audio {
        cmd.arg(a.name).arg(a.bitrate.to_string()).arg("48000");
        cmd.arg(a.frame_size.to_string()).arg(a.priming.to_string()).arg("2");
    }
    cmd.arg("").arg("movflags=faststart");
    cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(0x0800_0000);
    let mut child = cmd.spawn().map_err(|e| format!("obs-ffmpeg-mux: {e}"))?;
    let mut write = || -> std::io::Result<()> {
        let mut out = std::io::BufWriter::with_capacity(1 << 20, child.stdin.take().expect("piped"));
        write_packet(&mut out, 0, 0, 0, true, false, &s.video_header)?;
        for (i, a) in s.audio.iter().enumerate() {
            write_packet(&mut out, 0, 0, i, false, false, &a.header)?;
        }
        for p in packets {
            write_packet(&mut out, p.pts, p.dts, p.track, p.video, p.keyframe, &p.data)?;
        }
        out.flush()
    };
    let written = write();
    let status = child.wait().map_err(|e| e.to_string())?;
    written.map_err(|e| format!("writing was interrupted: {e} (muxer: {status})"))?;
    if !status.success() {
        return Err(format!("the muxer ended with an error: {status}"));
    }
    if !crate::places::is_whole(path) {
        return Err("writing was interrupted".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(seconds: i64) -> Vec<Packet> {
        let mut v = Vec::new();
        for i in 0..seconds * 60 {
            let at = i * 1_000_000 / 60;
            let data: Arc<[u8]> = vec![0; 100].into();
            v.push(Packet { data, pts: i, dts: i - 2, timebase: 60, dts_usec: 0, at, track: 0, video: true, keyframe: i % 120 == 0 });
        }
        for i in 0..seconds * 48000 / 1024 {
            let at = i * 1024 * 1_000_000 / 48000;
            v.push(Packet { data: vec![0; 10].into(), pts: i * 1024, dts: i * 1024, timebase: 48000, dts_usec: 0, at, track: 0, video: false, keyframe: true });
        }
        v.sort_by_key(|p| p.at);
        v
    }

    #[test]
    fn cut_starts_at_a_keyframe_and_covers_the_request() {
        let (out, seconds) = cut(&stream(60), 60_000_000, 15_000_000).unwrap();
        assert!((15.0..=17.1).contains(&seconds), "{seconds}");
        let v = out.iter().find(|p| p.video).unwrap();
        assert!(v.keyframe && v.pts == 0);
        let a = out.iter().find(|p| !p.video).unwrap();
        assert!((0..1024).contains(&a.pts), "{}", a.pts);
    }

    #[test]
    fn asking_for_more_than_there_is_gives_everything() {
        let (_, seconds) = cut(&stream(10), 10_000_000, 180_000_000).unwrap();
        assert!((9.9..=10.0).contains(&seconds));
    }

    #[test]
    fn ring_keeps_to_its_limits_and_starts_at_a_keyframe() {
        let mut ring = Ring { max_usec: 10_000_000, max_bytes: usize::MAX, ..Ring::default() };
        stream(60).into_iter().for_each(|p| ring.push(p));
        assert_eq!(ring.seconds(), 10.0);
        assert!(ring.packets[0].video && ring.packets[0].keyframe);
        assert_eq!(ring.bytes, ring.packets.iter().map(|p| p.data.len()).sum::<usize>());
        let mut ring = Ring { max_usec: i64::MAX, max_bytes: 50_000, ..Ring::default() };
        stream(60).into_iter().for_each(|p| ring.push(p));
        assert!(ring.bytes <= 50_000);
    }

    #[test]
    fn an_encoder_that_is_behind_does_not_make_the_buffer_longer() {
        let mut ring = Ring { max_usec: 10_000_000, max_bytes: usize::MAX, ..Ring::default() };
        stream(5).into_iter().for_each(|p| ring.push(p));
        assert_eq!(ring.start(5_640_000), Some(0));
        let mut ring = Ring { max_usec: 10_000_000, max_bytes: usize::MAX, ..Ring::default() };
        stream(60).into_iter().for_each(|p| ring.push(p));
        for late in [0, 330_000, 640_000, 2_000_000] {
            let until = ring.packets.back().unwrap().at + late;
            assert_eq!(until - ring.start(until).unwrap(), 10_000_000, "{late}");
        }
    }

    #[test]
    fn a_moment_waits_for_its_last_pictures() {
        let mut ring = Ring { max_usec: 10_000_000, max_bytes: usize::MAX, ..Ring::default() };
        let (until, late) = (30_000_000, 640_000);
        let (before, after): (Vec<_>, Vec<_>) = stream(60).into_iter().partition(|p| p.at <= until - late);
        before.into_iter().for_each(|p| ring.push(p));
        let mut moment = Moment::new(&ring, until);
        let start = moment.packets[0].at;
        assert!(!moment.take(&ring));
        // Long enough for the buffer to drop its start.
        for p in after.into_iter().take_while(|p| p.at < until + 5_000_000) {
            let past = p.at > until && p.video;
            ring.push(p);
            if moment.take(&ring) {
                assert!(past);
                break;
            }
            assert!(!past);
        }
        let all: Vec<_> = stream(60).into_iter().filter(|p| (start..=until).contains(&p.at)).map(|p| (p.at, p.video)).collect();
        assert_eq!(moment.packets.iter().map(|p| (p.at, p.video)).collect::<Vec<_>>(), all);
        for secs in [4, 5, 10] {
            let (_, seconds) = cut(&moment.packets, until, secs * 1_000_000).unwrap();
            assert!((secs as f64..secs as f64 + 2.1).contains(&seconds), "{secs}: {seconds}");
        }
    }

    #[test]
    fn length_of_a_full_ring_stands_still() {
        let mut ring = Ring { max_usec: 10_000_000, max_bytes: usize::MAX, ..Ring::default() };
        for p in stream(60) {
            let at = p.at;
            ring.push(p);
            if at >= 10_000_000 {
                assert_eq!(ring.seconds(), 10.0, "at {at}");
                // No more than one group of two seconds is kept beyond it.
                assert!(at - ring.packets[0].at <= 12_100_000, "at {at}");
            }
        }
    }
}
