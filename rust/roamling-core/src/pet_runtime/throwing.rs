// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! Let go of mid-swing, the pet flies: it falls, bounces off the ends of the
//! screen, comes to a stop on the bottom of it and sits there reeling.
//! `docs/throwing.md` is the flow.
//!
//! Everything is measured in the short side of the display it was thrown on.
//! A hand moves with the screen, not with the pet: measured in bodies, a pet
//! kept small was thrown by an ordinary drag. And a throw lasts as long on a
//! phone as on a 4K monitor.

use super::*;
use std::collections::VecDeque;

/// How far back the hand is looked at when it lets go. Longer, and a flick at
/// the end of a slow carry is averaged away; shorter, and one late event is
/// the whole answer.
const HAND_WINDOW: f64 = 0.1;
/// Less than this between the ends of the window says nothing about speed.
const SHORTEST_SWING: f64 = 0.015;

/// Short sides a second. At the slowest a hand is taken to have thrown it, and
/// the fastest it flies whatever the hand did.
const THROWN_AT: f64 = 1.0;
const FASTEST: f64 = 3.0;
/// Short sides a second, a second. The top of a screen is 1.1 s up.
const GRAVITY: f64 = 1.65;
/// What is left of the speed into a wall, and into the floor.
const WALL_KEEPS: f64 = 0.6;
const FLOOR_KEEPS: f64 = 0.5;
/// What is left of the speed along the floor after touching it.
const FLOOR_GRIP: f64 = 0.75;
/// A bounce slower than this is not one: from here it rolls.
const LAST_BOUNCE: f64 = 0.18;
const ROLLING_DRAG: f64 = 1.4;
/// It does not stop astride two displays: at this it rolls off the seam.
const CREEP: f64 = 0.2;
/// Whatever happens, it is over by then.
const LONGEST: f64 = 6.0;
/// The fall is stepped finer than the ticks, or a slow tick would change it.
const FINEST_STEP: f64 = 1.0 / 240.0;
/// Two displays with this much between them are side by side.
const SEAM: f64 = 2.0;
/// How fast it turns at one short side a second. The built-in turn is 0.48 s
/// long at 1.
const SPIN: f64 = 0.8;

/// Where the hand has been, for as long as it matters.
#[derive(Debug, Clone, Default)]
pub(super) struct Grip(VecDeque<(f64, WorldPoint)>);

impl Grip {
    pub(super) fn moved(&mut self, pointer: WorldPoint, now: f64) {
        self.0.push_back((now, pointer));
        while self.0.front().is_some_and(|(at, _)| now - at > HAND_WINDOW) {
            self.0.pop_front();
        }
    }

