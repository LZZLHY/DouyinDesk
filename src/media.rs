//! Structural preflight for self-contained, non-fragmented MP4 files.
//! Skip mdat with seeks. Only moov is kept in memory and both the box count
//! and sample count are bounded. No codec or external process is required.
use std::io::{self, Read, Seek, SeekFrom};

const MAX_INDEX: u64 = 32 * 1024 * 1024;
const MAX_SAMPLES: usize = 4_000_000;
const INVALID: &str = "视频索引损坏或媒体数据被截断";
type Check<T> = Result<T, &'static str>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Media {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub duration: u64,
    pub codec: String,
    pub audio: Option<String>,
    pub bytes: u64,
}

impl Media {
    pub fn verify(&self, duration: u64, expected_audio: bool) -> Check<()> {
        if expected_audio && self.audio.is_none() {
            return Err("资源缺少应有的音频轨道");
        }
        if duration > 0 && self.duration.abs_diff(duration) > (duration / 20).max(1500) {
            return Err("视频时长与作品不符，已放弃此资源");
        }
        Ok(())
    }

    pub fn describe(&self) -> String {
        format!(
            "{}×{} · {} fps · {} · {} · {}",
            self.width,
            self.height,
            crate::quality::fps(self.fps),
            self.codec,
            self.audio.as_deref().unwrap_or("无音轨"),
            crate::quality::size(self.bytes)
        )
    }
}

fn get<const N: usize>(s: &[u8], i: usize) -> Check<[u8; N]> {
    s.get(i..i.checked_add(N).ok_or(INVALID)?)
        .and_then(|b| b.try_into().ok())
        .ok_or(INVALID)
}
fn word(s: &[u8], i: usize) -> Check<u32> {
    Ok(u32::from_be_bytes(get(s, i)?))
}
fn long(s: &[u8], i: usize) -> Check<u64> {
    Ok(u64::from_be_bytes(get(s, i)?))
}

fn bounds(header: &[u8], left: u64) -> Check<(usize, u64)> {
    let (n, len) = match word(header, 0)? {
        0 => (8, left),
        1 => (16, long(header, 8)?),
        n => (8, u64::from(n)),
    };
    if len < n as u64 || len > left {
        return Err(INVALID);
    }
    Ok((n, len))
}

struct Children<'a>(&'a [u8], usize);
impl<'a> Iterator for Children<'a> {
    type Item = Check<([u8; 4], &'a [u8])>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.0.is_empty() {
            return None;
        }
        let bytes = std::mem::take(&mut self.0);
        self.1 += 1;
        if self.1 > 4096 {
            return Some(Err(INVALID));
        }
        Some((|| {
            let (start, len) = bounds(bytes, bytes.len() as u64)?;
            self.0 = &bytes[len as usize..];
            Ok((get(bytes, 4)?, &bytes[start..len as usize]))
        })())
    }
}
fn child<'a>(s: &'a [u8], target: &[u8; 4]) -> Check<&'a [u8]> {
    for result in Children(s, 0) {
        let (tag, data) = result?;
        if &tag == target {
            return Ok(data);
        }
    }
    Err(INVALID)
}

// stsz/stz2 contain individual sample sizes; stsc maps chunks to sample
// counts; stco/co64 locate them. Check every referenced byte against mdat.
struct Sizes<'a> {
    data: &'a [u8],
    fixed: u32,
    bits: u8,
    count: usize,
}
impl<'a> Sizes<'a> {
    fn new(table: &'a [u8]) -> Check<Self> {
        let (data, fixed, bits) = if let Ok(s) = child(table, b"stsz") {
            (s, word(s, 4)?, 32)
        } else {
            let s = child(table, b"stz2")?;
            let bits = word(s, 4)? as u8;
            if !matches!(bits, 4 | 8 | 16) {
                return Err(INVALID);
            }
            (s, 0, bits)
        };
        let count = word(data, 8)? as usize;
        if count == 0
            || count > MAX_SAMPLES
            || (fixed == 0 && data.len() < 12 + (count * bits as usize).div_ceil(8))
        {
            return Err(INVALID);
        }
        Ok(Self {
            data: &data[12..],
            fixed,
            bits,
            count,
        })
    }
    fn at(&self, i: usize) -> Check<u64> {
        if i >= self.count {
            return Err(INVALID);
        }
        let n = if self.fixed != 0 {
            self.fixed
        } else {
            match self.bits {
                4 => u32::from(if i.is_multiple_of(2) {
                    self.data[i / 2] >> 4
                } else {
                    self.data[i / 2] & 15
                }),
                8 => u32::from(self.data[i]),
                16 => u32::from(u16::from_be_bytes(get(self.data, i * 2)?)),
                _ => word(self.data, i * 4)?,
            }
        };
        Ok(u64::from(n))
    }
}

