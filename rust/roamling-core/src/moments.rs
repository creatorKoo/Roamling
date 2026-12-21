// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! When a phone pet notices something the phone did (R32). The shell knows
//! the signals -- the lock and the clock -- and only this decides what they
//! are worth. The desktop shells call none of it.
//!
//! The pet's side of a moment, the sequence it plays, is the runtime's
//! (`pet_runtime/greeting.rs`). This file holds only the "whether".

use std::ops::Range;

/// A night behind the lock, not a meeting. Four hours rather than six so a
/// short night still counts.
pub const MORNING_MIN_LOCKED_SECONDS: f64 = 4.0 * 3600.0;

/// Local hours: from four in the morning up to, not including, noon.
pub const MORNING_HOURS: Range<u8> = 4..12;

/// Whether the friends coming back from behind the lock is the morning's
/// greeting: away for a night, back in the morning, not yet greeted today.
///
/// `today` is any day count that changes at local midnight, and the shell
/// keeps the last day it greeted -- across restarts too, so a phone that is
/// unlocked twice in a morning is greeted once. A day that merely differs
/// counts, not only a later one: a clock moved back across a time zone greets
/// at most once more, and never goes quiet for good.
pub fn morning_greeting_due(
    locked_seconds: f64,
    local_hour: u8,
    today: i64,
    last_greeted_day: Option<i64>,
) -> bool {
    locked_seconds.is_finite()
        && locked_seconds >= MORNING_MIN_LOCKED_SECONDS
        && MORNING_HOURS.contains(&local_hour)
        && last_greeted_day != Some(today)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NIGHT: f64 = 7.5 * 3600.0;

    #[test]
    fn a_night_behind_the_lock_and_a_morning_unlock_is_greeted_once_a_day() {
        assert!(morning_greeting_due(NIGHT, 7, 100, None));
        assert!(morning_greeting_due(NIGHT, 7, 100, Some(99)));
        assert!(!morning_greeting_due(NIGHT, 7, 100, Some(100)), "greeted already today");
    }

    #[test]
    fn the_window_is_four_to_noon_and_the_night_at_least_four_hours() {
        assert!(!morning_greeting_due(NIGHT, 3, 100, None));
        assert!(morning_greeting_due(NIGHT, 4, 100, None));
        assert!(morning_greeting_due(NIGHT, 11, 100, None));
        assert!(!morning_greeting_due(NIGHT, 12, 100, None));
        assert!(!morning_greeting_due(NIGHT, 23, 100, None));
        assert!(morning_greeting_due(MORNING_MIN_LOCKED_SECONDS, 8, 100, None));
        assert!(!morning_greeting_due(MORNING_MIN_LOCKED_SECONDS - 1.0, 8, 100, None));
        assert!(!morning_greeting_due(f64::NAN, 8, 100, None));
        assert!(!morning_greeting_due(f64::INFINITY, 8, 100, None));
    }

    #[test]
    fn a_clock_moved_back_a_day_still_greets() {
        assert!(morning_greeting_due(NIGHT, 8, 99, Some(100)));
    }
}
