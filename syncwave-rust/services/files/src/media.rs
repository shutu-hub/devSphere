//! Bounded media sniffing and duration probing for message attachments.
//!
//! Files owns object metadata. Message-purpose uploads may be audio/video;
//! their container type and duration are derived from the staged bytes here,
//! never trusted from the client. The probe supports the formats listed in
//! the current object/files contract and does not transcode object content.

use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Clone, Copy, Debug)]
pub(crate) struct MediaInfo {
    pub(crate) content_type: &'static str,
    pub(crate) duration_ms: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AudioKind {
    Wav,
    Mp3,
    Ogg,
    Flac,
    Amr,
    AmrWb,
    M4a,
}

impl AudioKind {
    const fn content_type(self) -> &'static str {
        match self {
            Self::Wav => "audio/wav",
            Self::Mp3 => "audio/mpeg",
            Self::Ogg => "audio/ogg",
            Self::Flac => "audio/flac",
            Self::Amr => "audio/amr",
            Self::AmrWb => "audio/amr-wb",
            Self::M4a => "audio/mp4",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum VideoKind {
    Mp4,
    Webm,
}

impl VideoKind {
    const fn content_type(self) -> &'static str {
        match self {
            Self::Mp4 => "video/mp4",
            Self::Webm => "video/webm",
        }
    }
}

pub(crate) fn sniff_video(path: &Path) -> Option<&'static str> {
    read_prefix(path, 16).and_then(|prefix| classify_video(&prefix).map(VideoKind::content_type))
}

pub(crate) fn probe_message_media(path: &Path) -> Option<MediaInfo> {
    let prefix = read_prefix(path, 16)?;
    if let Some(kind) = classify_audio(&prefix) {
        let data = std::fs::read(path).ok()?;
        let duration_ms = match kind {
            AudioKind::Wav => wav_duration_ms(&data),
            AudioKind::Mp3 => mp3_duration_ms(&data),
            AudioKind::Ogg => ogg_duration_ms(&data),
            AudioKind::Flac => flac_duration_ms(&data),
            AudioKind::Amr => amr_duration_ms(&data, false),
            AudioKind::AmrWb => amr_duration_ms(&data, true),
            AudioKind::M4a => mp4_duration_ms(&data),
        };
        return Some(MediaInfo {
            content_type: kind.content_type(),
            duration_ms,
        });
    }
    if let Some(kind) = classify_video(&prefix) {
        let data = std::fs::read(path).ok()?;
        let duration_ms = match kind {
            VideoKind::Mp4 => mp4_duration_ms(&data),
            VideoKind::Webm => webm_duration_ms(&data),
        };
        let content_type = match (kind, mp4_track_kinds(&data)) {
            (VideoKind::Mp4, Some((true, false))) => "audio/mp4",
            _ => kind.content_type(),
        };
        return Some(MediaInfo {
            content_type,
            duration_ms,
        });
    }
    None
}

fn read_prefix(path: &Path, max_bytes: usize) -> Option<Vec<u8>> {
    let mut file = File::open(path).ok()?;
    let mut prefix = vec![0u8; max_bytes];
    let read = file.read(&mut prefix).ok()?;
    prefix.truncate(read);
    Some(prefix)
}

fn classify_audio(prefix: &[u8]) -> Option<AudioKind> {
    if prefix.len() >= 12 && &prefix[0..4] == b"RIFF" && &prefix[8..12] == b"WAVE" {
        return Some(AudioKind::Wav);
    }
    if prefix.starts_with(b"OggS") {
        return Some(AudioKind::Ogg);
    }
    if prefix.starts_with(b"fLaC") {
        return Some(AudioKind::Flac);
    }
    if prefix.starts_with(b"#!AMR-WB") {
        return Some(AudioKind::AmrWb);
    }
    if prefix.starts_with(b"#!AMR\n") {
        return Some(AudioKind::Amr);
    }
    if prefix.starts_with(b"ID3") {
        return Some(AudioKind::Mp3);
    }
    if prefix.len() >= 12 && &prefix[4..8] == b"ftyp" {
        if &prefix[8..12] == b"M4A " || &prefix[8..12] == b"M4B " || &prefix[8..12] == b"M4P " {
            return Some(AudioKind::M4a);
        }
    }
    if prefix.len() >= 4 && parse_mp3_header(prefix, 0).is_some() {
        return Some(AudioKind::Mp3);
    }
    None
}

fn classify_video(prefix: &[u8]) -> Option<VideoKind> {
    if prefix.len() >= 12 && &prefix[4..8] == b"ftyp" {
        return Some(VideoKind::Mp4);
    }
    if prefix.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some(VideoKind::Webm);
    }
    None
}

