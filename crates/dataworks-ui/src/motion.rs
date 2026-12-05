// SPDX-License-Identifier: Apache-2.0
//! Motion: short, subtle, eased transitions.
//!
//! Animations in DataWorks are state, not side effects: a [`Tween`] is a pure
//! function of time, so views read `tween.value(now)` and tests pass explicit
//! instants. The app only subscribes to frames while a tween is moving.

use std::time::{Duration, Instant};

/// Small UI feedback: smooth scrolling.
pub const FAST: Duration = Duration::from_millis(120);
/// Popups and overlays appearing.
pub const STANDARD: Duration = Duration::from_millis(160);
/// Content arriving (charts growing in).
pub const EMPHASIZED: Duration = Duration::from_millis(260);

/// Ease-out cubic: fast start, gentle landing. Clamped to `0..=1`.
#[must_use]
pub fn ease_out_cubic(t: f64) -> f64 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// A value moving from one number to another over a duration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tween {
    from: f64,
    to: f64,
    start: Instant,
    duration: Duration,
}

impl Tween {
    /// A tween resting at `value`.
    #[must_use]
    pub const fn settled(value: f64, now: Instant) -> Self {
        Self {
            from: value,
            to: value,
            start: now,
            duration: Duration::ZERO,
        }
    }

    /// Starts moving towards `to`, from wherever the tween is at `now`, so
    /// retargeting mid-flight never jumps.
    pub fn go(&mut self, to: f64, now: Instant, duration: Duration) {
        self.from = self.value(now);
        self.to = to;
        self.start = now;
        self.duration = duration;
    }

    /// Moves to `to` immediately.
    pub const fn jump(&mut self, to: f64) {
        self.from = to;
        self.to = to;
        self.duration = Duration::ZERO;
    }

    /// Linear progress through the transition, `0..=1`.
    #[must_use]
    pub fn progress(&self, now: Instant) -> f64 {
        if self.duration.is_zero() {
            return 1.0;
        }
        let elapsed = now.saturating_duration_since(self.start);
        (elapsed.as_secs_f64() / self.duration.as_secs_f64()).min(1.0)
    }

    /// The eased value at `now`.
    #[must_use]
    pub fn value(&self, now: Instant) -> f64 {
        let p = self.progress(now);
        if p >= 1.0 {
            self.to
        } else {
            self.from + (self.to - self.from) * ease_out_cubic(p)
        }
    }

    /// Where the tween is heading.
    #[must_use]
    pub const fn target(&self) -> f64 {
        self.to
    }

    /// Whether the value is still changing at `now`.
    #[must_use]
    pub fn is_animating(&self, now: Instant) -> bool {
        self.progress(now) < 1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easing_is_monotonic_and_bounded() {
        assert!(ease_out_cubic(0.0).abs() < 1e-12, "starts at 0");
        assert!((ease_out_cubic(1.0) - 1.0).abs() < 1e-12, "ends at 1");
        assert!(
            (ease_out_cubic(0.5) - 0.875).abs() < 1e-12,
            "ease-out midpoint"
        );
        assert!(ease_out_cubic(-1.0).abs() < 1e-12, "clamped below");
        assert!((ease_out_cubic(2.0) - 1.0).abs() < 1e-12, "clamped above");
        let mut prev = 0.0;
        for i in 1..=100 {
            let v = ease_out_cubic(f64::from(i) / 100.0);
            assert!(v >= prev, "monotonic at {i}");
            prev = v;
        }
    }

    #[test]
    fn tweens_interpolate_and_settle() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut t = Tween::settled(10.0, t0);
        assert!(!t.is_animating(t0), "settled");
        assert!((t.value(t0) - 10.0).abs() < 1e-12, "rest value");
        t.go(20.0, t0, Duration::from_millis(100));
        assert!(t.is_animating(ms(50)), "moving");
        assert!((t.target() - 20.0).abs() < 1e-12, "target");
        assert!((t.value(t0) - 10.0).abs() < 1e-12, "starts at origin");
        assert!((t.value(ms(50)) - 18.75).abs() < 1e-9, "eased midpoint");
        assert!((t.progress(ms(25)) - 0.25).abs() < 1e-9, "linear progress");
        assert!((t.value(ms(100)) - 20.0).abs() < 1e-12, "lands exactly");
        assert!(!t.is_animating(ms(100)), "done at the end");
        assert!((t.value(ms(500)) - 20.0).abs() < 1e-12, "stays");
    }

    #[test]
    fn retargeting_starts_from_current_value() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut t = Tween::settled(0.0, t0);
        t.go(100.0, t0, Duration::from_millis(100));
        let mid = t.value(ms(50));
        t.go(200.0, ms(50), Duration::from_millis(100));
        assert!((t.value(ms(50)) - mid).abs() < 1e-9, "no jump on retarget");
        assert!(
            (t.value(ms(150)) - 200.0).abs() < 1e-12,
            "reaches new target"
        );
        t.jump(5.0);
        assert!((t.value(ms(150)) - 5.0).abs() < 1e-12, "jump is immediate");
        assert!(!t.is_animating(ms(150)), "jump settles");
        let mut z = Tween::settled(1.0, t0);
        z.go(2.0, t0, Duration::ZERO);
        assert!((z.value(t0) - 2.0).abs() < 1e-12, "zero duration is a jump");
    }
}