fn samples(table: &[u8], ranges: &[(u64, u64)], descriptions: u32) -> Check<(u64, u64)> {
    let sizes = Sizes::new(table)?;
    let map = child(table, b"stsc")?;
    let entries = word(map, 4)? as usize;
    let (offsets, step) = if let Ok(data) = child(table, b"stco") {
        (data, 4)
    } else {
        (child(table, b"co64")?, 8)
    };
    let chunks = word(offsets, 4)? as usize;
    if entries == 0
        || entries > chunks
        || chunks > sizes.count
        || word(map, 8)? != 1
        || map.len() < 8 + entries * 12
        || offsets.len() < 8 + chunks * step
    {
        return Err(INVALID);
    }
    let (mut index, mut run) = (0usize, 0usize);
    for i in 1..=chunks {
        if run + 1 < entries {
            let next = word(map, 8 + (run + 1) * 12)? as usize;
            if next <= word(map, 8 + run * 12)? as usize || next > chunks {
                return Err(INVALID);
            }
            if i == next {
                run += 1;
            }
        }
        let samples = word(map, 12 + run * 12)? as usize;
        let description = word(map, 16 + run * 12)?;
        if samples == 0
            || samples > sizes.count - index
            || description == 0
            || description > descriptions
        {
            return Err(INVALID);
        }
        let p = 8 + (i - 1) * step;
        let start = if step == 4 {
            word(offsets, p)? as u64
        } else {
            long(offsets, p)?
        };
        let mut end = start;
        for j in index..index + samples {
            end = end.checked_add(sizes.at(j)?).ok_or(INVALID)?;
        }
        index += samples;
        let pos = ranges.partition_point(|r| r.1 <= start);
        if end <= start || ranges.get(pos).is_none_or(|r| start < r.0 || end > r.1) {
            return Err(INVALID);
        }
    }
    if index != sizes.count || run + 1 != entries {
        return Err(INVALID);
    }
    let ts = child(table, b"stts")?;
    let n = word(ts, 4)? as usize;
    if n > sizes.count || ts.len() < 8 + n * 8 {
        return Err(INVALID);
    }
    let (mut frames, mut ticks) = (0u64, 0u64);
    for i in 0..n {
        let count = u64::from(word(ts, 8 + i * 8)?);
        frames += count;
        ticks = ticks
            .checked_add(count * u64::from(word(ts, 12 + i * 8)?))
            .ok_or(INVALID)?;
    }
    if frames != sizes.count as u64 || ticks == 0 {
        return Err(INVALID);
    }
    Ok((frames, ticks))
}

