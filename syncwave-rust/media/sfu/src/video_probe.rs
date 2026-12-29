use std::{
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex,
    },
    time::{Duration, Instant},
};

use rtc::interceptor::{
    BandwidthEstimator, EstimatorStats, Gcc, PacketReport, GCC_MAX_BITRATE, GCC_MIN_BITRATE,
};

use crate::video_pacer::{layer_switch_key, trace_millis};

const MAX_PACKETS: usize = 8;
const MAX_BYTES: usize = 6 * 1024;
const EXPIRY: Duration = Duration::from_millis(1200);
const HEALTH_WINDOW: Duration = Duration::from_millis(500);
const FEEDBACK_FRESH: Duration = Duration::from_millis(750);

pub(crate) struct VideoProbe {
    frame: AtomicU64,
    flight: Mutex<Option<Flight>>,
    healthy_feedback: Mutex<Option<(Instant, Instant)>>,
    port: u16,
    trace: bool,
}

struct Flight {
    ssrc: u32,
    expires: Instant,
    rate: u64,
    packets: Vec<Departure>,
    bytes: usize,
    sealed: bool,
}

struct Departure {
    sequence: u16,
    size: usize,
    at: Instant,
    arrival: Option<Duration>,
}

impl VideoProbe {
    pub fn new(port: u16) -> Self {
        Self {
            frame: AtomicU64::new(0),
            flight: Mutex::new(None),
            healthy_feedback: Mutex::new(None),
            port,
            trace: std::env::var("SYNCWAVE_SFU_PACING_TRACE").as_deref() == Ok("1"),
        }
    }

    pub fn arm(&self, now: Instant, ssrc: u32, timestamp: u32, rate: u64) {
        if ssrc == 0 || rate == 0 {
            return;
        }
        let mut state = self.flight.lock().unwrap();
        if state.as_ref().is_some_and(|flight| flight.expires > now) {
            return;
        }
        *state = Some(Flight {
            ssrc,
            expires: now + EXPIRY,
            rate,
            packets: Vec::with_capacity(MAX_PACKETS),
            bytes: 0,
            sealed: false,
        });
        self.frame
            .store(layer_switch_key(ssrc, timestamp), Ordering::Relaxed);
        if self.trace {
            eprintln!("SYNCWAVE_SFU_VIDEO_PROBE_ARMED at_ms={} port={} ssrc={ssrc} rtp_ts={timestamp} target_bps={rate}", trace_millis(), self.port);
        }
    }

    pub fn ready(&self, now: Instant) -> bool {
        self.healthy_feedback
            .lock()
            .unwrap()
            .is_some_and(|(since, last)| {
                now.duration_since(since) >= HEALTH_WINDOW
                    && now.duration_since(last) < FEEDBACK_FRESH
            })
    }

    fn observe_feedback(&self, now: Instant, reports: &[PacketReport]) {
        let mut twcc = reports.iter().filter(|report| report.is_twcc).peekable();
        if twcc.peek().is_none() {
            return;
        }
        let mut healthy = self.healthy_feedback.lock().unwrap();
        if twcc.any(|report| !report.arrived) {
            *healthy = None;
        } else {
            let since = healthy
                .filter(|(_, last)| now.duration_since(*last) < FEEDBACK_FRESH)
                .map_or(now, |(since, _)| since);
            *healthy = Some((since, now));
        }
    }

    pub fn deadline(
        &self,
        ssrc: u32,
        timestamp: u32,
        size: usize,
        now: Instant,
    ) -> Option<Instant> {
        if self.frame.load(Ordering::Relaxed) != layer_switch_key(ssrc, timestamp) {
            return None;
        }
        let state = self.flight.lock().unwrap();
        let flight = state.as_ref()?;
        if flight.sealed || now >= flight.expires || flight.bytes + size > MAX_BYTES {
            return None;
        }
        let tail = flight.packets.last()?;
        Some(tail.at + Duration::from_secs_f64(size as f64 * 8.0 / flight.rate as f64))
    }

    pub fn sent(
        &self,
        ssrc: u32,
        timestamp: u32,
        sequence: u16,
        size: usize,
        marker: bool,
        now: Instant,
    ) {
        if self.frame.load(Ordering::Relaxed) != layer_switch_key(ssrc, timestamp) {
            return;
        }
        let mut state = self.flight.lock().unwrap();
        let Some(flight) = state
            .as_mut()
            .filter(|flight| !flight.sealed && now < flight.expires)
        else {
            return;
        };
        if flight.bytes + size <= MAX_BYTES {
            flight.packets.push(Departure {
                sequence,
                size,
                at: now,
                arrival: None,
            });
            flight.bytes += size;
            if !(marker || flight.packets.len() == MAX_PACKETS) {
                return;
            }
        }
        flight.sealed = true;
        self.frame.store(0, Ordering::Relaxed);
        if self.trace {
            eprintln!(
                "SYNCWAVE_SFU_VIDEO_PROBE_SENT at_ms={} port={} ssrc={ssrc} packets={} bytes={}",
                trace_millis(),
                self.port,
                flight.packets.len(),
                flight.bytes
            );
        }
    }

