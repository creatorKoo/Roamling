// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! A cursor left lying on the way to a work seat (B13).

use super::*;
use crate::activity::CompanionEventKind;
use crate::emptiness::LuminanceField;

const STEP: f64 = 1.0 / 30.0;

struct Desk {
    pet: PetRuntime,
    window: WorldRect,
    now: f64,
}

/// What a stretch of time looked like from the outside.
#[derive(Debug, Default)]
struct Seen {
    /// Times the pet backed off from the cursor.
    bumps: usize,
    /// Times it set off for a seat.
    departures: usize,
    hello: bool,
}

impl Desk {
    /// The pet has been standing at `start` for a while when an agent in
    /// `window` starts working. `text` puts a capture of a busy window up.
    fn new(start: WorldPoint, window: WorldRect, text: bool) -> Self {
        let frame = WorldRect::new(0.0, 0.0, 1600.0, 900.0);
        let mut pet = PetRuntime::new(start, RuntimeTuning::default(), 7);
        pet.set_displays(vec![DisplaySnapshot {
            id: "main".into(), name: "main".into(), frame, visible_frame: frame, scale: 1.0,
        }]);
        pet.set_flags(false, true, true);
        if text {
            pet.set_luminance(Some(busy(frame, window)));
        }
        let mut desk = Self { pet, window, now: 100.0 };
        desk.run(WorldPoint::new(-1000.0, -1000.0), 5.0);
        desk.say(CompanionEventKind::ActivityStarted);
        desk
    }

    fn say(&mut self, kind: CompanionEventKind) {
        let now = self.now;
        self.pet.handle_activity_event(
            CompanionEvent::new(
                format!("e{now}"), "claude-code:s", now, kind, 1.0,
                Some(LocationHint::new(Some(self.window), 0.8)),
            ),
            now,
        );
    }

    fn run(&mut self, cursor: WorldPoint, seconds: f64) -> Seen {
        let mut seen = Seen::default();
        let until = self.now + seconds;
        while self.now < until {
            let before = self.pet.state();
            self.pet.begin_tick(self.now);
            let after = self.pet.finish_tick(&TickInput {
                now: self.now, pointer: cursor,
                primary_button_down: false, user_idle_duration: 1.0,
                capture_authorized: self.pet.luminance.is_some(), focus_authorized: false,
                did_query_focus: false, queried_focus: None,
                pointer_is_over_pet: false, affection_held: false,
            }).state;
            if after != before {
                seen.bumps += usize::from(after == BehaviorState::EvadePointer);
                seen.departures += usize::from(after == BehaviorState::TravelToInterest);
                seen.hello |= after == BehaviorState::Spark;
            }
            self.now += STEP;
        }
        seen
    }

    fn gap(&self) -> f64 {
        self.window.distance(self.pet.movement.position())
    }
}

/// Text over the lower left of the window, the way a terminal fills up.
fn busy(frame: WorldRect, window: WorldRect) -> LuminanceField {
    let (columns, rows) = (80usize, 45usize);
    let cell = frame.size.width / columns as f64;
    let samples = (0..rows)
        .flat_map(|row| (0..columns).map(move |column| (row, column)))
        .map(|(row, column)| {
            let point = WorldPoint::new((column as f64 + 0.5) * cell, (row as f64 + 0.5) * cell);
            let text = window.contains(point) && point.x < window.min_x() + window.size.width * 0.6;
            if !text { 1.0 } else if (row + column) % 2 == 0 { 0.1 } else { 0.9 }
        })
        .collect();
    LuminanceField::new(frame, columns, rows, samples).unwrap()
}

fn window() -> WorldRect {
    WorldRect::new(800.0, 200.0, 600.0, 500.0)
}

const START: WorldPoint = WorldPoint { x: 150.0, y: 640.0 };
const ELSEWHERE: WorldPoint = WorldPoint { x: 400.0, y: 100.0 };

