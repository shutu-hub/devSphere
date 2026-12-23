use std::collections::BTreeSet;

use serde_json::{Value, json};

pub const URI: &str = "http://www.ietf.org/id/draft-holmer-rmcat-transport-wide-cc-extensions-01";

pub struct Report {
    pub from_browser: bool,
    pub statuses: Vec<(u16, bool)>,
}

#[derive(Default)]
pub struct Trace {
    extension: Option<u8>,
    outbound: BTreeSet<u16>,
    inbound: BTreeSet<u16>,
    dropped: BTreeSet<u16>,
    feedback_from_browser: u64,
    feedback_to_browser: u64,
    acked_outbound: BTreeSet<u16>,
    acked_inbound: BTreeSet<u16>,
    reported_drops: BTreeSet<u16>,
}

impl Trace {
    pub fn set_answer(&mut self, sdp: &str) -> super::Result<()> {
        let mut ids = BTreeSet::new();
        for line in sdp.lines() {
            if let Some((id, uri)) = line
                .strip_prefix("a=extmap:")
                .and_then(|line| line.split_once(' '))
                && uri == URI
            {
                ids.insert(
                    id.split('/')
                        .next()
                        .ok_or("missing extension ID")?
                        .parse::<u8>()?,
                );
            }
        }
        if ids.len() > 1 || ids.contains(&0) {
            return Err("fixture requires a common bundled TWCC extension ID".into());
        }
        self.extension = ids.first().copied();
        Ok(())
    }

    pub fn observe_wire(&mut self, datagram: &[u8], sent: bool, dropped: bool) {
        let Some(sequence) = self.extension.and_then(|id| sequence_number(datagram, id)) else {
            return;
        };
        if dropped {
            self.dropped.insert(sequence);
        } else if sent {
            self.outbound.insert(sequence);
        } else {
            self.inbound.insert(sequence);
        }
    }

    pub fn observe_report(&mut self, report: Report) {
        if report.from_browser {
            self.feedback_from_browser += 1;
            for (seq, received) in report.statuses {
                if received && self.outbound.contains(&seq) {
                    self.acked_outbound.insert(seq);
                } else if !received && self.dropped.contains(&seq) {
                    self.reported_drops.insert(seq);
                }
            }
        } else {
            self.feedback_to_browser += 1;
            self.acked_inbound
                .extend(report.statuses.into_iter().filter_map(|(seq, received)| {
                    (received && self.inbound.contains(&seq)).then_some(seq)
                }));
        }
    }

    pub fn snapshot(&self, bitrate: Option<u64>) -> Value {
        json!({
            "extensionId": self.extension, "markedOutbound": self.outbound.len(), "markedInbound": self.inbound.len(),
            "feedbackFromBrowser": self.feedback_from_browser, "feedbackToBrowser": self.feedback_to_browser,
            "ackedOutbound": self.acked_outbound.len(), "ackedInbound": self.acked_inbound.len(),
            "injectedDrops": self.dropped, "reportedDrops": self.reported_drops, "estimateBps": bitrate,
        })
    }
}

fn sequence_number(datagram: &[u8], id: u8) -> Option<u16> {
    let [first, second, ..] = datagram else {
        return None;
    };
    if first & 0xd0 != 0x90 || (192..=223).contains(second) {
        return None;
    }
    let fixed = 12 + 4 * usize::from(first & 15);
    let [profile_hi, profile_lo, length_hi, length_lo, ..] = datagram.get(fixed..)? else {
        return None;
    };
    let profile = u16::from_be_bytes([*profile_hi, *profile_lo]);
    let length = usize::from(u16::from_be_bytes([*length_hi, *length_lo])) * 4;
    let mut extensions = datagram.get(fixed + 4..fixed + 4 + length)?;
    while let Some((&entry, tail)) = extensions.split_first() {
        if entry == 0 {
            extensions = tail;
            continue;
        }
        let (entry_id, size, value) = match profile {
            0xbede if entry >> 4 != 15 => (entry >> 4, usize::from(entry & 15) + 1, tail),
            0x1000..=0x100f => {
                let (&size, value) = tail.split_first()?;
                (entry, usize::from(size), value)
            }
            _ => return None,
        };
        if entry_id == id {
            return Some(u16::from_be_bytes(value.get(..size)?.try_into().ok()?));
        }
        extensions = value.get(size..)?;
    }
    None
}