fn samples_to_ms(samples: u64, sample_rate: u64) -> Option<i64> {
    if samples == 0 || sample_rate == 0 {
        return None;
    }
    let ms = (u128::from(samples) * 1_000) / u128::from(sample_rate);
    i64::try_from(ms).ok().filter(|ms| *ms > 0)
}

fn wav_duration_ms(data: &[u8]) -> Option<i64> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return None;
    }
    let mut offset = 12usize;
    let mut byte_rate = 0u64;
    let mut data_bytes = 0u64;
    while offset.checked_add(8)? <= data.len() {
        let size = u32::from_le_bytes(data.get(offset + 4..offset + 8)?.try_into().ok()?) as usize;
        let body = offset.checked_add(8)?;
        let end = body.checked_add(size)?;
        if end > data.len() {
            return None;
        }
        let id = &data[offset..offset + 4];
        if id == b"fmt " && size >= 16 {
            byte_rate = u64::from(u32::from_le_bytes(
                data.get(body + 8..body + 12)?.try_into().ok()?,
            ));
        } else if id == b"data" {
            data_bytes = data_bytes.saturating_add(u64::from(size as u32));
        }
        offset = end.checked_add(size & 1)?;
    }
    if byte_rate == 0 || data_bytes == 0 {
        return None;
    }
    i64::try_from((u128::from(data_bytes) * 1_000) / u128::from(byte_rate))
        .ok()
        .filter(|ms| *ms > 0)
}

struct Mp3Header {
    frame_len: usize,
    samples: u64,
    sample_rate: u64,
}