    fn acknowledge(&self, now: Instant, reports: &[PacketReport]) -> Option<u64> {
        let mut state = self.flight.lock().unwrap();
        let flight = state.as_mut()?;
        if now >= flight.expires {
            *state = None;
            self.frame.store(0, Ordering::Relaxed);
            return None;
        }
        for report in reports
            .iter()
            .filter(|report| report.is_twcc && report.ssrc == flight.ssrc)
        {
            if let Some(packet) = flight.packets.iter_mut().find(|packet| {
                packet.sequence == report.rtp_sequence_number && packet.at == report.departure
            }) {
                if !report.arrived {
                    if self.trace {
                        eprintln!(
                            "SYNCWAVE_SFU_VIDEO_PROBE_LOST at_ms={} port={} ssrc={}",
                            trace_millis(),
                            self.port,
                            flight.ssrc
                        );
                    }
                    *state = None;
                    self.frame.store(0, Ordering::Relaxed);
                    return None;
                }
                packet.arrival = report.arrival;
            }
        }
        if !flight.sealed || flight.packets.iter().any(|packet| packet.arrival.is_none()) {
            return None;
        }
        let flight = state.take().unwrap();
        let rate = flight.measured_rate()?;
        if self.trace {
            eprintln!("SYNCWAVE_SFU_VIDEO_PROBE_ACK at_ms={} port={} ssrc={} packets={} measured_bps={rate}", trace_millis(), self.port, flight.ssrc, flight.packets.len());
        }
        Some(rate)
    }
}

impl Flight {
    fn measured_rate(&self) -> Option<u64> {
        if self.packets.len() < 3 {
            return None;
        }
        let first = self.packets.first()?;
        let last = self.packets.last()?;
        let mut arrives = self.packets.iter().filter_map(|packet| packet.arrival);
        let first_arrival = arrives.next()?;
        let last_arrival = arrives.max()?;
        let min_arrival = self
            .packets
            .iter()
            .filter_map(|packet| packet.arrival)
            .min()?;
        let receive = last_arrival.max(first_arrival).checked_sub(min_arrival)?;
        let send = last.at.duration_since(first.at);
        // Both clocks must span a train. The first packet's bytes precede the measured interval.
        if receive < Duration::from_millis(12) || send < Duration::from_millis(12) {
            return None;
        }
        let bytes = self.bytes.checked_sub(first.size)?;
        let estimate = (bytes as f64 * 8.0 / send.max(receive).as_secs_f64()) as u64;
        Some(estimate.min(self.rate))
    }
}

pub(crate) struct ProbingGcc {
    inner: Gcc,
    probe: std::sync::Arc<VideoProbe>,
    feedback_traces_left: u16,
    trace_departure_origin: Option<Instant>,
}

impl ProbingGcc {
    pub fn new(probe: std::sync::Arc<VideoProbe>) -> Self {
        Self {
            inner: Gcc::default(),
            feedback_traces_left: if probe.trace { 384 } else { 0 },
            trace_departure_origin: None,
            probe,
        }
    }

    fn trace_feedback(&mut self, now: Instant, reports: &[PacketReport]) {
        if self.feedback_traces_left == 0 {
            return;
        }
        let mut twcc = reports.iter().filter(|report| report.is_twcc).peekable();
        if twcc.peek().is_none() {
            return;
        }
        self.feedback_traces_left -= 1;
        let mut received = 0;
        let mut lost = 0;
        let mut bytes = 0;
        let mut first = None::<(Duration, Instant, usize)>;
        let mut last = None::<(Duration, Instant)>;
        let mut newest = None::<(Duration, Instant)>;
        for report in twcc {
            let Some(arrival) = report.arrival.filter(|_| report.arrived) else {
                lost += 1;
                continue;
            };
            received += 1;
            bytes += report.size;
            if first.is_none_or(|(at, _, _)| arrival < at) {
                first = Some((arrival, report.departure, report.size));
            }
            if last.is_none_or(|(at, _)| arrival > at) {
                last = Some((arrival, report.departure));
            }
            if newest.is_none_or(|(_, sent)| report.departure > sent) {
                newest = Some((arrival, report.departure));
            }
        }
        // Compare spans on the two clocks. Their absolute timestamps have different origins.
        let (arrival_span_us, departure_span_us, first_departure_age_ms, arrival_bps) = first
            .zip(last)
            .map_or((0, 0, 0, 0), |((arrival, sent, size), (end, last_sent))| {
                let span = end.saturating_sub(arrival).as_micros();
                let rate = ((bytes - size) as u128 * 8_000_000)
                    .checked_div(span)
                    .unwrap_or(0);
                let send_span = if last_sent >= sent {
                    last_sent.duration_since(sent).as_micros() as i128
                } else {
                    -(sent.duration_since(last_sent).as_micros() as i128)
                };
                (
                    span,
                    send_span,
                    now.saturating_duration_since(sent).as_millis(),
                    rate,
                )
            });
        // Use one packet for both clocks so a reordered arrival cannot create a false delay sample.
        let newest_clock_pair = newest.map_or(String::new(), |(arrival, departure)| {
            let origin = *self.trace_departure_origin.get_or_insert(departure);
            let departure_us = if departure >= origin {
                departure.duration_since(origin).as_micros() as i128
            } else {
                -(origin.duration_since(departure).as_micros() as i128)
            };
            format!(
                " paired_departure_us={departure_us} paired_arrival_us={} paired_departure_age_us={}",
                arrival.as_micros(),
                now.saturating_duration_since(departure).as_micros(),
            )
        });
        eprintln!(
            "SYNCWAVE_SFU_TWCC_BATCH at_ms={} port={} received={received} lost={lost} arrival_span_us={arrival_span_us} departure_span_us={departure_span_us} first_departure_age_ms={first_departure_age_ms} arrival_bps={arrival_bps} target_bps={:.0} delay_bps={:.0} loss_bps={:.0}{newest_clock_pair}",
            trace_millis(),
            self.probe.port,
            self.inner.target_bitrate(),
            self.inner.delay_based_bitrate(),
            self.inner.loss_based_bitrate(),
        );
    }
}

