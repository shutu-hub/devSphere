use std::time::{Duration, Instant};

use rtc::{
    interceptor::{JitterBuffer, Packet as InterceptorPacket, TaggedPacket},
    rtp::packet::Packet,
};

const GAP_WAIT: Duration = Duration::from_millis(240);
const MAX_PACKETS: usize = 256;

pub(crate) struct VideoReorder {
    packets: JitterBuffer,
    next: Option<u64>,
    deadline: Option<Instant>,
}

impl VideoReorder {
    pub fn new() -> Self {
        let mut packets = JitterBuffer::new(MAX_PACKETS);
        packets.begin_emitting();
        Self {
            packets,
            next: None,
            deadline: None,
        }
    }

    pub fn push(&mut self, packet: Packet, now: Instant) {
        // The buffer discards duplicate, late and foreign packets.
        let _ = self.packets.push(TaggedPacket {
            now,
            transport: Default::default(),
            message: InterceptorPacket::Rtp(packet).into(),
        });
    }

    pub fn pop_ready(&mut self, now: Instant) -> Option<Packet> {
        let Some(sequence) = self.packets.front_sequence() else {
            self.deadline = None;
            return None;
        };
        if self.next.is_some_and(|expected| sequence > expected) {
            let arrived = self.packets.peek()?.now;
            let deadline = self.deadline.get_or_insert(arrived + GAP_WAIT);
            if now < *deadline {
                return None;
            }
        }
        let next = self.packets.pop()?;
        self.next = Some(sequence + 1);
        self.deadline = None;
        match next.message.packet {
            InterceptorPacket::Rtp(packet) => Some(packet),
            _ => unreachable!("only video RTP enters the reorder buffer"),
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    pub fn reset(&mut self) {
        self.packets.reset();
        self.packets.begin_emitting();
        self.next = None;
        self.deadline = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(sequence_number: u16) -> Packet {
        Packet {
            header: rtc::rtp::header::Header {
                ssrc: 17,
                sequence_number,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    #[test]
    fn direct_and_recovered_packets_release_in_order_across_wrap() {
        let now = Instant::now();
        let mut buffer = VideoReorder::new();
        buffer.push(packet(u16::MAX), now);
        assert_eq!(
            buffer.pop_ready(now).unwrap().header.sequence_number,
            u16::MAX
        );
        buffer.push(packet(1), now);
        assert!(buffer.pop_ready(now).is_none());
        assert_eq!(buffer.deadline(), Some(now + GAP_WAIT));
        let repaired_at = now + Duration::from_millis(100);
        buffer.push(packet(0), repaired_at);
        assert_eq!(
            buffer
                .pop_ready(repaired_at)
                .unwrap()
                .header
                .sequence_number,
            0
        );
        assert_eq!(
            buffer
                .pop_ready(repaired_at)
                .unwrap()
                .header
                .sequence_number,
            1
        );
        assert_eq!(buffer.deadline(), None);
    }

    #[test]
    fn missing_packets_do_not_extend_the_deadline_and_late_repairs_are_discarded() {
        let now = Instant::now();
        let mut buffer = VideoReorder::new();
        buffer.push(packet(1), now);
        assert!(buffer.pop_ready(now).is_some());
        buffer.push(packet(4), now);
        assert!(buffer.pop_ready(now).is_none());
        buffer.push(packet(3), now + Duration::from_millis(200));
        assert!(buffer.pop_ready(now + Duration::from_millis(200)).is_none());
        assert_eq!(
            buffer
                .pop_ready(now + GAP_WAIT)
                .unwrap()
                .header
                .sequence_number,
            3
        );
        buffer.push(packet(2), now + GAP_WAIT);
        assert_eq!(
            buffer
                .pop_ready(now + GAP_WAIT)
                .unwrap()
                .header
                .sequence_number,
            4
        );
        assert!(buffer.pop_ready(now + GAP_WAIT).is_none());
        buffer.reset();
        buffer.push(packet(7), now + GAP_WAIT);
        assert_eq!(
            buffer
                .pop_ready(now + GAP_WAIT)
                .unwrap()
                .header
                .sequence_number,
            7
        );
    }
}
