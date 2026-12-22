use crate::media::Session;
use std::time::{Duration, Instant};

pub struct PlaybackClock {
    position: Duration,
    sampled_at: Instant,
    last_report: Option<Duration>,
    rate: f64,
    playing: bool,
}

impl PlaybackClock {
    pub fn new(session: &Session) -> Self {
        Self {
            position: session.position.unwrap_or_default(),
            sampled_at: session.sampled_at,
            last_report: session.position,
            rate: rate(session.rate),
            playing: session.playing,
        }
    }

    pub fn position(&self, now: Instant) -> Duration {
        if !self.playing {
            return self.position;
        }
        self.position.saturating_add(
            now.saturating_duration_since(self.sampled_at)
                .mul_f64(self.rate),
        )
    }

    pub fn update(&mut self, sample: &Session) {
        let predicted = self.position(sample.sampled_at);
        let next_rate = rate(sample.rate);
        self.position = match sample.position {
            None => predicted,
            Some(actual) if !sample.playing || !self.playing || next_rate != self.rate => actual,
            // Some players only update their position once per second.
            Some(actual) if Some(actual) == self.last_report => predicted,
            Some(actual) => {
                let drift = predicted.abs_diff(actual);
                if drift >= Duration::from_millis(350) {
                    actual
                } else if drift < Duration::from_millis(35) {
                    predicted
                } else if actual > predicted {
                    predicted + drift / 4
                } else {
                    predicted - drift / 4
                }
            }
        };
        if sample.position.is_some() {
            self.last_report = sample.position;
        }
        self.sampled_at = sample.sampled_at;
        self.playing = sample.playing;
        self.rate = next_rate;
    }
}

fn rate(value: f64) -> f64 {
    if value.is_finite() && value > 0. && value <= 16. {
        value
    } else {
        1.
    }
}

pub fn lookup(position: Duration, offset_ms: i64) -> Duration {
    let offset = Duration::from_millis(offset_ms.unsigned_abs());
    if offset_ms < 0 {
        position.saturating_sub(offset)
    } else {
        position.saturating_add(offset)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lyrics::Track;
    #[test]
    fn handles_coarse_timestamps_seek_pause_and_speed_changes() {
        let mut s = Session {
            id: "one".into(),
            name: "Player".into(),
            track: Track::default(),
            playing: true,
            rate: 1.,
            position: Some(Duration::ZERO),
            sampled_at: Instant::now(),
        };
        let mut c = PlaybackClock::new(&s);
        let second = Duration::from_secs(1);
        s.sampled_at += second / 2;
        c.update(&s);
        assert_eq!(c.position(s.sampled_at), second / 2);
        s.position = Some(second * 40);
        c.update(&s);
        assert_eq!(c.position(s.sampled_at), second * 40);
        s.playing = false;
        s.position = Some(second * 2);
        c.update(&s);
        assert_eq!(c.position(s.sampled_at + second), second * 2);
        s.playing = true;
        s.rate = 1.5;
        s.position = None;
        c.update(&s);
        assert_eq!(c.position(s.sampled_at + second), second * 7 / 2);
    }
    #[test]
    fn accepts_signed_offsets() {
        assert_eq!(lookup(Duration::from_secs(1), -2000), Duration::ZERO);
        assert_eq!(lookup(Duration::ZERO, 1200), Duration::from_millis(1200));
    }
}