impl BandwidthEstimator for ProbingGcc {
    fn on_reports(&mut self, now: Instant, reports: &[PacketReport]) {
        self.inner.on_reports(now, reports);
        self.probe.observe_feedback(now, reports);
        if let Some(rate) = self.probe.acknowledge(now, reports) {
            if rate as f64 > self.inner.target_bitrate() {
                self.inner = Gcc::new(rate as f64, GCC_MIN_BITRATE, GCC_MAX_BITRATE);
            }
        }
        self.trace_feedback(now, reports);
    }

    fn target_bitrate(&self) -> f64 {
        self.inner.target_bitrate()
    }

    fn stats(&self) -> EstimatorStats {
        self.inner.stats()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtc::rtcp::transport_feedbacks::cc_feedback_report::Ecn;

    fn report(
        now: Instant,
        sequence: u16,
        elapsed_ms: u64,
        arrival_ms: Option<u64>,
    ) -> PacketReport {
        PacketReport {
            ssrc: 9,
            id: sequence.into(),
            rtp_sequence_number: sequence,
            is_twcc: true,
            twcc_sequence_number: sequence,
            size: 1000,
            arrived: arrival_ms.is_some(),
            departure: now + Duration::from_millis(elapsed_ms),
            arrival: arrival_ms.map(Duration::from_millis),
            ecn: Ecn::default(),
        }
    }

    #[test]
    fn demand_calibration_requires_actual_feedback_for_the_complete_train() {
        let now = Instant::now();
        let probe = VideoProbe::new(0);
        probe.arm(now, 9, 5, 340_000);
        probe.sent(9, 5, 10, 1000, false, now);
        let next = probe.deadline(9, 5, 1000, now).unwrap();
        assert_eq!(next - now, Duration::from_secs_f64(8000.0 / 340_000.0));
        probe.sent(9, 5, 11, 1000, false, now + Duration::from_millis(25));
        probe.sent(9, 5, 12, 1000, true, now + Duration::from_millis(50));
        let feedback = [
            report(now, 10, 0, Some(130)),
            report(now, 11, 25, Some(161)),
            report(now, 12, 50, Some(194)),
        ];
        assert_eq!(
            probe.acknowledge(now + Duration::from_millis(200), &feedback[..2]),
            None
        );
        assert_eq!(
            probe.acknowledge(now + Duration::from_millis(300), &feedback[2..]),
            Some(250_000)
        );
    }

    #[test]
    fn loss_or_expiry_never_raise_the_budget() {
        let now = Instant::now();
        let probe = VideoProbe::new(0);
        probe.arm(now, 9, 5, 400_000);
        probe.sent(9, 5, 10, 1000, false, now);
        let loss = report(now, 10, 0, None);
        assert_eq!(
            probe.acknowledge(now + Duration::from_millis(300), &[loss]),
            None
        );
        assert!(probe.flight.lock().unwrap().is_none());
        probe.arm(now, 9, 5, 400_000);
        assert_eq!(probe.acknowledge(now + EXPIRY, &[]), None);
        assert!(probe.flight.lock().unwrap().is_none());
    }

    #[test]
    fn probe_requires_fresh_lossless_feedback_before_requesting_a_keyframe() {
        let now = Instant::now();
        let probe = VideoProbe::new(0);
        probe.observe_feedback(now, &[report(now, 10, 0, Some(130))]);
        assert!(!probe.ready(now + Duration::from_millis(499)));
        probe.observe_feedback(
            now + Duration::from_millis(500),
            &[report(now, 11, 450, Some(550))],
        );
        assert!(probe.ready(now + Duration::from_millis(550)));
        assert!(!probe.ready(now + Duration::from_millis(1250)));
        probe.observe_feedback(
            now + Duration::from_millis(700),
            &[report(now, 12, 650, None)],
        );
        assert!(!probe.ready(now + Duration::from_millis(710)));
    }
}