    /// How fast the hand was going when it let go, having stopped first or not.
    fn let_go(&mut self, pointer: WorldPoint, now: f64) -> WorldVector {
        self.moved(pointer, now);
        let from = self.0.front().copied();
        self.0.clear();
        match from {
            Some((at, start)) if now - at >= SHORTEST_SWING => {
                pointer.vector_from(start).divided_by(now - at)
            }
            _ => WorldVector::ZERO,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Flight {
    velocity: WorldVector,
    /// How fast the hand was, in short sides a second.
    hand: f64,
    /// The short side of the display it was thrown on.
    unit: f64,
    is_rolling: bool,
    ends_by: f64,
}

impl PetRuntime {
    /// Off it goes, if the hand was swinging. Returns whether it was.
    pub(super) fn throw(&mut self, pointer: WorldPoint, now: f64) -> bool {
        let hand = self.grip.let_go(pointer, now);
        let Some(display) = self.world.nearest_display(pointer) else { return false };
        let size = display.visible_frame.size;
        let unit = swift_min(size.width, size.height);
        if !(unit > 0.0) || !(hand.length() >= THROWN_AT * unit) {
            return false;
        }
        self.is_dragging = false;
        self.caught_animation_until = 0.0;
        // A drag goes where the hand goes, ends of the screen or not.
        let inside = self.world.clamp(self.movement.position(), self.object_size);
        self.movement.teleport(inside, true);
        self.movement.set_velocity(hand);
        self.behavior.handle(BehaviorInput::Thrown, now);
        self.flight = Some(Flight {
            hand: hand.length() / unit,
            velocity: hand.limited(FASTEST * unit),
            unit,
            is_rolling: false,
            ends_by: now + LONGEST,
        });
        true
    }

    /// Runs the pet while it flies and while it reels. Returns whether it did,
    /// in which case nothing else has it this tick.
    pub(super) fn update_throw(&mut self, now: f64, delta_time: f64) -> bool {
        if self.behavior.state().is_tumbling() {
            self.record("pet", state_name(self.behavior.state()));
        }
        let Some(mut flight) = self.flight else {
            return self.behavior.state().is_tumbling();
        };
        self.record("hand", &format!("threw it at {:.1}", flight.hand));
        let mut position = self.movement.position();
        let steps = (delta_time / FINEST_STEP).ceil().max(1.0);
        for _ in 0..steps as usize {
            self.fall(&mut flight, &mut position, delta_time / steps);
        }
        self.movement.teleport(position, false);
        // Nothing walks on it. It says which way the pet is turning.
        self.movement.set_velocity(flight.velocity);
        self.flight = Some(flight);
        if flight.velocity == WorldVector::ZERO || now >= flight.ends_by {
            self.end_flight(now);
        }
        true
    }

    /// It stops where it is, dizzy.
    pub(super) fn end_flight(&mut self, now: f64) {
        self.flight = None;
        let inside = self.world.clamp(self.movement.position(), self.object_size);
        self.movement.teleport(inside, true);
        self.behavior.handle(BehaviorInput::Landed, now);
        self.approach_hold_until = 0.0;
        self.next_wander_at = now + crate::behavior::timing::DIZZY + 0.6;
        // Nobody chose this spot. On a video it does not get the while a pet
        // put down there is given.
        self.away_after = now;
        self.persist_position = true;
    }

    /// One axis at a time, each from a body that is on the screen. Moved both
    /// ways at once, a pet passing from one display to another of a different
    /// height is briefly through the end of both, and lands on the wrong one.
    fn fall(&self, flight: &mut Flight, position: &mut WorldPoint, seconds: f64) {
        let unit = flight.unit;
        let velocity = &mut flight.velocity;
        // The floor of one display is not that of the next.
        let below = position.offset(WorldVector::new(0.0, SEAM));
        if flight.is_rolling && !matches!(self.end_reached(below, false), Some(End::High(_))) {
            flight.is_rolling = false;
        }
        if flight.is_rolling {
            let off_seam = self.world.clamp(*position, self.object_size).vector_from(*position);
            let rest = WorldVector::new(off_seam.dx, 0.0).normalized().scaled(CREEP * unit);
            *velocity = velocity.moved_toward(rest, ROLLING_DRAG * unit * seconds);
        } else {
            velocity.dy += GRAVITY * unit * seconds;
        }

        position.y += velocity.dy * seconds;
        let half = self.object_size.height / 2.0;
        match self.end_reached(*position, false) {
            Some(End::Low(top)) => {
                position.y = top + half;
                velocity.dy = velocity.dy.abs() * WALL_KEEPS;
            }
            Some(End::High(bottom)) => {
                position.y = bottom - half;
                if !flight.is_rolling {
                    velocity.dy = -velocity.dy.abs() * FLOOR_KEEPS;
                    velocity.dx *= FLOOR_GRIP;
                    if -velocity.dy < LAST_BOUNCE * unit {
                        velocity.dy = 0.0;
                        flight.is_rolling = true;
                    }
                }
            }
            None => {}
        }

        position.x += velocity.dx * seconds;
        let half = self.object_size.width / 2.0;
        match self.end_reached(*position, true) {
            Some(End::Low(left)) => {
                position.x = left + half;
                velocity.dx = velocity.dx.abs() * WALL_KEEPS;
            }
            Some(End::High(right)) => {
                position.x = right - half;
                velocity.dx = -velocity.dx.abs() * WALL_KEEPS;
            }
            None => {}
        }
    }

    /// The end of the screen a pet at `position` is through, along one axis.
    /// Where another display goes on from there, for all of the body, it is
    /// not an end.
    fn end_reached(&self, position: WorldPoint, is_across: bool) -> Option<End> {
        let size = self.object_size;
        let body = (
            Span::around(position.x, size.width),
            Span::around(position.y, size.height),
        );
        let spans = |frame: WorldRect| {
            let across = Span { low: frame.min_x(), high: frame.max_x() };
            let down = Span { low: frame.min_y(), high: frame.max_y() };
            if is_across { (across, down) } else { (down, across) }
        };
        let (along, beside) = if is_across { body } else { (body.1, body.0) };
        let screens = || self.displays.iter().map(|display| spans(display.visible_frame));
        let goes_on = |past: f64| {
            screens().any(|(its, sides)| {
                its.low - SEAM <= past && past <= its.high + SEAM && sides.covers(beside)
            })
        };
        let mut low: Option<f64> = None;
        let mut high: Option<f64> = None;
        for (its, sides) in screens() {
            if !its.overlaps(along) || !sides.overlaps(beside) {
                continue;
            }
            if along.low < its.low && !goes_on(its.low - 2.0 * SEAM) {
                low = Some(low.map_or(its.low, |end| swift_max(end, its.low)));
            }
            if along.high > its.high && !goes_on(its.high + 2.0 * SEAM) {
                high = Some(high.map_or(its.high, |end| swift_min(end, its.high)));
            }
        }
        low.map(End::Low).or(high.map(End::High))
    }

    /// The drawn turn at the speed it is going.
    pub(super) fn spin_rate(&self) -> f64 {
        self.flight.map_or(1.0, |flight| {
            clamped(flight.velocity.length() / flight.unit * SPIN, 0.3, 1.5)
        })
    }
}

#[derive(Debug, Clone, Copy)]
enum End {
    /// The left, or the top.
    Low(f64),
    High(f64),
}

/// A stretch along one axis.
#[derive(Debug, Clone, Copy)]
struct Span {
    low: f64,
    high: f64,
}

impl Span {
    fn around(middle: f64, length: f64) -> Self {
        Self { low: middle - length / 2.0, high: middle + length / 2.0 }
    }

    /// Touching is not overlapping: a pet against a wall is not behind it.
    fn overlaps(self, other: Span) -> bool {
        self.low + SEAM / 4.0 < other.high && other.low + SEAM / 4.0 < self.high
    }

    fn covers(self, other: Span) -> bool {
        self.low - SEAM <= other.low && other.high <= self.high + SEAM
    }
}
