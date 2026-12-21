// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! The morning greeting (R32): a phone pet comes back from behind the night's
//! lock curled up asleep, gets up the way it always does, and waves once.
//!
//! Whether a given unlock is the morning's is `crate::moments`. This is only
//! the sequence, and it is built out of what the pet already does -- the
//! curl-up, the wake and stretch of the rest lifecycle, and the wave a
//! finished agent turn gets. Nothing here draws from the aimlessness, so the
//! recorded session replays unchanged: no desktop shell ever starts one.

use super::*;

/// Asleep long enough to be seen asleep: the window is attached and drawing
/// well inside a second.
pub(super) const MORNING_ASLEEP_SECONDS: f64 = 1.0;
/// Friends out together do not get up as one.
pub(super) const MORNING_STAGGER_SECONDS: f64 = 0.4;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum MorningGreeting {
    /// Curled up until `until`; the shell's "the user is here" is not allowed
    /// to wake it before then.
    Asleep { until: f64 },
    /// Woken: waiting for the stretch to hand back to `Idle`, to wave.
    GettingUp,
}

impl PetRuntime {
    /// Start the morning greeting. `order` is the friend's place among those
    /// out, so they get up one after another. A pet in the hand is left be.
    pub fn greet_morning(&mut self, now: f64, order: u32) {
        if self.behavior.state().is_held() {
            return;
        }
        self.is_evade_transitioning = false;
        self.approach_hold_until = 0.0;
        self.landing_until = 0.0;
        // Down into the curl the way rest takes it, so every transition is one
        // the state machine already makes. A pet mid-reaction settles first:
        // `BeginRest` is refused from anything but a standing pet.
        if !self.behavior.state().is_resting() && !self.behavior.state().allows_rest_entry() {
            self.behavior
                .handle(BehaviorInput::Reaction(CompanionReaction::Calm), now);
        }
        self.behavior.handle(BehaviorInput::BeginRest, now);
        self.behavior.handle(BehaviorInput::SeekSleepSpot, now);
        self.movement.cancel_route(true);
        self.behavior.handle(BehaviorInput::SleepSpotReached, now);
        if self.behavior.state() != BehaviorState::Sleep {
            return;
        }
        self.next_wander_at = f64::INFINITY;
        let until = now + MORNING_ASLEEP_SECONDS + MORNING_STAGGER_SECONDS * f64::from(order);
        self.morning = Some(MorningGreeting::Asleep { until });
    }

    /// Whether the shell's fresh input must not wake the pet yet.
    pub(super) fn is_morning_asleep(&self) -> bool {
        matches!(self.morning, Some(MorningGreeting::Asleep { .. }))
    }

    /// Runs after the state machine's own tick, so a stretch that ended this
    /// tick is `Idle` here and the wave starts in the same tick.
    pub(super) fn update_morning_greeting(&mut self, now: f64) {
        let Some(greeting) = self.morning else { return };
        let state = self.behavior.state();
        match greeting {
            MorningGreeting::Asleep { until } => {
                if state != BehaviorState::Sleep {
                    // Something else woke it -- a hand coming close. It is
                    // still getting up, and still waves at the end.
                    self.morning = Some(MorningGreeting::GettingUp);
                } else if now >= until {
                    self.cancel_rest_for_activity(now);
                    self.morning = Some(MorningGreeting::GettingUp);
                }
            }
            MorningGreeting::GettingUp => match state {
                BehaviorState::Wake | BehaviorState::Stretch => {}
                BehaviorState::Idle => {
                    self.behavior.handle(
                        BehaviorInput::Reaction(CompanionReaction::SmallCelebrate),
                        now,
                    );
                    self.next_wander_at = swift_max(
                        self.next_wander_at,
                        now + crate::behavior::timing::CELEBRATE + 0.8,
                    );
                    self.morning = None;
                }
                // Picked up, or looking at a hand: the user is already with
                // the pet, and a wave now would be at nobody.
                _ => self.morning = None,
            },
        }
    }
}
