// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! A display that goes away while the pet is walking to a seat on it (B13).

use super::*;
use crate::activity::CompanionEventKind;

const STEP: f64 = 1.0 / 30.0;

fn display(id: &str, x: f64) -> DisplaySnapshot {
    let frame = WorldRect::new(x, 0.0, 1280.0, 800.0);
    DisplaySnapshot { id: id.into(), name: id.into(), frame, visible_frame: frame, scale: 1.0 }
}

fn left() -> DisplaySnapshot {
    display("left", -1280.0)
}

fn main() -> DisplaySnapshot {
    display("main", 0.0)
}

fn right() -> DisplaySnapshot {
    display("right", 1280.0)
}

/// An agent speaks up from a window whose left edge is at `x`.
fn agent_at(pet: &mut PetRuntime, x: f64, now: f64) {
    let window = LocationHint::new(Some(WorldRect::new(x, 200.0, 400.0, 400.0)), 0.8);
    pet.handle_activity_event(
        CompanionEvent::new(
            format!("e{now}"), "claude-code:s", now,
            CompanionEventKind::ActivityStarted, 1.0, Some(window),
        ),
        now,
    );
}

/// Where the pet was and what it wore on every tick from `from` to `until`.
fn run(pet: &mut PetRuntime, from: f64, until: f64) -> Vec<(WorldPoint, BehaviorState)> {
    run_idle(pet, 0.0, from, until)
}

fn run_idle(pet: &mut PetRuntime, idle: f64, from: f64, until: f64) -> Vec<(WorldPoint, BehaviorState)> {
    let mut seen = Vec::new();
    for i in 0.. {
        let now = from + f64::from(i) * STEP;
        if now > until {
            break;
        }
        pet.begin_tick(now);
        let out = pet.finish_tick(&TickInput {
            now, pointer: WorldPoint::new(5000.0, 5000.0),
            primary_button_down: false, user_idle_duration: idle,
            capture_authorized: false, focus_authorized: false,
            did_query_focus: false, queried_focus: None,
            pointer_is_over_pet: false, affection_held: false,
        });
        seen.push((pet.movement.position(), out.state));
    }
    seen
}

/// On the main display and on the way to a window on the one to its left.
fn walking_left(desk: Vec<DisplaySnapshot>, start: f64, until: f64) -> PetRuntime {
    let mut pet = PetRuntime::new(WorldPoint::new(start, 500.0), RuntimeTuning::default(), 7);
    pet.set_displays(desk);
    pet.set_flags(false, true, true);
    agent_at(&mut pet, -900.0, 100.0);
    run(&mut pet, 100.0, until);
    assert_eq!(pet.state(), BehaviorState::TravelToInterest);
    assert!(pet.movement.destination().unwrap().x < 0.0);
    pet
}

fn unplug(pet: &mut PetRuntime, desk: Vec<DisplaySnapshot>, now: f64) {
    let here = pet.movement.position();
    pet.handle_display_change(desk, here, now);
}

fn stays_on(display: &DisplaySnapshot, pet: &PetRuntime, seen: &[(WorldPoint, BehaviorState)]) {
    let (width, height) = (pet.object_size.width, pet.object_size.height);
    let room = display.visible_frame.inset_by(width / 2.0, height / 2.0);
    let astray = seen.iter().map(|(point, _)| *point).filter(|point| !room.contains(*point));
    let furthest = astray.min_by(|a, b| a.x.total_cmp(&b.x));
    assert_eq!(furthest, None, "walked off the only display left");
}

#[test]
fn a_walk_to_an_unplugged_display_ends_on_the_one_that_is_left() {
    // Still on the main display, and already across on the one that goes.
    for (start, until) in [(400.0, 101.0), (100.0, 106.0)] {
        let mut pet = walking_left(vec![main(), left()], start, until);
        unplug(&mut pet, vec![main()], until);
        let seen = run(&mut pet, until, until + 40.0);
        stays_on(&main(), &pet, &seen);
        assert_ne!(pet.state(), BehaviorState::TravelToInterest);
        assert!(!pet.movement.has_route());
        assert!(seen.iter().any(|(_, worn)| *worn == BehaviorState::Spark), "the hello it owed was lost");
    }
}

/// The desktop puts the window on the display that is left, and the next thing
/// the agent says carries where it is now.
#[test]
fn the_pet_follows_the_window_to_the_display_that_is_left() {
    let mut pet = walking_left(vec![main(), left()], 400.0, 101.0);
    unplug(&mut pet, vec![main()], 101.0);
    let mut seen = run(&mut pet, 101.0, 104.0);
    agent_at(&mut pet, 700.0, 104.0);
    seen.extend(run(&mut pet, 104.0, 140.0));
    stays_on(&main(), &pet, &seen);
    let x = pet.movement.position().x;
    assert!((600.0..1200.0).contains(&x), "sat at {x}, not beside the window");
}

/// Windows says the desk changed whenever the pet crosses onto a display with
/// another scale, and unplugging some other display is no reason to stop.
#[test]
fn a_walk_whose_seat_is_still_there_is_not_replanned() {
    for desk in [vec![main(), left(), right()], vec![main(), left()]] {
        let mut pet = walking_left(vec![main(), left(), right()], 400.0, 101.0);
        let seat = pet.movement.destination();
        unplug(&mut pet, desk, 101.0);
        assert!(pet.placement.is_travelling(), "the trip was thrown away");
        run(&mut pet, 101.0, 101.1);
        assert_eq!(pet.movement.destination(), seat);
        run(&mut pet, 101.1, 160.0);
        let off = pet.movement.position().distance(seat.unwrap());
        assert!(off <= 4.0, "stopped {off} from the seat");
    }
}

/// The walk to bed is the other one the placement director remembers.
#[test]
fn a_pet_going_to_bed_on_an_unplugged_display_sleeps_on_the_one_that_is_left() {
    let mut pet = PetRuntime::new(WorldPoint::new(-640.0, 400.0), RuntimeTuning::default(), 7);
    pet.set_displays(vec![main(), left()]);
    pet.set_flags(true, true, true);
    let idle = pet.tuning.idle_before_rest + 1.0;
    let mut now = 100.0;
    while !(pet.state() == BehaviorState::FindSleepSpot && pet.movement.has_route()) {
        run_idle(&mut pet, idle, now, now);
        now += STEP;
        assert!(now < 130.0, "never went to bed: {:?}", pet.state());
    }
    unplug(&mut pet, vec![main()], now);
    let seen = run_idle(&mut pet, idle, now, now + 40.0);
    stays_on(&main(), &pet, &seen);
    assert_eq!(pet.state(), BehaviorState::Sleep);
}
