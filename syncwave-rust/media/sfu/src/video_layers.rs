use bytes::{Bytes, BytesMut};
use std::time::{Duration, Instant};

const RATE_WINDOW: Duration = Duration::from_secs(1);
const RATE_MAX_AGE: Duration = Duration::from_secs(3);
const UPGRADE_STABILITY: Duration = Duration::from_millis(700);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VideoEncoding {
    Low,
    Medium,
    High,
    Single,
}

#[derive(Default)]
pub(crate) struct MediaRate {
    start: Option<Instant>,
    bytes: u64,
    rate: u64,
}

impl MediaRate {
    pub fn record(&mut self, now: Instant, bytes: usize) {
        let start = self.start.get_or_insert(now);
        let elapsed = now.duration_since(*start);
        if elapsed >= RATE_WINDOW {
            let measured = (u128::from(self.bytes) * 8_000 / elapsed.as_millis()) as u64;
            self.rate = if self.rate == 0 {
                measured
            } else {
                (self.rate * 3 + measured) / 4
            };
            self.bytes = 0;
            *start = now;
        }
        self.bytes += bytes as u64;
    }

    pub fn bits_per_second(&self, now: Instant) -> u64 {
        if self
            .start
            .is_some_and(|start| now.duration_since(start) < RATE_MAX_AGE)
        {
            self.rate
        } else {
            0
        }
    }
}

pub(crate) fn allocate_encoding(
    requested: VideoEncoding,
    previous: VideoEncoding,
    minimum: VideoEncoding,
    rates: [u64; 4],
    remaining: u64,
    pending: &mut Option<(VideoEncoding, Instant)>,
    now: Instant,
) -> VideoEncoding {
    let base = rates[minimum.index()];
    let incremental = |layer: VideoEncoding| rates[layer.index()].saturating_sub(base);
    let threshold = |layer: VideoEncoding| {
        let used = incremental(layer);
        if layer.index() > previous.index() {
            used.saturating_add(rates[layer.index()] / 10)
        } else {
            used
        }
    };
    let desired = VideoEncoding::LAYERS
        .into_iter()
        .rev()
        .find(|layer| {
            layer.index() <= requested.index()
                && rates[layer.index()] > 0
                && threshold(*layer) <= remaining
        })
        .unwrap_or(minimum);
    if desired.index() <= previous.index() {
        *pending = None;
        return desired;
    }
    if !pending.is_some_and(|(layer, _)| layer == desired) {
        *pending = Some((desired, now));
    }
    if pending.is_some_and(|(_, since)| now.duration_since(since) >= UPGRADE_STABILITY) {
        *pending = None;
        desired
    } else {
        previous
    }
}

impl VideoEncoding {
    pub const LAYERS: [Self; 3] = [Self::Low, Self::Medium, Self::High];
    pub const ALL: [Self; 4] = [Self::Low, Self::Medium, Self::High, Self::Single];

