//! The sleep timer: counts down, fades the music out, then it gets paused. Not kept between runs.

use std::time::{Duration, Instant};

/// How long the music takes to fade out once the time is up, in seconds.
pub const FADE: f64 = 10.0;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Sleep {
    /// 0 off, 15, 30 or 60 minutes, or `SONG`.
    pub chosen: i32,
    ends: Option<Instant>,
}

impl Sleep {
    /// Pause when the song that's playing ends.
    pub const SONG: i32 = -1;

    /// None: not one of the choices.
    pub fn new(chosen: i32, now: Instant) -> Option<Self> {
        match chosen {
            0 | Self::SONG => Some(Self { chosen, ends: None }),
            15 | 30 | 60 => Some(Self { chosen, ends: Some(now + Duration::from_secs(chosen as u64 * 60)) }),
            _ => None,
        }
    }

    /// Seconds until the fade starts, if it's counting down.
    pub fn left(&self, now: Instant) -> Option<f64> {
        self.ends.map(|e| e.saturating_duration_since(now).as_secs_f64())
    }

    /// How loud the music should be against its volume. None: the fade is over, pause it.
    pub fn gain(&self, now: Instant) -> Option<f32> {
        let Some(ends) = self.ends else { return Some(1.0) };
        let gone = now.saturating_duration_since(ends).as_secs_f64();
        (gone < FADE).then(|| (1.0 - gone / FADE) as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_down_fades_then_pauses() {
        let t0 = Instant::now();
        let at = |s: f64| t0 + Duration::from_secs_f64(s);
        let s = Sleep::new(15, t0).unwrap();
        assert_eq!(s.left(t0), Some(900.0));
        assert_eq!(s.left(at(899.5)), Some(0.5));
        assert_eq!(s.gain(at(899.9)), Some(1.0), "full until the time is up");
        assert_eq!(s.left(at(905.0)), Some(0.0));
        assert!((s.gain(at(905.0)).unwrap() - 0.5).abs() < 1e-6, "half way through the fade");
        assert!(s.gain(at(909.9)).unwrap() < 0.02);
        assert_eq!(s.gain(at(910.0)), None, "then it pauses");
        assert_eq!(Sleep::new(60, t0).unwrap().left(t0), Some(3600.0));
    }

    #[test]
    fn only_the_choices_get_in() {
        let t0 = Instant::now();
        for ok in [0, 15, 30, 60, Sleep::SONG] {
            assert_eq!(Sleep::new(ok, t0).unwrap().chosen, ok);
        }
        for bad in [1, -2, 14, 61, 120, i32::MAX, i32::MIN] {
            assert!(Sleep::new(bad, t0).is_none(), "{bad}");
        }
        for never in [0, Sleep::SONG] {
            let s = Sleep::new(never, t0).unwrap();
            assert_eq!((s.left(t0), s.gain(t0 + Duration::from_secs(1 << 20))), (None, Some(1.0)), "they don't count down");
        }
    }
}