/// The cursor lies between the pet and every seat at the window. The pet says
/// hello from where it stands and comes over once the way is free. It used to
/// walk up to the cursor and back off from it, four or five times over.
#[test]
fn a_cursor_left_on_the_way_is_not_walked_into() {
    for text in [false, true] {
        for x in [350.0, 450.0] {
            let mut desk = Desk::new(START, window(), text);
            let seen = desk.run(WorldPoint::new(x, START.y), 60.0);
            assert_eq!(seen.bumps, 0, "text {text}, cursor {x}: {seen:?}");
            assert!(seen.hello, "text {text}, cursor {x}: {seen:?}");
            desk.run(ELSEWHERE, 25.0);
            assert!(desk.gap() < 100.0, "text {text}, cursor {x}: stayed {} away", desk.gap());
        }
    }
}

/// Only the way to one seat is cut off, so the pet takes another.
#[test]
fn a_seat_with_a_free_way_to_it_is_taken_instead() {
    let mut desk = Desk::new(START, window(), true);
    let seen = desk.run(WorldPoint::new(550.0, START.y), 60.0);
    assert_eq!((seen.bumps, seen.departures), (0, 1), "{seen:?}");
    assert!(desk.gap() < 100.0, "stayed {} away", desk.gap());
}

/// Put down at many distances, because a pet that only looked twice a second
/// walked from out of the cursor's notice to within its reach between looks.
#[test]
fn a_cursor_put_down_in_front_of_a_walking_pet_stops_it_short() {
    let window = WorldRect::new(900.0, 200.0, 600.0, 500.0);
    for text in [false, true] {
        for step in 0..20 {
            let mut desk = Desk::new(START, window, text);
            desk.run(ELSEWHERE, 1.0);
            assert_eq!(desk.pet.state(), BehaviorState::TravelToInterest);
            let here = desk.pet.movement.position();
            let cursor = WorldPoint::new(here.x + 200.0 + f64::from(step) * 9.0, here.y);
            let seen = desk.run(cursor, 12.0);
            let left = desk.pet.movement.position().distance(cursor);
            assert_eq!(seen.bumps, 0, "text {text}, {step}: {seen:?}");
            assert!((150.0..=170.0).contains(&left), "text {text}, {step}: stopped {left} short");
            desk.run(ELSEWHERE, 25.0);
            assert!(desk.gap() < 100.0, "text {text}, {step}: stayed {} away", desk.gap());
        }
    }
}

/// A hand at work crosses the way far ahead of the pet all the time.
#[test]
fn a_cursor_far_ahead_does_not_change_a_walk_under_way() {
    let mut desk = Desk::new(START, window(), false);
    desk.run(ELSEWHERE, 1.0);
    let seat = desk.pet.movement.destination();
    assert!(seat.is_some());
    let cursor = WorldPoint::new(550.0, START.y);
    desk.run(cursor, 1.0);
    let left = desk.pet.movement.position().distance(cursor);
    assert!(left > 170.0, "already up against it, {left} away");
    assert_eq!(desk.pet.movement.destination(), seat);
}

/// The way to another display bends through the middle of the seam. This
/// cursor is on that way and well clear of the straight line.
#[test]
fn the_way_through_a_seam_is_the_one_that_is_checked() {
    let window = WorldRect::new(1700.0, 300.0, 600.0, 480.0);
    let mut desk = Desk::new(WorldPoint::new(1000.0, 740.0), window, false);
    let displays = [0.0, 1280.0].map(|x| {
        let frame = WorldRect::new(x, 0.0, 1280.0, 800.0);
        DisplaySnapshot { id: format!("{x}"), name: format!("{x}"), frame, visible_frame: frame, scale: 1.0 }
    });
    desk.pet.set_displays(displays.to_vec());
    let seen = desk.run(WorldPoint::new(1168.0, 535.0), 40.0);
    assert_eq!(seen.bumps, 0, "{seen:?}");
}

/// With avoidance off the pet backs off from nothing, so nothing is in its way.
#[test]
fn with_avoidance_off_the_cursor_is_walked_past() {
    let mut desk = Desk::new(START, window(), false);
    desk.pet.set_pointer_avoidance_enabled(false);
    let seen = desk.run(WorldPoint::new(450.0, START.y), 40.0);
    assert_eq!(seen.bumps, 0, "{seen:?}");
    assert!(desk.gap() < 100.0, "stayed {} away", desk.gap());
}
