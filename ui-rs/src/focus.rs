//! The focus timer: work and break countdowns. The timer is kept on the device, so one that is running survives
//! closing the app (plain logic, tested natively; the clock is passed in).

use serde::{Deserialize, Serialize};

pub const KEY: &str = "sd-focus-v1";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timer {
    /// when the running countdown ends, in milliseconds since 1970; 0 when it is not running
    pub ends: f64,
    /// seconds left of a paused countdown; 0 when none was started
    pub left: u32,
    /// the break after the work
    pub rest: bool,
    /// the length of the countdown that was started, in minutes
    pub minutes: u32,
    pub course: String,
}

impl Timer {
    pub fn parse(raw: Option<&str>) -> Timer {
        let t: Timer = raw.and_then(|r| serde_json::from_str(r).ok()).unwrap_or_default();
        Timer { ends: if t.ends.is_finite() && t.ends > 0.0 { t.ends } else { 0.0 }, left: t.left.min(600 * 60), minutes: t.minutes.min(600), ..t }
    }

    pub fn running(&self) -> bool {
        self.ends > 0.0
    }

    /// When app blocking ends: the end of running work time. None while stopped, paused or on a break.
    pub fn blocks_until(&self) -> Option<f64> {
        (self.running() && !self.rest).then_some(self.ends)
    }

    /// Seconds to show. `full` is the length (in minutes) a new countdown would get.
    pub fn remaining(&self, now: f64, full: u32) -> u32 {
        if self.running() {
            ((self.ends - now) / 1000.0).ceil().clamp(0.0, 36_000.0) as u32
        } else if self.left > 0 {
            self.left
        } else {
            full * 60
        }
    }

    pub fn start(&mut self, now: f64, full: u32) {
        if self.left == 0 {
            self.minutes = full;
        }
        let secs = self.remaining(now, full);
        self.left = 0;
        self.ends = now + f64::from(secs) * 1000.0;
    }

    pub fn pause(&mut self, now: f64) {
        if self.running() {
            self.left = self.remaining(now, self.minutes).max(1);
            self.ends = 0.0;
        }
    }

    /// Back to the start of the current phase.
    pub fn reset(&mut self) {
        self.ends = 0.0;
        self.left = 0;
    }

    pub fn skip_break(&mut self) {
        self.rest = false;
        self.reset();
    }

    /// When the time is up, moves to the other phase (without starting it) and says when the finished one ended and
    /// how many minutes of work it was (0 for a break).
    pub fn finish(&mut self, now: f64) -> Option<(f64, u32)> {
        if !self.running() || now < self.ends {
            return None;
        }
        let done = (self.ends, if self.rest { 0 } else { self.minutes });
        self.rest = !self.rest;
        self.reset();
        Some(done)
    }
}

/// "25:00", or "1:05:00" from an hour on.
pub fn clock(secs: u32) -> String {
    let (h, m, s) = (secs / 3600, secs % 3600 / 60, secs % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_are_blocked_only_while_work_time_runs() {
        let mut t = Timer::default();
        assert_eq!(t.blocks_until(), None);
        t.start(1_000.0, 25);
        assert_eq!(t.blocks_until(), Some(1_501_000.0));
        t.pause(2_000.0);
        assert_eq!(t.blocks_until(), None);
        let mut rest = Timer { rest: true, ..Timer::default() };
        rest.start(1_000.0, 5);
        assert_eq!(rest.blocks_until(), None);
    }

    #[test]
    fn work_counts_down_pauses_and_turns_into_a_break() {
        let mut t = Timer::default();
        assert_eq!(t.remaining(0.0, 25), 1500);
        t.start(1_000.0, 25);
        assert_eq!(t.remaining(61_000.0, 25), 1440);
        t.pause(61_000.0);
        assert_eq!((t.running(), t.remaining(999_000.0, 25)), (false, 1440));
        // a new length in the settings does not stretch a started countdown
        t.start(100_000.0, 50);
        assert_eq!((t.ends, t.minutes), (1_540_000.0, 25));
        assert_eq!(t.finish(1_539_000.0), None);
        assert_eq!(t.finish(9_000_000.0), Some((1_540_000.0, 25)));
        assert!(t.rest && !t.running());
        t.start(0.0, 5);
        assert_eq!(t.finish(300_000.0), Some((300_000.0, 0)));
        assert!(!t.rest);
    }

    #[test]
    fn a_saved_timer_is_read_carefully() {
        let t = Timer::parse(Some(r#"{"ends":5000,"minutes":25,"course":"Math"}"#));
        assert_eq!((t.ends, t.course.as_str()), (5000.0, "Math"));
        assert_eq!(Timer::parse(Some("nonsense")), Timer::default());
        assert_eq!(Timer::parse(Some(r#"{"ends":-1,"left":999999}"#)).left, 36_000);
    }

    #[test]
    fn the_clock_reads_well() {
        assert_eq!((clock(1500), clock(65), clock(3900)), ("25:00".into(), "01:05".into(), "1:05:00".into()));
    }
}