fn parse_mp3_header(data: &[u8], offset: usize) -> Option<Mp3Header> {
    let header = data.get(offset..offset + 4)?;
    if header[0] != 0xFF || header[1] & 0xE0 != 0xE0 {
        return None;
    }
    let version = (header[1] >> 3) & 0x03;
    let layer = (header[1] >> 1) & 0x03;
    if version == 1 || layer == 0 {
        return None;
    }
    let bitrate_index = usize::from(header[2] >> 4);
    let sample_rate_index = usize::from((header[2] >> 2) & 0x03);
    if bitrate_index == 0 || bitrate_index == 15 || sample_rate_index == 3 {
        return None;
    }
    let sample_rates: [u64; 3] = match version {
        3 => [44_100, 48_000, 32_000],
        2 => [22_050, 24_000, 16_000],
        0 => [11_025, 12_000, 8_000],
        _ => return None,
    };
    let bitrates_kbps: &[u16] = match (version, layer) {
        (3, 3) => &[
            0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448,
        ],
        (3, 2) => &[
            0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384,
        ],
        (3, 1) => &[
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ],
        (_, 3) => &[
            0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256,
        ],
        _ => &[0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    };
    let sample_rate = sample_rates[sample_rate_index];
    let bitrate = u64::from(*bitrates_kbps.get(bitrate_index)?) * 1_000;
    if bitrate == 0 {
        return None;
    }
    let padding = u64::from((header[2] >> 1) & 0x01);
    let (frame_len, samples) = match layer {
        3 => (((12 * bitrate / sample_rate) + padding) * 4, 384),
        2 => ((144 * bitrate / sample_rate) + padding, 1_152),
        1 => {
            let coefficient = if version == 3 { 144 } else { 72 };
            (
                (coefficient * bitrate / sample_rate) + padding,
                if version == 3 { 1_152 } else { 576 },
            )
        }
        _ => return None,
    };
    let frame_len = usize::try_from(frame_len).ok()?;
    if frame_len < 4 {
        return None;
    }
    Some(Mp3Header {
        frame_len,
        samples,
        sample_rate,
    })
}

fn mp3_duration_ms(data: &[u8]) -> Option<i64> {
    let mut offset = 0usize;
    if data.starts_with(b"ID3") {
        let size = syncsafe_size(data.get(6..10)?)?;
        let footer = data.get(5).is_some_and(|flags| flags & 0x10 != 0);
        offset = 10usize
            .checked_add(size)?
            .checked_add(if footer { 10 } else { 0 })?;
        if offset > data.len() {
            return None;
        }
    }
    let mut first = None;
    let mut scan = offset;
    while scan + 4 <= data.len() {
        if let Some(header) = parse_mp3_header(data, scan) {
            let next = scan.checked_add(header.frame_len)?;
            if next <= data.len()
                && (next + 4 > data.len() || parse_mp3_header(data, next).is_some())
            {
                first = Some((scan, header));
                break;
            }
        }
        scan += 1;
    }
    let (mut cursor, first) = first?;
    let sample_rate = first.sample_rate;
    let mut samples = 0u64;
    let mut frames = 0u64;
    while cursor + 4 <= data.len() {
        let Some(header) = parse_mp3_header(data, cursor) else {
            break;
        };
        if header.sample_rate != sample_rate {
            break;
        }
        let Some(next) = cursor.checked_add(header.frame_len) else {
            break;
        };
        if next > data.len() {
            break;
        }
        samples = samples.saturating_add(header.samples);
        frames += 1;
        cursor = next;
    }
    if frames == 0 {
        return None;
    }
    samples_to_ms(samples, sample_rate)
}

fn syncsafe_size(bytes: &[u8]) -> Option<usize> {
    let mut size = 0usize;
    for byte in bytes {
        if byte & 0x80 != 0 {
            return None;
        }
        size = size.checked_mul(128)?.checked_add(usize::from(*byte))?;
    }
    Some(size)
}

fn ogg_duration_ms(data: &[u8]) -> Option<i64> {
    let mut offset = 0usize;
    let mut sample_rate = None;
    let mut pre_skip = 0u64;
    let mut last_granule = None;
    let mut is_opus = false;
    let mut identified = false;
    while offset.checked_add(27)? <= data.len() {
        if &data[offset..offset + 4] != b"OggS" || data[offset + 4] != 0 {
            return None;
        }
        let granule = u64::from_le_bytes(data.get(offset + 6..offset + 14)?.try_into().ok()?);
        let segments = usize::from(data[offset + 26]);
        let table_start = offset + 27;
        let table_end = table_start.checked_add(segments)?;
        let table = data.get(table_start..table_end)?;
        let payload_len = table.iter().try_fold(0usize, |sum, segment| {
            sum.checked_add(usize::from(*segment))
        })?;
        let payload_start = table_end;
        let page_end = payload_start.checked_add(payload_len)?;
        let payload = data.get(payload_start..page_end)?;
        if !identified {
            if payload.len() >= 16 && payload[0] == 1 && &payload[1..7] == b"vorbis" {
                sample_rate = Some(u64::from(u32::from_le_bytes(
                    payload[12..16].try_into().ok()?,
                )));
                identified = true;
            } else if payload.len() >= 12 && &payload[0..8] == b"OpusHead" {
                pre_skip = u64::from(u16::from_le_bytes(payload[10..12].try_into().ok()?));
                sample_rate = Some(48_000);
                is_opus = true;
                identified = true;
            }
        }
        if granule != u64::MAX {
            last_granule = Some(granule);
        }
        offset = page_end;
    }
    let sample_rate = sample_rate?;
    let last_granule = last_granule?;
    let samples = if is_opus {
        last_granule.saturating_sub(pre_skip)
    } else {
        last_granule
    };
    samples_to_ms(samples, sample_rate)
}

fn flac_duration_ms(data: &[u8]) -> Option<i64> {
    if !data.starts_with(b"fLaC") {
        return None;
    }
    let mut offset = 4usize;
    while let Some(header) = data.get(offset..offset + 4) {
        let block_type = header[0] & 0x7F;
        let last = header[0] & 0x80 != 0;
        let length =
            (usize::from(header[1]) << 16) | (usize::from(header[2]) << 8) | usize::from(header[3]);
        let body = offset.checked_add(4)?;
        let end = body.checked_add(length)?;
        let block = data.get(body..end)?;
        if block_type == 0 && block.len() >= 18 {
            let packed = u64::from_be_bytes(block.get(10..18)?.try_into().ok()?);
            let sample_rate = (packed >> 44) & 0xFFFFF;
            let total_samples = packed & 0xF_FFFF_FFFF;
            return samples_to_ms(total_samples, sample_rate);
        }
        if last {
            break;
        }
        offset = end;
    }
    None
}

fn amr_duration_ms(data: &[u8], wideband: bool) -> Option<i64> {
    let offset = if wideband {
        if !data.starts_with(b"#!AMR-WB\n") {
            return None;
        }
        9usize
    } else {
        if !data.starts_with(b"#!AMR\n") {
            return None;
        }
        6usize
    };
    let sizes: [usize; 16] = if wideband {
        [17, 23, 32, 36, 40, 46, 50, 58, 60, 5, 0, 0, 0, 0, 0, 0]
    } else {
        [12, 13, 15, 17, 19, 20, 26, 31, 5, 0, 0, 0, 0, 0, 0, 0]
    };
    let mut cursor = offset;
    let mut frames = 0u64;
    while cursor < data.len() {
        let frame_type = usize::from(*data.get(cursor)?);
        let size = *sizes.get(frame_type)?;
        if size == 0 || cursor.checked_add(size)? > data.len() {
            break;
        }
        cursor += size;
        frames += 1;
    }
    if frames == 0 {
        return None;
    }
    i64::try_from(frames.saturating_mul(20))
        .ok()
        .filter(|ms| *ms > 0)
}

fn find_box(data: &[u8], start: usize, end: usize, wanted: &[u8; 4]) -> Option<(usize, usize)> {
    let mut offset = start;
    while offset.checked_add(8)? <= end {
        let size32 = u32::from_be_bytes(data.get(offset..offset + 4)?.try_into().ok()?);
        let box_type = data.get(offset + 4..offset + 8)?;
        let (header, size) = if size32 == 1 {
            let size64 = u64::from_be_bytes(data.get(offset + 8..offset + 16)?.try_into().ok()?);
            (16usize, usize::try_from(size64).ok()?)
        } else if size32 == 0 {
            (8usize, end.checked_sub(offset)?)
        } else {
            (8usize, usize::try_from(size32).ok()?)
        };
        if size < header {
            return None;
        }
        let box_end = offset.checked_add(size)?;
        if box_end > end {
            return None;
        }
        if box_type == wanted {
            return Some((offset + header, box_end));
        }
        offset = box_end;
    }
    None
}

fn mp4_track_kinds(data: &[u8]) -> Option<(bool, bool)> {
    let (moov_start, moov_end) = find_box(data, 0, data.len(), b"moov")?;
    let mut has_audio = false;
    let mut has_video = false;
    let mut has_track = false;
    let mut offset = moov_start;
    while offset.checked_add(8)? <= moov_end {
        let size32 = u32::from_be_bytes(data.get(offset..offset + 4)?.try_into().ok()?);
        let box_type = data.get(offset + 4..offset + 8)?;
        let (header, size) = if size32 == 1 {
            let size64 = u64::from_be_bytes(data.get(offset + 8..offset + 16)?.try_into().ok()?);
            (16usize, usize::try_from(size64).ok()?)
        } else if size32 == 0 {
            (8usize, moov_end.checked_sub(offset)?)
        } else {
            (8usize, usize::try_from(size32).ok()?)
        };
        if size < header {
            return None;
        }
        let box_end = offset.checked_add(size)?;
        if box_end > moov_end {
            return None;
        }
        if box_type == b"trak" {
            has_track = true;
            let content = offset + header;
            if let Some((mdia_start, mdia_end)) = find_box(data, content, box_end, b"mdia") {
                if let Some((hdlr_start, hdlr_end)) = find_box(data, mdia_start, mdia_end, b"hdlr")
                {
                    if hdlr_end >= hdlr_start.saturating_add(12) {
                        let handler = data.get(hdlr_start + 8..hdlr_start + 12)?;
                        if handler == b"soun" {
                            has_audio = true;
                        } else if handler == b"vide" {
                            has_video = true;
                        }
                    }
                }
            }
        }
        offset = box_end;
    }
    has_track.then_some((has_audio, has_video))
}

fn mp4_duration_ms(data: &[u8]) -> Option<i64> {
    let (moov_start, moov_end) = find_box(data, 0, data.len(), b"moov")?;
    let (mvhd_start, mvhd_end) = find_box(data, moov_start, moov_end, b"mvhd")?;
    let mvhd = data.get(mvhd_start..mvhd_end)?;
    if mvhd.len() < 4 {
        return None;
    }
    let version = mvhd[0];
    let (timescale, duration) = if version == 1 {
        let fields = mvhd.get(20..32)?;
        let timescale = u32::from_be_bytes(fields[0..4].try_into().ok()?);
        let duration = u64::from_be_bytes(fields[4..12].try_into().ok()?);
        (u64::from(timescale), duration)
    } else if version == 0 {
        let fields = mvhd.get(12..20)?;
        let timescale = u32::from_be_bytes(fields[0..4].try_into().ok()?);
        let duration = u32::from_be_bytes(fields[4..8].try_into().ok()?);
        (u64::from(timescale), u64::from(duration))
    } else {
        return None;
    };
    samples_to_ms(duration, timescale)
}

fn webm_duration_ms(data: &[u8]) -> Option<i64> {
    if !data.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return None;
    }
    let (ebml_id, ebml_len) = read_id(data, 0)?;
    if ebml_id != 0x1A45DFA3 {
        return None;
    }
    let (ebml_size, ebml_size_len) = read_size(data, ebml_len)?;
    let ebml_end = ebml_len
        .checked_add(ebml_size_len)?
        .checked_add(usize::try_from(ebml_size).ok()?)?;
    let (segment_id, segment_len) = read_id(data, ebml_end)?;
    if segment_id != 0x18538067 {
        return None;
    }
    let segment_size_offset = ebml_end.checked_add(segment_len)?;
    let (segment_size, segment_size_len) = read_size(data, segment_size_offset)?;
    let segment_start = segment_size_offset.checked_add(segment_size_len)?;
    let segment_end = if segment_size == u64::MAX {
        data.len()
    } else {
        segment_start.checked_add(usize::try_from(segment_size).ok()?)?
    };
    let segment_end = segment_end.min(data.len());
    let mut offset = segment_start;
    while offset + 2 <= segment_end {
        let (id, id_len) = read_id(data, offset)?;
        let (size, size_len) = read_size(data, offset + id_len)?;
        let body = offset.checked_add(id_len)?.checked_add(size_len)?;
        let body_end = if size == u64::MAX {
            segment_end
        } else {
            body.checked_add(usize::try_from(size).ok()?)?
                .min(segment_end)
        };
        if id == 0x1549A966 {
            return webm_info_duration(data, body, body_end);
        }
        if body_end <= offset {
            break;
        }
        offset = body_end;
    }
    None
}

