// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! Nodding along to what the user is listening to (R38, `docs/music.md`).
//!
//! Nobody listens to the sound. The shell passes on two things its OS says --
//! something is playing, and somebody is watching it -- and the pet keeps a time
//! of its own. So it is not the song's time, and a talk with the picture out of
//! sight gets nodded at as well: no OS tells the two apart.
//!
//! It is the least of what the pet does. It starts from `Idle` alone, and
//! anything else that wants the pet has it at once.

use super::*;
use crate::behavior::timing::NOD_BEAT;

/// Played this long without a break before it counts, so that a chime, or a
/// video being skipped through, gets nothing.
pub(super) const SETTLED_SECONDS: f64 = 5.0;
/// Whole passes, so it ends with the head up: about fifteen seconds.
pub(super) const NOD_SECONDS: f64 = NOD_BEAT * 10.0;
/// From the end of one to the next, for as long as it goes on playing. Music
/// is on for hours beside somebody working.
pub(super) const SHORTEST_REST_SECONDS: f64 = 180.0;
pub(super) const LONGEST_REST_SECONDS: f64 = 300.0;
/// Silent for this long it was over, and what plays next is something new. The
/// gap between two songs is not.
pub(super) const OVER_SECONDS: f64 = 60.0;

#[derive(Debug, Clone, Copy)]
pub(super) struct Music {
    is_playing: bool,
    is_watched: bool,
    /// Listened to without a break since.
    since: Option<f64>,
    last_heard_at: f64,
    next_nod_at: f64,
    /// When the nodding under way started, and when it is to stop.
    nod: Option<(f64, f64)>,
}

impl Default for Music {
    fn default() -> Self {
        Self {
            is_playing: false,
            is_watched: false,
            since: None,
            last_heard_at: f64::NEG_INFINITY,
            next_nod_at: f64::NEG_INFINITY,
            nod: None,
        }
    }
}

impl PetRuntime {
    /// What the shell's OS says of anything that plays: that it does, and that
    /// it is being watched rather than only listened to. Said again whenever it
    /// changes, or as often as the shell likes.
    pub fn note_media(&mut self, is_playing: bool, is_watched: bool) {
        self.music.is_playing = is_playing;
        self.music.is_watched = is_watched;
    }

    pub(super) fn update_music(&mut self, now: f64) {
        let is_listening = self.music.is_playing && !self.music.is_watched;
        if is_listening {
            self.music.last_heard_at = now;
            self.music.since.get_or_insert(now);
        } else {
            self.music.since = None;
            if now - self.music.last_heard_at >= OVER_SECONDS {
                self.music.next_nod_at = f64::NEG_INFINITY;
            }
        }

        if self.behavior.state() == BehaviorState::Nod {
            let (since, until) = self.music.nod.unwrap_or((now, now));
            // Stopped halfway down, it still comes up first.
            let until = if is_listening {
                until
            } else {
                swift_min(until, since + ((now - since) / NOD_BEAT).ceil() * NOD_BEAT)
            };
            self.music.nod = Some((since, until));
            if now >= until || !self.is_free_to_nod() {
                self.music.nod = None;
                self.behavior
                    .handle(BehaviorInput::Reaction(CompanionReaction::Calm), now);
            }
            return;
        }
        self.music.nod = None;

        let has_settled = self.music.since.is_some_and(|since| now - since >= SETTLED_SECONDS);
        if !has_settled
            || now < self.music.next_nod_at
            || now < self.landing_until
            || now <= self.approach_hold_until
            || !self.is_free_to_nod()
            || !self.behavior.handle(BehaviorInput::BeginNod, now).changed
        {
            return;
        }
        let until = now + NOD_SECONDS;
        self.music.nod = Some((now, until));
        // Drawn here and nowhere else, so a session with no music in it draws
        // what it always did.
        let rest = SHORTEST_REST_SECONDS
            + (LONGEST_REST_SECONDS - SHORTEST_REST_SECONDS) * self.rng.unit();
        self.music.next_nod_at = until + rest;
        self.next_wander_at = swift_max(self.next_wander_at, until + 0.8);
        self.record("music", "nodding along");
    }

    /// Nobody has asked for the pet, and there is somebody to see it.
    fn is_free_to_nod(&self) -> bool {
        !self.is_hidden
            && self.away.is_none()
            && self.activity.active_source_id().is_none()
            && !self.activity.has_arrival_reaction()
            && !self.movement.has_route()
    }
}
