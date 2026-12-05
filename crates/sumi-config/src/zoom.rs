//! Interface zoom levels and the Ctrl+wheel throttle
//! (`docs/design/interface.md#zoom`).
//!
//! The zoom is stored in Preferences as a ratio (`appearance.zoom`, 1.0 =
//! 100 %). Zoom In / Zoom Out move one fixed level (about ×1.2) at a time;
//! Actual Size restores 100 %.

/// The fixed zoom levels in percent (Preferences "Appearance → Zoom").
pub const ZOOM_LEVELS: [u16; 10] = [57, 69, 83, 100, 120, 144, 172, 207, 248, 298];

/// Leading-only throttle window of Ctrl+wheel zoom (`docs/design/quality.md`).
pub const WHEEL_THROTTLE_MS: u64 = 500;

/// A zoom ratio in whole percent.
#[must_use]
pub fn percent(ratio: f32) -> u16 {
    // The ratio is clamped to the valid range before conversion.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        (ratio.clamp(0.57, 2.98) * 100.0).round() as u16
    }
}

/// The ratio of a level in percent.
#[must_use]
pub fn ratio(percent: u16) -> f32 {
    f32::from(percent) / 100.0
}

/// The next level above `ratio` (Zoom In); the largest level stays.
#[must_use]
pub fn zoom_in(ratio_now: f32) -> f32 {
    let now = percent(ratio_now);
    ratio(
        ZOOM_LEVELS
            .iter()
            .copied()
            .find(|&l| l > now)
            .unwrap_or(ZOOM_LEVELS[ZOOM_LEVELS.len() - 1]),
    )
}

/// The next level below `ratio` (Zoom Out); the smallest level stays.
#[must_use]
pub fn zoom_out(ratio_now: f32) -> f32 {
    let now = percent(ratio_now);
    ratio(
        ZOOM_LEVELS
            .iter()
            .rev()
            .copied()
            .find(|&l| l < now)
            .unwrap_or(ZOOM_LEVELS[0]),
    )
}

/// Leading-only throttle: within the window after an accepted action only
/// that first action runs, and no trailing action is added.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Throttle {
    last: Option<u64>,
}

impl Throttle {
    /// Whether an event at `now_ms` runs; an accepted event opens a new window.
    pub fn allow(&mut self, now_ms: u64) -> bool {
        match self.last {
            Some(last) if now_ms.saturating_sub(last) < WHEEL_THROTTLE_MS => false,
            _ => {
                self.last = Some(now_ms);
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Throttle, ZOOM_LEVELS, percent, zoom_in, zoom_out};

    #[test]
    fn steps_walk_the_fixed_levels() {
        let mut z = 1.0;
        let mut seen = vec![percent(z)];
        for _ in 0..8 {
            z = zoom_in(z);
            seen.push(percent(z));
        }
        assert_eq!(seen, [100, 120, 144, 172, 207, 248, 298, 298, 298]);
        let mut z = 1.0;
        for _ in 0..4 {
            z = zoom_out(z);
        }
        assert_eq!(percent(z), 57);
        // Each step is about ×1.2.
        for pair in ZOOM_LEVELS.windows(2) {
            let r = f32::from(pair[1]) / f32::from(pair[0]);
            assert!((1.15..1.25).contains(&r), "{pair:?}");
        }
    }

    #[test]
    fn off_level_ratios_snap_to_the_neighbouring_level() {
        assert_eq!(percent(zoom_in(1.5)), 172);
        assert_eq!(percent(zoom_out(1.5)), 144);
    }

    /// T03: wheel events at 0, 100, 450, 550 ms run only at 0 and 550.
    #[test]
    fn wheel_throttle_is_leading_only() {
        let mut t = Throttle::default();
        let ran: Vec<u64> = [0, 100, 450, 550]
            .into_iter()
            .filter(|&at| t.allow(at))
            .collect();
        assert_eq!(ran, [0, 550]);
        // Nothing trails at 950 or later without an event.
        assert!(!t.allow(1000), "still inside the window opened at 550");
        assert!(t.allow(1050));
    }
}