fn webm_info_duration(data: &[u8], start: usize, end: usize) -> Option<i64> {
    let mut offset = start;
    let mut timecode_scale = 1_000_000u64;
    let mut duration = None;
    while offset + 2 <= end {
        let (id, id_len) = read_id(data, offset)?;
        let (size, size_len) = read_size(data, offset + id_len)?;
        let body = offset.checked_add(id_len)?.checked_add(size_len)?;
        if size == u64::MAX {
            return None;
        }
        let body_end = body.checked_add(usize::try_from(size).ok()?)?.min(end);
        let value = data.get(body..body_end)?;
        match id {
            0x2AD7B1 => {
                if value.is_empty() || value.len() > 8 {
                    return None;
                }
                let mut scale = 0u64;
                for byte in value {
                    scale = scale.checked_mul(256)?.checked_add(u64::from(*byte))?;
                }
                timecode_scale = scale;
            }
            0x4489 => {
                duration = match value.len() {
                    4 => Some(f64::from(f32::from_be_bytes(value.try_into().ok()?))),
                    8 => Some(f64::from_be_bytes(value.try_into().ok()?)),
                    _ => return None,
                };
            }
            _ => {}
        }
        if body_end <= offset {
            break;
        }
        offset = body_end;
    }
    let duration = duration?;
    if !duration.is_finite() || duration <= 0.0 || timecode_scale == 0 {
        return None;
    }
    let ms = duration * (timecode_scale as f64) / 1_000_000.0;
    if !ms.is_finite() || ms < 1.0 {
        return None;
    }
    i64::try_from(ms.round() as i64).ok()
}