    pub fn from_rid(rid: &str) -> Option<Self> {
        match rid {
            "q" => Some(Self::Low),
            "h" => Some(Self::Medium),
            "f" => Some(Self::High),
            _ => None,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn bit(self) -> u8 {
        1 << self.index()
    }

    pub fn select(mask: u8, maximum: Self) -> Self {
        Self::LAYERS[..=maximum.index().min(Self::High.index())]
            .iter()
            .copied()
            .rev()
            .find(|layer| mask & layer.bit() != 0)
            .or_else(|| {
                Self::LAYERS
                    .into_iter()
                    .find(|layer| mask & layer.bit() != 0)
            })
            .unwrap_or(Self::Single)
    }
}

pub(crate) struct Vp8Descriptor {
    keyframe_start: bool,
    picture: Option<(u16, usize)>,
    tl0: Option<usize>,
    key_index: Option<usize>,
}

impl Vp8Descriptor {
    pub fn parse(payload: &[u8]) -> Option<Self> {
        let first = *payload.first()?;
        let mut descriptor = Self {
            keyframe_start: false,
            picture: None,
            tl0: None,
            key_index: None,
        };
        let mut offset = 1;
        if first & 0x80 != 0 {
            let flags = *payload.get(offset)?;
            offset += 1;
            if flags & 0x80 != 0 {
                let byte = *payload.get(offset)?;
                if byte & 0x80 != 0 {
                    let picture = u16::from_be_bytes([byte & 0x7f, *payload.get(offset + 1)?]);
                    descriptor.picture = Some((picture, 2));
                    offset += 2;
                } else {
                    descriptor.picture = Some((u16::from(byte), 1));
                    offset += 1;
                }
            }
            if flags & 0x40 != 0 {
                descriptor.tl0 = Some(offset);
                offset += 1;
            }
            if flags & 0x30 != 0 {
                if flags & 0x10 != 0 {
                    descriptor.key_index = Some(offset);
                }
                offset += 1;
            }
        }
        let frame = payload.get(offset..)?;
        descriptor.keyframe_start = first & 0x1f == 0x10
            && frame.first().is_some_and(|tag| tag & 1 == 0)
            && frame.get(3..6) == Some(&[0x9d, 0x01, 0x2a]);
        (!frame.is_empty()).then_some(descriptor)
    }

    pub fn keyframe_start(&self) -> bool {
        self.keyframe_start
    }
}

#[derive(Default)]
pub(crate) struct Vp8Numbers {
    picture: DescriptorNumber,
    tl0: DescriptorNumber,
    key_index: DescriptorNumber,
}

#[derive(Default)]
struct DescriptorNumber {
    previous: Option<u16>,
    output: Option<u16>,
}

impl DescriptorNumber {
    fn next(&mut self, input: u16, source_mask: u16, output_mask: u16) -> u16 {
        let delta = self
            .previous
            .map_or(1, |previous| input.wrapping_sub(previous) & source_mask);
        let output = self.output.map_or(input, |last| last.wrapping_add(delta)) & output_mask;
        self.previous = Some(input);
        self.output = Some(output);
        output
    }
}

impl Vp8Numbers {
    pub fn switch_source(&mut self) {
        self.picture.previous = None;
        self.tl0.previous = None;
        self.key_index.previous = None;
    }

    pub fn rewrite(&mut self, descriptor: Vp8Descriptor, payload: Bytes) -> Bytes {
        if descriptor.picture.is_none()
            && descriptor.tl0.is_none()
            && descriptor.key_index.is_none()
        {
            return payload;
        }
        let mut output = BytesMut::with_capacity(payload.len() + 1);
        let mut shift = 0;
        if let Some((input, len)) = descriptor.picture {
            let mask = if len == 1 { 0x7f } else { 0x7fff };
            let picture = self.picture.next(input, mask, 0x7fff);
            output.extend_from_slice(&payload[..2]);
            output.extend_from_slice(&(picture | 0x8000).to_be_bytes());
            output.extend_from_slice(&payload[2 + len..]);
            shift = 2 - len;
        } else {
            output.extend_from_slice(&payload);
        }
        if let Some(index) = descriptor.tl0 {
            output[index + shift] = self.tl0.next(u16::from(payload[index]), 0xff, 0xff) as u8;
        }
        if let Some(index) = descriptor.key_index {
            let key = self
                .key_index
                .next(u16::from(payload[index] & 0x1f), 0x1f, 0x1f);
            output[index + shift] = (payload[index] & 0xe0) | key as u8;
        }
        output.freeze()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn media_rate_smooths_a_short_burst_and_expires_without_samples() {
        let now = Instant::now();
        let mut rate = MediaRate::default();
        rate.record(now, 20_000);
        rate.record(now + RATE_WINDOW, 60_000);
        assert_eq!(rate.bits_per_second(now + RATE_WINDOW), 160_000);
        rate.record(now + RATE_WINDOW * 2, 20_000);
        assert_eq!(rate.bits_per_second(now + RATE_WINDOW * 2), 240_000);
        assert_eq!(
            rate.bits_per_second(now + RATE_WINDOW * 2 + RATE_MAX_AGE),
            0
        );
    }

    #[test]
    fn switches_picture_space_and_preserves_fragments_and_wrap() {
        let packets = [
            (
                &[0x90, 0xc0, 0x7f, 255, 0, 0, 0, 0x9d, 1, 0x2a][..],
                false,
                127,
                255,
            ),
            (&[0x80, 0xc0, 0x7f, 255, 1][..], false, 127, 255),
            (&[0x90, 0xc0, 0, 0, 1][..], false, 128, 0),
            (
                &[0x90, 0xc0, 0x9c, 0x33, 99, 0, 0, 0, 0x9d, 1, 0x2a][..],
                true,
                129,
                1,
            ),
            (&[0x90, 0xc0, 0x9c, 0x35, 100, 1][..], false, 131, 2),
        ];
        let mut numbers = Vp8Numbers::default();
        for (payload, switch, expected_picture, expected_tl0) in packets {
            if switch {
                numbers.switch_source();
            }
            let descriptor = Vp8Descriptor::parse(payload).unwrap();
            let outgoing = numbers.rewrite(descriptor, Bytes::from_static(payload));
            let descriptor = Vp8Descriptor::parse(&outgoing).unwrap();
            assert_eq!(descriptor.picture, Some((expected_picture, 2)));
            assert_eq!(outgoing[descriptor.tl0.unwrap()], expected_tl0);
        }
        assert!(Vp8Descriptor::parse(&[0x90, 0xc0, 0xff]).is_none());
    }

    #[test]
    fn chooses_configured_encodings_within_requested_quality() {
        let mask = VideoEncoding::Low.bit() | VideoEncoding::Medium.bit();
        assert_eq!(
            VideoEncoding::select(mask, VideoEncoding::High),
            VideoEncoding::Medium
        );
        assert_eq!(
            VideoEncoding::select(mask, VideoEncoding::Low),
            VideoEncoding::Low
        );
        assert_eq!(
            VideoEncoding::select(0, VideoEncoding::Low),
            VideoEncoding::Single
        );
    }

    #[test]
    fn independent_budgets_reduce_immediately_and_require_stable_recovery() {
        use VideoEncoding::{High, Low, Medium};
        let now = Instant::now();
        let rates = [100_000, 240_000, 0, 0];
        let mut pending = None;
        assert_eq!(
            allocate_encoding(High, Medium, Low, rates, 35_000, &mut pending, now),
            Low
        );
        assert_eq!(
            allocate_encoding(High, Medium, Low, rates, 160_000, &mut None, now),
            Medium
        );
        assert_eq!(
            allocate_encoding(High, Low, Low, rates, 162_000, &mut pending, now),
            Low
        );
        assert!(pending.is_none());
        assert_eq!(
            allocate_encoding(High, Low, Low, rates, 170_000, &mut pending, now),
            Low
        );
        assert_eq!(
            allocate_encoding(
                High,
                Low,
                Low,
                rates,
                170_000,
                &mut pending,
                now + UPGRADE_STABILITY
            ),
            Medium
        );
        assert_eq!(
            allocate_encoding(
                Low,
                Medium,
                Low,
                rates,
                170_000,
                &mut pending,
                now + UPGRADE_STABILITY
            ),
            Low
        );
    }
}
