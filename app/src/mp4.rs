//! Cutting a stretch out of an MP4 file without encoding it again: the samples are copied as they
//! are, and the index of the file is written anew. Made for the files of the recorder's muxer: an
//! index in one piece, one kind of samples in each track.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};

use crate::text as t;

/// The boxes laid one after another in `data`: their names and what is in them.
pub fn boxes(data: &[u8]) -> Vec<(&[u8], &[u8])> {
    let (mut out, mut at) = (Vec::new(), 0);
    while let Some(head) = data.get(at..at + 8) {
        let size = u32::from_be_bytes(head[..4].try_into().unwrap()) as usize;
        let Some(body) = data.get(at + 8..at + size) else { break };
        out.push((&head[4..], body));
        at += size;
    }
    out
}

fn find<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> Option<&'a [u8]> {
    path.iter().try_fold(data, |data, name| boxes(data).into_iter().find(|(n, _)| n == name).map(|(_, b)| b))
}

fn boxed(name: &[u8], body: &[u8]) -> Vec<u8> {
    let mut out = (body.len() as u32 + 8).to_be_bytes().to_vec();
    out.extend(name);
    out.extend(body);
    out
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// The rows of a table that begins with their number at `at`, each of `N` numbers.
fn rows<const N: usize>(data: &[u8], at: usize) -> Option<Vec<[u32; N]>> {
    let count = u32_at(data, at)? as usize;
    let body = data.get(at + 4..)?.get(..count.checked_mul(N * 4)?)?;
    Some(body.chunks_exact(N * 4).map(|r| std::array::from_fn(|i| u32::from_be_bytes(r[i * 4..i * 4 + 4].try_into().unwrap()))).collect())
}

/// A table of `rows` after `head`.
fn table<const N: usize>(name: &[u8; 4], head: &[u32], rows: &[[u32; N]]) -> Vec<u8> {
    let count = rows.len() as u32;
    let numbers = head.iter().chain([&count]).chain(rows.iter().flatten());
    boxed(name, &numbers.flat_map(|n| n.to_be_bytes()).collect::<Vec<u8>>())
}

/// Equal neighbours as their number and the value.
fn runs(values: impl Iterator<Item = u32>) -> Vec<[u32; 2]> {
    let mut out: Vec<[u32; 2]> = Vec::new();
    for v in values {
        match out.last_mut() {
            Some(last) if last[1] == v => last[0] += 1,
            _ => out.push([1, v]),
        }
    }
    out
}

/// `mvhd` or `mdhd`: the units in a second.
fn scale(head: &[u8]) -> Option<u32> {
    u32_at(head, if head.first()? == &1 { 20 } else { 12 }).filter(|s| *s > 0)
}

/// A header with another duration, which is at `short` in its first version and at `long` in the
/// second.
fn with_duration(head: &[u8], short: usize, long: usize, value: u64) -> Option<Vec<u8>> {
    let mut out = head.to_vec();
    if head.first()? == &1 {
        out.get_mut(long..long + 8)?.copy_from_slice(&value.to_be_bytes());
    } else {
        out.get_mut(short..short + 4)?.copy_from_slice(&u32::try_from(value).ok()?.to_be_bytes());
    }
    Some(out)
}

struct Sample {
    /// Where it is in the file.
    at: u64,
    size: u32,
    /// When it is decoded, for how long it lasts, and how much later it is shown.
    dts: i64,
    lasts: u32,
    shift: i32,
    key: bool,
}

struct Track {
    video: bool,
    scale: u32,
    /// From the time of the samples to that of the file.
    delay: i64,
    samples: Vec<Sample>,
}

impl Track {
    /// `movie` is the units in a second of the whole file.
    fn read(trak: &[u8], movie: u32) -> Option<Track> {
        let mdia = find(trak, &[b"mdia"])?;
        let video = find(mdia, &[b"hdlr"])?.get(8..12)? == b"vide";
        let scale = scale(find(mdia, &[b"mdhd"])?)?;
        let stbl = find(mdia, &[b"minf", b"stbl"])?;
        let get = |name| find(stbl, &[name]);
        if u32_at(get(b"stsd")?, 4)? != 1 {
            return None;
        }
        let sizes: Vec<u32> = match u32_at(get(b"stsz")?, 4)? {
            0 => rows::<1>(get(b"stsz")?, 8)?.into_iter().map(|[s]| s).collect(),
            same => vec![same; u32_at(get(b"stsz")?, 8).filter(|n| *n < 10_000_000)? as usize],
        };
        let spread = |rows: Vec<[u32; 2]>| rows.into_iter().flat_map(|[n, v]| std::iter::repeat_n(v, n as usize));
        let lasts: Vec<u32> = spread(rows(get(b"stts")?, 4)?).take(sizes.len()).collect();
        let shifts = get(b"ctts").map_or(Some(Vec::new()), |b| rows(b, 4))?;
        let mut shifts = spread(shifts).chain(std::iter::repeat(0));
        let keys = get(b"stss").map(|b| rows::<1>(b, 4));
        let mut keys = match keys {
            Some(keys) => Some(keys?.into_iter().map(|[k]| k as usize).peekable()),
            None => None,
        };
        let chunks: Vec<u64> = match get(b"stco") {
            Some(b) => rows::<1>(b, 4)?.into_iter().map(|[c]| c.into()).collect(),
            None => rows::<2>(get(b"co64")?, 4)?.into_iter().map(|[high, low]| u64::from(high) << 32 | u64::from(low)).collect(),
        };
        let layout = rows::<3>(get(b"stsc")?, 4)?;
        let mut layout = layout.into_iter().peekable();
        let (mut samples, mut dts, mut each) = (Vec::with_capacity(sizes.len()), 0, 0);
        for (i, mut at) in chunks.into_iter().enumerate() {
            while let Some([_, n, _]) = layout.next_if(|l| l[0] as usize <= i + 1) {
                each = n;
            }
            for _ in 0..each {
                let n = samples.len();
                let Some(&size) = sizes.get(n) else { break };
                let key = keys.as_mut().is_none_or(|k| k.next_if_eq(&(n + 1)).is_some());
                let lasts = *lasts.get(n)?;
                samples.push(Sample { at, size, dts, lasts, shift: shifts.next()? as i32, key });
                at += u64::from(size);
                dts += i64::from(lasts);
            }
        }
        if samples.len() != sizes.len() {
            return None;
        }
        // An empty stretch at most, and then the samples from some moment on.
        let mut delay = 0;
        if let Some(elst) = find(trak, &[b"edts", b"elst"]) {
            let edits: Vec<(u64, i64)> = if elst.first()? == &1 {
                rows::<5>(elst, 4)?.into_iter().map(|r| (u64::from(r[0]) << 32 | u64::from(r[1]), (u64::from(r[2]) << 32 | u64::from(r[3])) as i64)).collect()
            } else {
                rows::<3>(elst, 4)?.into_iter().map(|r| (r[0].into(), i64::from(r[1] as i32))).collect()
            };
            delay = match edits[..] {
                [] => 0,
                [(_, from)] if from >= 0 => -from,
                [(empty, -1), (_, from)] if from >= 0 => (empty as i128 * i128::from(scale) / i128::from(movie)) as i64 - from,
                _ => return None,
            };
        }
        Some(Track { video, scale, delay, samples })
    }

    /// When a sample is shown, in seconds.
    fn time(&self, s: &Sample) -> f64 {
        (s.dts + i64::from(s.shift) + self.delay) as f64 / f64::from(self.scale)
    }

    /// The samples shown from `from` to `to`. Of a video, `from` is the time of a keyframe.
    fn part(&self, from: f64, to: f64) -> Range<usize> {
        let first = self.samples.iter().position(|s| s.key && self.time(s) > from - 1e-6).unwrap_or(self.samples.len());
        // Samples are kept in the order of decoding: one needed by the last shown comes before it.
        let last = self.samples.iter().rposition(|s| self.time(s) < to - 1e-6).map_or(0, |i| i + 1);
        first..last.max(first)
    }

    /// The box of the track with only the samples of `part`, which are at `places` in the new file.
    fn write(&self, trak: &[u8], part: &[Sample], places: &[u64], wide: bool, movie: u32, from: f64, to: f64) -> Option<Vec<u8>> {
        let units = |secs: f64| (secs.max(0.0) * f64::from(movie)).round() as u32;
        let mut edits = Vec::new();
        if let Some(first) = part.first() {
            let gap = self.time(first) - from;
            if units(gap) > 0 {
                edits.push([units(gap), u32::MAX, 0x10000]);
            }
            let end = part.iter().map(|s| self.time(s) + f64::from(s.lasts) / f64::from(self.scale)).fold(0.0, f64::max).min(to);
            edits.push([units(end - self.time(first)), first.shift.max(0) as u32, 0x10000]);
        }
        let shown: u64 = edits.iter().map(|e| u64::from(e[0])).sum();
        let lasts: u64 = part.iter().map(|s| u64::from(s.lasts)).sum();

        let mut out = Vec::new();
        for (name, body) in boxes(trak) {
            match name {
                b"tkhd" => {
                    out.extend(boxed(name, &with_duration(body, 20, 28, shown)?));
                    out.extend(boxed(b"edts", &table(b"elst", &[0], &edits)));
                }
                b"edts" => {}
                b"mdia" => {
                    let mut mdia = Vec::new();
                    for (name, body) in boxes(body) {
                        match name {
                            b"mdhd" => mdia.extend(boxed(name, &with_duration(body, 16, 24, lasts)?)),
                            b"minf" => {
                                let mut minf = Vec::new();
                                for (name, body) in boxes(body) {
                                    let new = if name == b"stbl" { self.index(body, part, places, wide) } else { body.to_vec() };
                                    minf.extend(boxed(name, &new));
                                }
                                mdia.extend(boxed(name, &minf));
                            }
                            _ => mdia.extend(boxed(name, body)),
                        }
                    }
                    out.extend(boxed(name, &mdia));
                }
                _ => out.extend(boxed(name, body)),
            }
        }
        Some(boxed(b"trak", &out))
    }

    fn index(&self, stbl: &[u8], part: &[Sample], places: &[u64], wide: bool) -> Vec<u8> {
        let count = part.len() as u32;
        let mut out = boxed(b"stsd", find(stbl, &[b"stsd"]).unwrap_or_default());
        out.extend(table(b"stts", &[0], &runs(part.iter().map(|s| s.lasts))));
        if self.samples.iter().any(|s| !s.key) {
            let keys: Vec<[u32; 1]> = part.iter().zip(1..).filter(|(s, _)| s.key).map(|(_, n)| [n]).collect();
            out.extend(table(b"stss", &[0], &keys));
        }
        if part.iter().any(|s| s.shift != 0) {
            // The second version has shifts below zero.
            let version = if part.iter().any(|s| s.shift < 0) { 1 << 24 } else { 0 };
            out.extend(table(b"ctts", &[version], &runs(part.iter().map(|s| s.shift as u32))));
        }
        // Each sample is a chunk of its own.
        out.extend(table(b"stsc", &[0], if part.is_empty() { &[] } else { &[[1, 1, 1]] }));
        out.extend(table(b"stsz", &[0, 0], &part.iter().map(|s| [s.size]).collect::<Vec<_>>()));
        if wide {
            out.extend(table(b"co64", &[0], &places.iter().map(|p| [(p >> 32) as u32, *p as u32]).collect::<Vec<_>>()));
        } else {
            out.extend(table(b"stco", &[0], &places.iter().map(|p| [*p as u32]).collect::<Vec<_>>()));
        }
        // What decoding AAC from the middle needs is said of all samples at once.
        if let (Some(groups), Some(of)) = (find(stbl, &[b"sgpd"]), find(stbl, &[b"sbgp"]))
            && let (Some(0), Some([[_, group]])) = (of.first(), rows::<2>(of, 8).as_deref())
        {
            out.extend(boxed(b"sgpd", groups));
            let kind = u32_at(of, 4).unwrap_or(0);
            out.extend(table(b"sbgp", &[0, kind], &[[count, *group]]));
        }
        out
    }
}

/// The index of a file.
pub struct Movie {
    path: PathBuf,
    ftyp: Vec<u8>,
    moov: Vec<u8>,
    scale: u32,
    tracks: Vec<Track>,
    pub secs: f64,
    /// Seconds a cut can start at.
    pub keys: Vec<f64>,
}

impl Movie {
    pub fn open(path: &Path) -> Result<Movie, String> {
        let bad = || t::not_our_clip().to_owned();
        let (ftyp, moov) = heads(path).map_err(|e| t::file_unread(e))?;
        let moov = moov.ok_or_else(bad)?;
        Movie::read(path, ftyp, moov).ok_or_else(bad)
    }

    fn read(path: &Path, ftyp: Vec<u8>, moov: Vec<u8>) -> Option<Movie> {
        let scale = scale(find(&moov, &[b"mvhd"])?)?;
        let traks = boxes(&moov).into_iter().filter(|(n, _)| n == b"trak");
        let tracks = traks.map(|(_, t)| Track::read(t, scale)).collect::<Option<Vec<Track>>>()?;
        let video = tracks.iter().find(|t| t.video)?;
        let keys: Vec<f64> = video.samples.iter().filter(|s| s.key).map(|s| video.time(s)).collect();
        let secs = video.samples.iter().map(|s| video.time(s) + f64::from(s.lasts) / f64::from(video.scale)).fold(0.0, f64::max);
        if keys.is_empty() {
            return None;
        }
        Some(Movie { path: path.into(), ftyp, moov, scale, tracks, secs, keys })
    }

    /// Writes what is shown from `from` to `to` to a new file at `path`, starting at the keyframe
    /// at or before that. Gives its seconds and bytes.
    pub fn cut(&self, from: f64, to: f64, path: &Path) -> Result<(f64, u64), String> {
        let from = self.keys.iter().copied().rfind(|k| *k <= from + 1e-6).unwrap_or(self.keys[0]);
        let to = to.min(self.secs);
        let parts: Vec<&[Sample]> = self.tracks.iter().map(|t| &t.samples[t.part(from, to)]).collect();
        // In the order they are in now, so that sound stays beside the picture.
        let mut order: Vec<(u64, usize, usize)> = Vec::new();
        for (t, part) in parts.iter().enumerate() {
            order.extend(part.iter().enumerate().map(|(i, s)| (s.at, t, i)));
        }
        order.sort_unstable();
        let body: u64 = parts.iter().flat_map(|p| p.iter()).map(|s| u64::from(s.size)).sum();
        // Short of 4 GB, with some room for the index, places in the file fit 32 bits.
        let wide = body > 0xf000_0000;
        let index = |start: u64| -> Option<Vec<u8>> {
            let mut places: Vec<Vec<u64>> = parts.iter().map(|p| vec![0; p.len()]).collect();
            let mut at = start;
            for &(_, t, i) in &order {
                places[t][i] = at;
                at += u64::from(parts[t][i].size);
            }
            let mut out = Vec::new();
            let mut tracks = self.tracks.iter().zip(&parts).zip(&places);
            for (name, body) in boxes(&self.moov) {
                match name {
                    b"mvhd" => out.extend(boxed(name, &with_duration(body, 16, 24, ((to - from) * f64::from(self.scale)).round() as u64)?)),
                    b"trak" => {
                        let ((track, part), places) = tracks.next()?;
                        out.extend(track.write(body, part, places, wide, self.scale, from, to)?);
                    }
                    // Chapters, if there are any, are of the whole clip.
                    b"udta" => {}
                    _ => out.extend(boxed(name, body)),
                }
            }
            Some(boxed(b"moov", &out))
        };
        let head = if wide {
            let mut head = [0, 0, 0, 1, b'm', b'd', b'a', b't'].to_vec();
            head.extend((body + 16).to_be_bytes());
            head
        } else {
            let mut head = (body as u32 + 8).to_be_bytes().to_vec();
            head.extend(b"mdat");
            head
        };
        // Its size does not depend on the places in it.
        let index = index(0).and_then(|i| index((self.ftyp.len() + i.len() + head.len()) as u64)).ok_or_else(t::no_index)?;
        let bytes = (self.ftyp.len() + index.len() + head.len()) as u64 + body;

        // Under another name until it is whole.
        let temp = path.with_extension("part");
        let write = || -> std::io::Result<()> {
            let mut from = File::open(&self.path)?;
            let mut out = File::create(&temp)?;
            for piece in [&self.ftyp, &index, &head] {
                out.write_all(piece)?;
            }
            let mut stretches: Vec<(u64, u64)> = Vec::new();
            for &(at, t, i) in &order {
                let size = u64::from(parts[t][i].size);
                match stretches.last_mut() {
                    Some((start, len)) if *start + *len == at => *len += size,
                    _ => stretches.push((at, size)),
                }
            }
            for (at, len) in stretches {
                from.seek(SeekFrom::Start(at))?;
                if std::io::copy(&mut (&mut from).take(len), &mut out)? != len {
                    return Err(std::io::ErrorKind::UnexpectedEof.into());
                }
            }
            drop(out);
            std::fs::rename(&temp, path)
        };
        write().map_err(|e| {
            let _ = std::fs::remove_file(&temp);
            t::file_unwritten(e)
        })?;
        Ok((to - from, bytes))
    }
}

/// The first box of a file, whole, and what is in its index.
fn heads(path: &Path) -> std::io::Result<(Vec<u8>, Option<Vec<u8>>)> {
    let mut file = File::open(path)?;
    let end = file.metadata()?.len();
    let (mut ftyp, mut at) = (Vec::new(), 0);
    while at + 8 <= end {
        file.seek(SeekFrom::Start(at))?;
        let mut head = [0; 16];
        file.read_exact(&mut head[..8])?;
        let mut start = 8;
        let size = match u32::from_be_bytes(head[..4].try_into().unwrap()) {
            // To the end of the file.
            0 => end - at,
            1 => {
                file.read_exact(&mut head[8..])?;
                start = 16;
                u64::from_be_bytes(head[8..].try_into().unwrap())
            }
            size => size.into(),
        };
        if size < start || size > end - at {
            break;
        }
        let mut body = |limit: u64| -> std::io::Result<Vec<u8>> {
            if size > limit {
                return Err(std::io::ErrorKind::InvalidData.into());
            }
            let mut body = vec![0; (size - start) as usize];
            file.read_exact(&mut body)?;
            Ok(body)
        };
        match &head[4..8] {
            b"ftyp" => ftyp = boxed(b"ftyp", &body(1 << 16)?),
            b"moov" => return Ok((ftyp, Some(body(1 << 28)?))),
            _ => {}
        }
        at += size;
    }
    Ok((ftyp, None))
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// The number of a track and of a sample, as what is in the sample.
    fn payload(track: u8, n: usize) -> Vec<u8> {
        let mut data = vec![track; 5 + n % 7];
        data[1..5].copy_from_slice(&(n as u32).to_be_bytes());
        data
    }

    /// A file as the recorder's muxer writes it: a picture 60 times a second shown out of order, a
    /// keyframe every two seconds, and sound that starts a little later.
    pub fn sample_file(path: &Path, secs: usize) {
        let video = (0..secs * 60).map(|n| Sample { at: 0, size: payload(0, n).len() as u32, dts: n as i64 * 256, lasts: 256, shift: [512, 1024, 256, 256][if n % 120 == 0 { 0 } else { n % 3 + 1 }], key: n % 120 == 0 });
        let sound = (0..secs * 48000 / 1024).map(|n| Sample { at: 0, size: payload(1, n).len() as u32, dts: n as i64 * 1024, lasts: 1024, shift: 0, key: true });
        let mut tracks = [
            Track { video: true, scale: 15360, delay: -512, samples: video.collect() },
            Track { video: false, scale: 48000, delay: 480, samples: sound.collect() },
        ];
        let mut order: Vec<(f64, usize, usize)> = Vec::new();
        for (t, track) in tracks.iter().enumerate() {
            order.extend(track.samples.iter().enumerate().map(|(i, s)| (s.dts as f64 / f64::from(track.scale), t, i)));
        }
        order.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let head = |scale: u32, long: usize| {
            let mut head = vec![0; long];
            head[12..16].copy_from_slice(&scale.to_be_bytes());
            head
        };
        let ftyp = boxed(b"ftyp", b"isom");
        let mut file = Vec::new();
        for start in [0, 1] {
            let mut at = if start == 0 { 0 } else { file.len() as u64 };
            for &(_, t, i) in &order {
                tracks[t].samples[i].at = at;
                at += u64::from(tracks[t].samples[i].size);
            }
            let mut moov = boxed(b"mvhd", &head(1000, 100));
            for t in &tracks {
                let mut hdlr = vec![0; 24];
                hdlr[8..12].copy_from_slice(if t.video { b"vide" } else { b"soun" });
                let stbl = boxed(b"stbl", &table::<0>(b"stsd", &[0, 1], &[]));
                let mdia = [boxed(b"mdhd", &head(t.scale, 24)), boxed(b"hdlr", &hdlr), boxed(b"minf", &stbl)].concat();
                let trak = [boxed(b"tkhd", &[0; 84]), boxed(b"mdia", &mdia)].concat();
                let places: Vec<u64> = t.samples.iter().map(|s| s.at).collect();
                moov.extend(t.write(&trak, &t.samples, &places, false, 1000, 0.0, secs as f64).unwrap());
            }
            // The body goes on to the end of the file, without its size.
            // Chapters, which a cut leaves out.
            moov.extend(boxed(b"udta", &boxed(b"chpl", &[0; 9])));
            file = [ftyp.clone(), boxed(b"moov", &moov), boxed(b"free", b""), b"\0\0\0\0mdat".to_vec()].concat();
        }
        for (_, t, i) in order {
            file.extend(payload(t as u8, i));
        }
        std::fs::write(path, file).unwrap();
    }

    /// The numbers of the first and the last sample of each track, if all between are there.
    fn contents(path: &Path) -> Vec<(usize, usize)> {
        let (movie, data) = (Movie::open(path).unwrap(), std::fs::read(path).unwrap());
        let get = |t: usize| {
            let numbers: Vec<usize> = (movie.tracks[t].samples.iter())
                .map(|s| {
                    let d = &data[s.at as usize..][..s.size as usize];
                    let n = u32_at(d, 1).unwrap() as usize;
                    assert_eq!(d, payload(t as u8, n));
                    n
                })
                .collect();
            assert!(numbers.windows(2).all(|w| w[1] == w[0] + 1));
            (numbers[0], numbers[numbers.len() - 1])
        };
        (0..movie.tracks.len()).map(get).collect()
    }

    #[test]
    fn a_cut_keeps_picture_and_sound_together() {
        let dir = std::env::temp_dir().join(format!("clipper-mp4-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (whole, one, two) = (dir.join("a.mp4"), dir.join("b.mp4"), dir.join("c.mp4"));
        sample_file(&whole, 20);
        let movie = Movie::open(&whole).unwrap();
        assert_eq!((movie.keys.len(), movie.keys[3]), (10, 6.0));
        assert_eq!(contents(&whole), [(0, 1199), (0, 936)]);

        // From the keyframe before, at 6 seconds.
        let (secs, bytes) = movie.cut(7.5, 13.0, &one).unwrap();
        assert!((secs - 7.0).abs() < 1e-6, "{secs}");
        assert_eq!(bytes, std::fs::metadata(&one).unwrap().len());
        let [(first, last), sound] = contents(&one)[..] else { panic!() };
        // All that is shown before the end, and one more at most that is needed for it.
        assert!(first == 360 && (779..=781).contains(&last), "{first} {last}");
        // Sound is 10 ms late: its sample 281 is the first after 6 seconds.
        assert_eq!(sound, (281, 608));
        let cut = Movie::open(&one).unwrap();
        assert!(find(&movie.moov, &[b"udta"]).is_some() && find(&cut.moov, &[b"udta"]).is_none());
        assert_eq!(cut.keys, [0.0, 2.0, 4.0, 6.0]);
        for (new, old) in cut.tracks.iter().zip(&movie.tracks) {
            let start = if new.video { 360 } else { 281 };
            let far = new.time(&new.samples[0]) + 6.0 - old.time(&old.samples[start]);
            assert!(far.abs() < 0.001, "{far}");
        }

        // A cut can be cut again, up to its end.
        cut.cut(4.0, 100.0, &two).unwrap();
        assert_eq!(contents(&two)[0], (600, last));
        assert!(!dir.join("b.part").exists());
        assert!(movie.cut(0.0, 5.0, &dir.join("нет").join("d.mp4")).is_err());
        std::fs::write(&whole, "x").unwrap();
        assert!(Movie::open(&whole).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Cuts from a third to two thirds of a real clip: `CLIP=file OUT=file cargo test real_cut -- --ignored`.
    #[test]
    #[ignore]
    fn real_cut() {
        let [clip, out] = ["CLIP", "OUT"].map(|v| PathBuf::from(std::env::var(v).unwrap()));
        assert!(clip != out && !out.exists());
        let movie = Movie::open(&clip).unwrap();
        let (secs, _) = movie.cut(movie.secs / 3.0, movie.secs * 2.0 / 3.0, &out).unwrap();
        let (told, video, audio) = crate::config::inspect_mp4(&out).unwrap();
        assert!((told - secs).abs() < 0.01 && (video, audio) == (1, 4), "{told} {secs} {video} {audio}");
    }
}