#[derive(Clone, Copy)]
struct FirstSample {
    offset: u64,
    bytes: u64,
    nal_len: usize,
}
fn parse_movie(
    movie: &[u8],
    ranges: &[(u64, u64)],
    bytes: u64,
) -> Check<(Media, Option<FirstSample>)> {
    let mut first_sample = None;
    let mut out = Media {
        bytes,
        ..Default::default()
    };
    let mut tracks = 0;
    for result in Children(movie, 0) {
        let (tag, track) = result?;
        if &tag != b"trak" {
            continue;
        }
        tracks += 1;
        if tracks > 32 {
            return Err(INVALID);
        }
        let media = child(track, b"mdia")?;
        let handler = get::<4>(child(media, b"hdlr")?, 8)?;
        if !matches!(&handler, b"vide" | b"soun") {
            continue;
        }
        let mdhd = child(media, b"mdhd")?;
        let version = mdhd.first().ok_or(INVALID)?;
        let scale = word(
            mdhd,
            match version {
                0 => 12,
                1 => 20,
                _ => return Err(INVALID),
            },
        )? as u64;
        if scale == 0 {
            return Err(INVALID);
        }
        let table = child(child(media, b"minf")?, b"stbl")?;
        let stsd = child(table, b"stsd")?;
        let descriptions = word(stsd, 4)?;
        if !(1..=64).contains(&descriptions) {
            return Err(INVALID);
        }
        let mut entries = Children(&stsd[8..], 0);
        let (codec, entry) = entries.next().ok_or(INVALID)??;
        for _ in 1..descriptions {
            entries.next().ok_or(INVALID)??;
        }
        let (frames, ticks) = samples(table, ranges, descriptions)?;
        if &handler == b"soun" {
            if entry.len() < 28 || &codec == b"enca" {
                return Err(INVALID);
            }
            let label = match &codec {
                b"mp4a" => "AAC",
                b"Opus" => "Opus",
                b"ac-3" => "AC-3",
                b"alac" => "ALAC",
                _ => "音频",
            };
            out.audio = Some(label.to_owned());
            continue;
        }
        if entry.len() < 78 || &codec == b"encv" {
            return Err(INVALID);
        }
        let mut width = u16::from_be_bytes(get(entry, 24)?) as u32;
        let mut height = u16::from_be_bytes(get(entry, 26)?) as u32;
        // Phone cameras may store portrait frames in landscape order and
        // encode the display orientation in the track matrix.
        let tkhd = child(track, b"tkhd")?;
        let matrix = match tkhd.first() {
            Some(0) => 40,
            Some(1) => 52,
            _ => return Err(INVALID),
        };
        if word(tkhd, matrix)? == 0
            && word(tkhd, matrix + 16)? == 0
            && word(tkhd, matrix + 4)? != 0
            && word(tkhd, matrix + 12)? != 0
        {
            std::mem::swap(&mut width, &mut height);
        }
        if width == 0 || height == 0 {
            return Err(INVALID);
        }
        if u64::from(width) * u64::from(height) <= u64::from(out.width) * u64::from(out.height) {
            continue;
        }
        let length_field = match &codec {
            b"avc1" | b"avc3" => Some((child(&entry[78..], b"avcC")?, 4)),
            b"hev1" | b"hvc1" => Some((child(&entry[78..], b"hvcC")?, 21)),
            _ => None,
        };
        first_sample = if let Some((config, offset)) = length_field {
            let nal_len = (config.get(offset).ok_or(INVALID)? & 3) as usize + 1;
            let start = if let Ok(stco) = child(table, b"stco") {
                u64::from(word(stco, 8)?)
            } else {
                long(child(table, b"co64")?, 8)?
            };
            let bytes = Sizes::new(table)?.at(0)?;
            if bytes <= nal_len as u64 {
                return Err(INVALID);
            }
            Some(FirstSample {
                offset: start,
                bytes,
                nal_len,
            })
        } else {
            None
        };
        out.width = width;
        out.height = height;
        out.codec = match &codec {
            b"avc1" | b"avc3" => "H.264",
            b"hev1" | b"hvc1" => "HEVC",
            b"av01" => "AV1",
            b"vp09" => "VP9",
            b"mp4v" => "MPEG-4",
            _ => "其他编码",
        }
        .into();
        out.duration = ticks.checked_mul(1000).ok_or(INVALID)? / scale;
        out.fps = frames as f64 * scale as f64 / ticks as f64;
        if out.duration == 0 || out.fps > 1000.0 {
            return Err(INVALID);
        }
    }
    if out.width == 0 {
        return Err("文件没有可用的视频轨道");
    }
    Ok((out, first_sample))
}

