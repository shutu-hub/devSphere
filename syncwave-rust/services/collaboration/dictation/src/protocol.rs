use serde::Deserialize;
use std::time::{Duration, Instant};

pub const SUBPROTOCOL: &str = "syncwave.dictation.v1";
pub const MAX_FRAME: usize = 3_200;
pub const MAX_TEXT: usize = 48_000;
pub const SESSION_TIME: Duration = Duration::from_secs(300);
const BYTES_PER_SECOND: usize = 32_000;
const BURST_BYTES: usize = BYTES_PER_SECOND / 2;

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    Stop,
    Cancel,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Control {
    #[serde(rename = "type")]
    command: Command,
}

pub fn command(input: &str) -> Result<Command, serde_json::Error> {
    serde_json::from_str::<Control>(input).map(|control| control.command)
}

pub struct AudioBudget {
    started: Instant,
    updated: Instant,
    available: f64,
    total: usize,
    stopped: bool,
}

impl AudioBudget {
    pub fn new(now: Instant) -> Self {
        Self {
            started: now,
            updated: now,
            available: BURST_BYTES as f64,
            total: 0,
            stopped: false,
        }
    }

    pub fn accept(&mut self, size: usize, now: Instant) -> Result<(), &'static str> {
        if self.stopped || size == 0 || size > MAX_FRAME || !size.is_multiple_of(2) {
            return Err("invalid_audio");
        }
        if now.duration_since(self.started) >= SESSION_TIME
            || self.total + size > SESSION_TIME.as_secs() as usize * BYTES_PER_SECOND
        {
            return Err("audio_limit");
        }
        self.available = (self.available
            + now.duration_since(self.updated).as_secs_f64() * BYTES_PER_SECOND as f64)
            .min(BURST_BYTES as f64);
        self.updated = now;
        if self.available < size as f64 {
            return Err("audio_rate");
        }
        self.available -= size as f64;
        self.total += size;
        Ok(())
    }

    pub fn stop(&mut self) -> Result<(), &'static str> {
        if self.stopped {
            return Err("invalid_command");
        }
        if self.total == 0 {
            return Err("no_speech");
        }
        self.stopped = true;
        Ok(())
    }

    pub fn stopped(&self) -> bool {
        self.stopped
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_frames_allow_a_short_tail_and_forbid_bytes_after_stop() {
        let now = Instant::now();
        let mut audio = AudioBudget::new(now);
        assert_eq!(audio.stop(), Err("no_speech"));
        for size in [0, 3, MAX_FRAME + 2] {
            assert_eq!(audio.accept(size, now), Err("invalid_audio"));
        }
        audio.accept(640, now).unwrap();
        audio.accept(14, now).unwrap();
        audio.stop().unwrap();
        assert_eq!(audio.stop(), Err("invalid_command"));
        assert_eq!(audio.accept(640, now), Err("invalid_audio"));
    }

    #[test]
    fn rate_budget_can_refill_but_cannot_accumulate_an_unbounded_burst() {
        let now = Instant::now();
        let mut audio = AudioBudget::new(now);
        for _ in 0..5 {
            audio.accept(MAX_FRAME, now).unwrap();
        }
        assert_eq!(audio.accept(2, now), Err("audio_rate"));
        audio
            .accept(MAX_FRAME, now + Duration::from_millis(100))
            .unwrap();
        assert_eq!(audio.accept(640, now + SESSION_TIME), Err("audio_limit"));
    }

    #[test]
    fn accepts_only_the_final_wire_commands() {
        assert_eq!(command(r#"{"type":"stop"}"#).unwrap(), Command::Stop);
        for input in [
            r#"{"type":"start"}"#,
            r#"{"type":"stop","account":"42"}"#,
            r#"{"type":"stop","type":"cancel"}"#,
        ] {
            assert!(command(input).is_err(), "{input}");
        }
    }
}
