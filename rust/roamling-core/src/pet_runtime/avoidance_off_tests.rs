// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! What the cursor started has to end with "avoid pointer" off too (B13).
//! `EvadePointer` and `LookAtPointer` have no timer: they end when they are
//! told the cursor is far, and only the avoidance branch used to say so.

use super::*;

const STEP: f64 = 1.0 / 30.0;
const AWAY: WorldPoint = WorldPoint { x: -1000.0, y: -1000.0 };

fn pet(roaming: bool, avoidance: bool) -> PetRuntime {
    let mut pet = PetRuntime::new(WorldPoint::new(600.0, 400.0), RuntimeTuning::default(), 7);
    let frame = WorldRect::new(0.0, 0.0, 1280.0, 800.0);
    pet.set_displays(vec![DisplaySnapshot {
        id: "main".into(), name: "main".into(), frame, visible_frame: frame, scale: 1.0,
    }]);
    pet.set_flags(roaming, avoidance, true);
    pet
}

/// The cursor for a tick, given where the pet stands: where it is, whether the
/// affection key is held.
type Hand = fn(WorldPoint) -> (WorldPoint, bool);

fn gone(_: WorldPoint) -> (WorldPoint, bool) {
    (AWAY, false)
}

fn beside(pet: WorldPoint) -> (WorldPoint, bool) {
    (WorldPoint::new(pet.x + 60.0, pet.y), false)
}

fn petting(pet: WorldPoint) -> (WorldPoint, bool) {
    (WorldPoint::new(pet.x + 60.0, pet.y), true)
}

/// Ticks for `seconds` and answers with the state worn at each one.
fn run(pet: &mut PetRuntime, hand: Hand, user_idle: f64, now: &mut f64, seconds: f64) -> Vec<BehaviorState> {
    let until = *now + seconds;
    let mut seen = Vec::new();
    while *now < until {
        *now += STEP;
        pet.begin_tick(*now);
        let (pointer, affection_held) = hand(pet.position());
        seen.push(pet.finish_tick(&TickInput {
            now: *now, pointer, affection_held,
            primary_button_down: false, user_idle_duration: user_idle,
            capture_authorized: false, focus_authorized: false,
            did_query_focus: false, queried_focus: None, pointer_is_over_pet: false,
        }).state);
    }
    seen
}

#[test]
fn turning_avoidance_off_mid_escape_stops_the_running() {
    for hand in [beside as Hand, gone as Hand] {
        let (mut pet, mut now) = (pet(false, true), 100.0);
        run(&mut pet, beside, 0.0, &mut now, 0.3);
        assert_eq!(pet.state(), BehaviorState::EvadePointer);
        pet.set_pointer_avoidance_enabled(false);
        let stopped_at = pet.position();
        let seen = run(&mut pet, hand, 0.0, &mut now, 5.0);
        assert!(!seen.contains(&BehaviorState::EvadePointer),
            "still running {:.2} s later", seen.iter().filter(|s| **s == BehaviorState::EvadePointer).count() as f64 * STEP);
        assert_eq!(pet.state(), BehaviorState::Idle);
        assert!(pet.position().distance(stopped_at) < 40.0, "slid {:.0} pt", pet.position().distance(stopped_at));
        assert!(pet.preferred_tick_interval(now) > 1.0 / 30.0, "a pet at rest ticks slowly");
    }
}

#[test]
fn a_pet_let_off_an_escape_strolls_and_sleeps_again() {
    let (mut strolling, mut now) = (pet(true, true), 100.0);
    run(&mut strolling, beside, 0.0, &mut now, 0.3);
    strolling.set_pointer_avoidance_enabled(false);
    let seen = run(&mut strolling, gone, 0.0, &mut now, 90.0);
    assert!(seen.contains(&BehaviorState::Wander), "never strolled again");

    let (mut sleeper, mut now) = (pet(false, true), 100.0);
    run(&mut sleeper, beside, 0.0, &mut now, 0.3);
    sleeper.set_pointer_avoidance_enabled(false);
    run(&mut sleeper, gone, 10_000.0, &mut now, 30.0);
    assert_eq!(sleeper.state(), BehaviorState::Sleep);
}

/// Avoidance off all along, so nothing but the affection key ever makes this
/// pet look at the cursor -- and nothing made it stop.
#[test]
fn with_avoidance_off_a_glance_ends_when_the_hand_leaves() {
    let (mut pet, mut now) = (pet(false, false), 100.0);
    run(&mut pet, petting, 0.0, &mut now, 2.0);
    assert_eq!(pet.state(), BehaviorState::LookAtPointer);
    // The key is up and the hand still beside it: it goes on looking.
    run(&mut pet, beside, 0.0, &mut now, 2.0);
    assert_eq!(pet.state(), BehaviorState::LookAtPointer);
    let seen = run(&mut pet, gone, 0.0, &mut now, 2.0);
    assert!(seen.iter().filter(|s| **s == BehaviorState::LookAtPointer).count() < 5, "wags at nobody");
    assert_eq!(pet.state(), BehaviorState::Idle);
    run(&mut pet, gone, 10_000.0, &mut now, 30.0);
    assert_eq!(pet.state(), BehaviorState::Sleep);
}

#[test]
fn turning_avoidance_off_mid_glance_lets_the_glance_end() {
    let (mut pet, mut now) = (pet(false, true), 100.0);
    run(&mut pet, |at| (WorldPoint::new(at.x + 140.0, at.y), false), 0.0, &mut now, 1.0);
    assert_eq!(pet.state(), BehaviorState::LookAtPointer);
    pet.set_pointer_avoidance_enabled(false);
    run(&mut pet, gone, 0.0, &mut now, 1.0);
    assert_eq!(pet.state(), BehaviorState::Idle);
}