fn read_id(data: &[u8], offset: usize) -> Option<(u64, usize)> {
    let first = *data.get(offset)?;
    let length = first.leading_zeros() as usize + 1;
    if length > 4 || offset.checked_add(length)? > data.len() {
        return None;
    }
    let mut value = 0u64;
    for byte in data.get(offset..offset + length)? {
        value = (value << 8) | u64::from(*byte);
    }
    Some((value, length))
}

fn read_size(data: &[u8], offset: usize) -> Option<(u64, usize)> {
    let first = *data.get(offset)?;
    let length = first.leading_zeros() as usize + 1;
    if length > 8 || offset.checked_add(length)? > data.len() {
        return None;
    }
    let mask = 0x7Fu8 >> (length - 1);
    let mut value = u64::from(first & mask);
    let mut all_ones = (first & mask) == mask;
    for byte in data.get(offset + 1..offset + length)? {
        value = (value << 8) | u64::from(*byte);
        all_ones &= *byte == 0xFF;
    }
    if all_ones {
        return Some((u64::MAX, length));
    }
    Some((value, length))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn wav(duration_ms: u32) -> Vec<u8> {
        let byte_rate = 16_000u32;
        let data_len = byte_rate * duration_ms / 1_000;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVE");
        bytes.extend_from_slice(b"fmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&16_000u32.to_le_bytes());
        bytes.extend_from_slice(&byte_rate.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.extend(std::iter::repeat_n(0u8, data_len as usize));
        bytes
    }

    fn mp4(timescale: u32, duration: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&24u32.to_be_bytes());
        bytes.extend_from_slice(b"ftyp");
        bytes.extend_from_slice(b"isom");
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes.extend_from_slice(b"isom");
        bytes.extend_from_slice(b"iso2");
        let mut mvhd = vec![0u8; 100];
        mvhd[12..16].copy_from_slice(&timescale.to_be_bytes());
        mvhd[16..20].copy_from_slice(&duration.to_be_bytes());
        let mut moov = Vec::new();
        moov.extend_from_slice(&(8u32 + 8 + mvhd.len() as u32).to_be_bytes());
        moov.extend_from_slice(b"moov");
        moov.extend_from_slice(&(8u32 + mvhd.len() as u32).to_be_bytes());
        moov.extend_from_slice(b"mvhd");
        moov.extend_from_slice(&mvhd);
        bytes.extend_from_slice(&moov);
        bytes
    }

    fn probe_bytes(bytes: &[u8]) -> Option<MediaInfo> {
        let mut file = tempfile::NamedTempFile::new().expect("temp file");
        file.write_all(bytes).expect("write fixture");
        file.flush().expect("flush fixture");
        probe_message_media(file.path())
    }

    #[test]
    fn wav_and_mp4_message_media_are_probed_with_duration() {
        let voice = probe_bytes(&wav(250)).expect("wav media");
        assert_eq!(voice.content_type, "audio/wav");
        assert_eq!(voice.duration_ms, Some(250));

        let video = probe_bytes(&mp4(1_000, 1_500)).expect("mp4 media");
        assert_eq!(video.content_type, "video/mp4");
        assert_eq!(video.duration_ms, Some(1_500));

        assert!(probe_bytes(b"not media").is_none());
    }

    #[test]
    fn recognized_media_with_missing_duration_stays_unusable_as_voice_or_video() {
        let mut voice = wav(250);
        voice[36..40].fill(0);
        let voice = probe_bytes(&voice).expect("wav media type");
        assert_eq!(voice.content_type, "audio/wav");
        assert_eq!(voice.duration_ms, None);

        let mut video = mp4(1_000, 1_500);
        let mvhd = video.len() - 100;
        video[mvhd + 12..mvhd + 16].fill(0);
        let video = probe_bytes(&video).expect("mp4 media type");
        assert_eq!(video.content_type, "video/mp4");
        assert_eq!(video.duration_ms, None);
    }

    #[test]
    fn video_and_audio_prefixes_are_distinguished_before_duration_probe() {
        assert_eq!(
            classify_audio(b"RIFF\0\0\0\0WAVEfmt "),
            Some(AudioKind::Wav)
        );
        assert_eq!(classify_audio(b"OggS\0\x02"), Some(AudioKind::Ogg));
        assert_eq!(classify_audio(b"#!AMR-WB\n"), Some(AudioKind::AmrWb));
        assert_eq!(classify_video(b"\0\0\0\x18ftypisom"), Some(VideoKind::Mp4));
        assert_eq!(
            classify_video(&[0x1A, 0x45, 0xDF, 0xA3]),
            Some(VideoKind::Webm)
        );
        let mut m4a = b"\0\0\0\x18ftypM4A \0\0\0\0".to_vec();
        m4a.resize(16, 0);
        assert_eq!(classify_audio(&m4a), Some(AudioKind::M4a));
    }

    #[test]
    fn amr_frame_count_produces_duration() {
        let mut bytes = b"#!AMR\n".to_vec();
        let frame = [0u8; 12];
        bytes.extend_from_slice(&frame);
        bytes.extend_from_slice(&frame);
        assert_eq!(amr_duration_ms(&bytes, false), Some(40));
    }
}