pub fn inspect(input: &mut (impl Read + Seek)) -> io::Result<Check<Media>> {
    let size = input.seek(SeekFrom::End(0))?;
    let (mut offset, mut count) = (0u64, 0usize);
    let mut ranges = Vec::new();
    let mut movie = None;
    while offset < size {
        count += 1;
        if count > 4096 || size - offset < 8 {
            return Ok(Err(INVALID));
        }
        input.seek(SeekFrom::Start(offset))?;
        let mut header = [0u8; 16];
        input.read_exact(&mut header[..8])?;
        if header[..4] == 1u32.to_be_bytes() {
            if size - offset < 16 {
                return Ok(Err(INVALID));
            }
            input.read_exact(&mut header[8..])?;
        }
        let Ok((prefix, len)) = bounds(&header, size - offset) else {
            return Ok(Err(INVALID));
        };
        let body = offset + prefix as u64;
        let end = offset + len;
        if count == 1 && (&header[4..8] != b"ftyp" || end - body < 8) {
            return Ok(Err("未收到有效的 MP4 文件"));
        }
        match &header[4..8] {
            b"mdat" if end > body => ranges.push((body, end)),
            b"moov" => {
                if movie.is_some() || end - body > MAX_INDEX {
                    return Ok(Err("不支持的视频索引"));
                }
                let mut data = vec![0u8; (end - body) as usize];
                input.read_exact(&mut data)?;
                movie = Some(data);
            }
            b"moof" => return Ok(Err("仅支持完整的普通 MP4，已跳过分段资源")),
            _ => {}
        }
        offset = end;
    }
    let parsed = movie
        .as_deref()
        .ok_or(INVALID)
        .and_then(|m| parse_movie(m, &ranges, size));
    let (info, sample) = match parsed {
        Ok(pair) => pair,
        Err(reason) => return Ok(Err(reason)),
    };
    if let Some(first) = sample {
        input.seek(SeekFrom::Start(first.offset))?;
        let mut number = [0u8; 4];
        input.read_exact(&mut number[4 - first.nal_len..])?;
        let size = u64::from(u32::from_be_bytes(number));
        if size == 0 || size + first.nal_len as u64 > first.bytes {
            return Ok(Err(INVALID));
        }
    }
    Ok(Ok(info))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    pub const AV: &[u8] = include_bytes!("../tests/fixtures/av.bin");
    const SILENT: &[u8] = include_bytes!("../tests/fixtures/silent.bin");
    fn probe(data: &[u8]) -> Check<Media> {
        inspect(&mut Cursor::new(data)).unwrap()
    }

    #[test]
    fn recommendation_sample_has_a_five_minute_timeline() {
        let media = probe(include_bytes!("../tests/fixtures/recommend.bin")).unwrap();
        assert_eq!(
            (media.width, media.height, media.duration),
            (320, 180, 303000)
        );
        assert_eq!(media.fps, 1.);
        assert_eq!(media.audio, None);
        assert!(media.verify(303000, false).is_ok());
        assert!(media.verify(303000, true).is_err());
    }

    #[test]
    fn reads_other_codecs_and_display_rotation() {
        let hevc = probe(include_bytes!("../tests/fixtures/hevc.bin")).unwrap();
        assert_eq!(hevc.codec, "HEVC");
        assert!((hevc.fps - 59.94).abs() < 0.01);
        let av1 = probe(include_bytes!("../tests/fixtures/av1.bin")).unwrap();
        assert_eq!((av1.codec.as_str(), av1.fps), ("AV1", 24.));
        let rotated = probe(include_bytes!("../tests/fixtures/rotated.bin")).unwrap();
        assert_eq!((rotated.width, rotated.height), (160, 96));
        let mut zero = AV.to_vec();
        let pos = zero.windows(4).position(|w| w == b"mdat").unwrap() + 4;
        zero[pos..].fill(0);
        assert!(probe(&zero).is_err());
    }

    #[test]
    fn reads_video_and_audio_from_actual_sample_tables() {
        let av = probe(AV).unwrap();
        assert_eq!((av.width, av.height, av.duration), (96, 160, 1000));
        assert_eq!(av.codec, "H.264");
        assert_eq!(av.audio.as_deref(), Some("AAC"));
        assert_eq!(av.fps, 25.);
        assert!(av.verify(950, true).is_ok());
        assert!(av.verify(90000, false).is_err());
        let silent = probe(SILENT).unwrap();
        assert_eq!(
            (silent.width, silent.height, silent.duration),
            (160, 96, 1000)
        );
        assert!(silent.verify(1000, false).is_ok());
        assert!(silent.verify(1000, true).is_err());
    }

    #[test]
    fn rejects_empty_forged_truncated_and_invalid_offsets() {
        assert!(probe(b"1234ftypisom12345678").is_err());
        for n in 0..AV.len() {
            assert!(probe(&AV[..n]).is_err(), "accepted {n}");
        }
        for tag in [b"stco", b"stsc", b"stsz", b"stts", b"stsd"] {
            let mut corrupt = AV.to_vec();
            let pos = corrupt.windows(4).position(|w| w == tag).unwrap();
            corrupt[pos + 8..pos + 12].fill(0xff);
            assert!(probe(&corrupt).is_err(), "{tag:?}");
        }
        let mut bad = AV.to_vec();
        let at = bad.windows(4).position(|w| w == b"stco").unwrap() + 12;
        bad[at..at + 4].copy_from_slice(&4u32.to_be_bytes());
        assert!(probe(&bad).is_err());
    }

    #[test]
    fn never_panics_on_invalid_box_lengths() {
        let mut bad = SILENT.to_vec();
        for i in (0..bad.len() - 8).step_by(3) {
            bad[i..i + 8].fill(255);
            let _ = probe(&bad);
            bad[i..i + 8].copy_from_slice(&SILENT[i..i + 8]);
        }
    }
}
