use crate::media::Session;
use std::time::{Duration, Instant};

pub struct PlaybackClock {
    position: Duration,
    sampled_at: Instant,
    last_report: Option<Duration>,
    repeated: bool,
    rate: f64,
    playing: bool,
}

impl PlaybackClock {
    pub fn new(session: &Session) -> Self {
        Self {
            position: session.position.unwrap_or_default(),
            sampled_at: session.sampled_at,
            last_report: session.position,
            repeated: false,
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
        let repeated = sample.position.is_some() && sample.position == self.last_report;
        self.position = match sample.position {
            // Electron players can repeat the last published position through
            // a pause or rate change. Replaying it would rewind the lyrics.
            None => predicted,
            Some(_) if repeated => predicted,
            Some(actual) if !sample.playing || !self.playing || next_rate != self.rate => actual,
            Some(actual) => {
                // When a whole-second counter ticks, the boundary was crossed
                // between polls. Estimate its midpoint rather than lagging a poll.
                let interval = sample.sampled_at.saturating_duration_since(self.sampled_at);
                let tick = self.repeated
                    && actual.subsec_nanos() == 0
                    && self.last_report.is_some_and(|last| {
                        actual.checked_sub(last) == Some(Duration::from_secs(1))
                    })
                    && interval <= Duration::from_millis(300);
                let measured = if tick {
                    actual.saturating_add(interval.mul_f64(next_rate / 2.))
                } else {
                    actual
                };
                let drift = predicted.abs_diff(measured);
                if drift >= Duration::from_millis(200) || self.last_report.is_none() {
                    measured
                } else if drift < Duration::from_millis(20) {
                    predicted
                } else if measured > predicted {
                    predicted + drift / 2
                } else {
                    (predicted - drift / 2).max(self.position)
                }
            }
        };
        self.repeated = repeated;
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
    fn playing() -> Session {
        Session {
            id: "one".into(),
            name: "Player".into(),
            track: Track::default(),
            playing: true,
            rate: 1.,
            position: Some(Duration::ZERO),
            sampled_at: Instant::now(),
        }
    }

    #[test]
    fn repeated_position_does_not_rewind_on_pause_or_resume() {
        let mut s = playing();
        let mut clock = PlaybackClock::new(&s);
        s.sampled_at += Duration::from_millis(900);
        s.playing = false;
        clock.update(&s);
        s.sampled_at += Duration::from_secs(4);
        clock.update(&s);
        assert_eq!(clock.position(s.sampled_at), Duration::from_millis(900));
        s.playing = true;
        clock.update(&s);
        s.sampled_at += Duration::from_millis(100);
        s.position = Some(Duration::from_secs(1));
        clock.update(&s);
        assert!(
            clock
                .position(s.sampled_at)
                .abs_diff(Duration::from_secs(1))
                < Duration::from_millis(60)
        );
    }

    #[test]
    fn coarse_position_converges_without_replaying_words() {
        let mut s = playing();
        let mut clock = PlaybackClock::new(&s);
        let start = s.sampled_at;
        let mut last = Duration::ZERO;
        // Open a track 650 ms into an integer-second counter.
        for i in 1..=100 {
            let actual = Duration::from_millis(650 + i * 100);
            s.sampled_at = start + Duration::from_millis(i * 100);
            s.position = Some(Duration::from_secs(actual.as_secs()));
            clock.update(&s);
            let estimate = clock.position(s.sampled_at);
            assert!(estimate >= last);
            if i >= 4 {
                assert!(estimate.abs_diff(actual) < Duration::from_millis(60));
            }
            last = estimate;
        }
    }

    #[test]
    fn handles_coarse_timestamps_seek_pause_and_speed_changes() {
        let mut s = playing();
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
