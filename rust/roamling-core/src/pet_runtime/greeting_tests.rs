// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! The morning greeting (R32), driven the way the Android shell drives a pet:
//! handheld tuning and style, no capture, the finger far away, and the input
//! clock restarted by the unlock that brings the pet back.

use super::*;
use crate::behavior::timing::{CELEBRATE, FULL_CELEBRATE, FULL_STRETCH, WAKE};
use greeting::{MORNING_ASLEEP_SECONDS, MORNING_STAGGER_SECONDS};

const UNLOCK: f64 = 1_000.0;
const STEP: f64 = 1.0 / 60.0;

fn phone_pet() -> PetRuntime {
    let frame = WorldRect::new(0.0, 24.0, 384.0, 790.0);
    let mut pet = PetRuntime::new(WorldPoint::new(192.0, 400.0), RuntimeTuning::handheld(), 7);
    pet.set_object_size(WorldSize::new(62.4, 67.6));
    pet.set_displays(vec![DisplaySnapshot {
        id: "android".into(), name: String::new(), frame, visible_frame: frame, scale: 1.0,
    }]);
    pet.set_roaming_style(RoamingStyle::Handheld);
    pet
}

/// What `PreviewRuntime.tick` sends with no finger down: the last input was
/// the unlock at `UNLOCK`.
fn input(now: f64) -> TickInput {
    TickInput {
        now, pointer: WorldPoint::new(-10_000.0, -10_000.0),
        primary_button_down: false, user_idle_duration: swift_max(now - UNLOCK, 0.0),
        capture_authorized: false, focus_authorized: false,
        did_query_focus: false, queried_focus: None,
        pointer_is_over_pet: false, affection_held: false,
    }
}

fn tick(pet: &mut PetRuntime, now: f64) -> TickOutput {
    pet.begin_tick(now);
    pet.finish_tick(&input(now))
}

/// Every (time, state) the pet passes through from `from` to `to`.
fn run(pet: &mut PetRuntime, from: f64, to: f64) -> Vec<(f64, BehaviorState, PetCapability)> {
    let mut seen = Vec::new();
    let mut now = from;
    while now <= to {
        let out = tick(pet, now);
        if seen.last().map(|(_, state, _)| *state) != Some(out.state) {
            seen.push((now, out.state, out.capability));
        }
        now += STEP;
    }
    seen
}

fn states(seen: &[(f64, BehaviorState, PetCapability)]) -> Vec<BehaviorState> {
    seen.iter().map(|(_, state, _)| *state).collect()
}

fn entered(seen: &[(f64, BehaviorState, PetCapability)], state: BehaviorState) -> f64 {
    seen.iter().find(|(_, s, _)| *s == state).map(|(t, _, _)| *t)
        .unwrap_or_else(|| panic!("never entered {state:?}: {seen:?}"))
}

#[test]
fn found_asleep_then_gets_up_and_waves_once() {
    let mut pet = phone_pet();
    pet.greet_morning(UNLOCK, 0);
    assert_eq!(pet.state(), BehaviorState::Sleep);
    assert!(
        (pet.preferred_tick_interval(UNLOCK + 0.7) - 0.3).abs() < 1e-9,
        "a sleeper's half-second ticks would get it up late",
    );
    let seen = run(&mut pet, UNLOCK, UNLOCK + 6.0);
    assert_eq!(
        &states(&seen)[..5],
        &[BehaviorState::Sleep, BehaviorState::Wake, BehaviorState::Stretch,
          BehaviorState::Greet, BehaviorState::Idle],
        "{seen:?}",
    );
    assert_eq!(seen[0].2, PetCapability::Sleep, "the curl is what the unlock shows");
    let wake = entered(&seen, BehaviorState::Wake);
    assert!((wake - UNLOCK - MORNING_ASLEEP_SECONDS).abs() <= STEP, "woke at {wake}");
    let wave = entered(&seen, BehaviorState::Greet);
    assert!((wave - wake - WAKE - FULL_STRETCH).abs() <= 2.0 * STEP, "waved at {wave}");
    assert_eq!(
        seen.iter().find(|(_, s, _)| *s == BehaviorState::Greet).unwrap().2,
        PetCapability::Greet,
    );
    let idle = seen.iter().rev().find(|(_, s, _)| *s == BehaviorState::Idle).unwrap().0;
    assert!((idle - wave - CELEBRATE).abs() <= 2.0 * STEP, "stood at {idle}");
    assert_eq!(states(&seen).iter().filter(|s| **s == BehaviorState::Greet).count(), 1);
}

#[test]
fn the_wave_is_followed_by_stillness_not_a_walk() {
    let mut pet = phone_pet();
    pet.greet_morning(UNLOCK, 0);
    let wave = entered(&run(&mut pet, UNLOCK, UNLOCK + 4.0), BehaviorState::Greet);
    let after = run(&mut pet, UNLOCK + 4.0 + STEP, wave + CELEBRATE + 0.7);
    assert!(!states(&after).contains(&BehaviorState::Wander), "{after:?}");
}

/// The built-in wave is longer than the Petdex row. The state has to wait for
/// it, and the stillness after it has to start from its end.
#[test]
fn a_longer_wave_of_its_own_is_seen_through() {
    let mut pet = phone_pet();
    pet.set_greet_track("greeting", FULL_CELEBRATE);
    pet.greet_morning(UNLOCK, 0);
    let up = MORNING_ASLEEP_SECONDS + WAKE + FULL_STRETCH;
    let until = UNLOCK + up + FULL_CELEBRATE + 0.1;
    let seen = run(&mut pet, UNLOCK, until);
    let wave = entered(&seen, BehaviorState::Greet);
    let idle = seen.iter().rev().find(|(_, s, _)| *s == BehaviorState::Idle).unwrap().0;
    assert!((idle - wave - FULL_CELEBRATE).abs() <= 2.0 * STEP, "stood at {idle}");
    let after = run(&mut pet, until + STEP, wave + FULL_CELEBRATE + 0.7);
    assert!(!states(&after).contains(&BehaviorState::Wander), "{after:?}");
}

/// Only a track of the pet's own stretches the state. The `waving` row under
/// any of its names is Petdex's 0.7 s, and no track may hold the pet for long.
#[test]
fn a_borrowed_wave_keeps_the_petdex_length() {
    let mut pet = phone_pet();
    for (name, seconds, expected) in [
        ("waving", 2.0, CELEBRATE),
        ("wave", 2.0, CELEBRATE),
        ("celebrate", 0.4, CELEBRATE),
        ("celebrate", 0.9, 0.9),
        ("party", 5.0, FULL_CELEBRATE),
        ("celebrate", f64::NAN, CELEBRATE),
        ("celebrate", f64::INFINITY, CELEBRATE),
    ] {
        pet.set_celebrate_track(name, seconds);
        assert_eq!(pet.behavior.celebrate_duration(), expected, "{name} {seconds}");
        assert_eq!(pet.behavior.greet_duration(), CELEBRATE, "one is not the other");
    }
    for (name, seconds, expected) in [("waving", 2.0, CELEBRATE), ("greeting", 1.1, 1.1), ("greeting", 5.0, FULL_CELEBRATE)] {
        pet.set_greet_track(name, seconds);
        assert_eq!(pet.behavior.greet_duration(), expected, "{name} {seconds}");
    }
}

#[test]
fn friends_get_up_one_after_another() {
    for order in 0..3u32 {
        let mut pet = phone_pet();
        pet.greet_morning(UNLOCK, order);
        let wake = entered(&run(&mut pet, UNLOCK, UNLOCK + 4.0), BehaviorState::Wake);
        let expected = UNLOCK + MORNING_ASLEEP_SECONDS + MORNING_STAGGER_SECONDS * f64::from(order);
        assert!((wake - expected).abs() <= STEP, "friend {order} woke at {wake}");
    }
}

#[test]
fn a_walking_or_reacting_pet_is_curled_up_all_the_same() {
    // Walking: the handheld pet strolls within its first seconds.
    let mut walking = phone_pet();
    let mut now = 0.0;
    while walking.state() != BehaviorState::Wander {
        assert!(now < 60.0, "never set off");
        walking.begin_tick(now);
        walking.finish_tick(&TickInput { user_idle_duration: 0.0, ..input(now) });
        now += STEP;
    }
    walking.greet_morning(now, 0);
    assert_eq!(walking.state(), BehaviorState::Sleep);
    assert!(!walking.movement.has_route(), "the walk is over");

    // Mid-reaction: a wave of its own is not a state rest may start from.
    let mut waving = phone_pet();
    waving.behavior.handle(BehaviorInput::Reaction(CompanionReaction::SmallCelebrate), 0.0);
    assert_eq!(waving.state(), BehaviorState::Celebrate);
    waving.greet_morning(0.1, 0);
    assert_eq!(waving.state(), BehaviorState::Sleep);
}

#[test]
fn a_pet_in_the_hand_is_left_be() {
    let mut pet = phone_pet();
    pet.touch_down(pet.position(), UNLOCK - 1.0);
    assert_eq!(pet.state(), BehaviorState::Caught);
    pet.greet_morning(UNLOCK, 0);
    assert_eq!(pet.state(), BehaviorState::Caught);
    assert!(pet.morning.is_none());
}

#[test]
fn picked_up_while_getting_up_it_does_not_wave_after() {
    let mut pet = phone_pet();
    pet.greet_morning(UNLOCK, 0);
    run(&mut pet, UNLOCK, UNLOCK + 1.2);
    assert_eq!(pet.state(), BehaviorState::Wake);
    let at = UNLOCK + 1.3;
    pet.touch_down(pet.position(), at);
    assert_eq!(pet.state(), BehaviorState::Caught, "only a catch takes a waking pet");
    let moved = pet.position().offset(WorldVector::new(40.0, 0.0));
    pet.pointer_dragged(moved, 40.0, at + 0.1);
    pet.pointer_up(moved, false, at + 0.2);
    let seen = run(&mut pet, at + 0.2, at + 6.0);
    assert!(!states(&seen).contains(&BehaviorState::Greet), "{seen:?}");
    assert!(pet.morning.is_none());
}

#[test]
fn locked_again_before_getting_up_it_wakes_the_ordinary_way_next_time() {
    let mut pet = phone_pet();
    pet.greet_morning(UNLOCK, 0);
    run(&mut pet, UNLOCK, UNLOCK + 0.5);
    pet.set_hidden(true);
    assert!(pet.morning.is_none());
    assert_eq!(pet.state(), BehaviorState::Sleep, "still curled behind the lock");
    pet.set_hidden(false);
    // The next unlock is fresh input, which wakes a sleeper at once.
    let later = UNLOCK + 600.0;
    let seen: Vec<_> = (0..360)
        .map(|i| {
            let now = later + i as f64 * STEP;
            pet.begin_tick(now);
            pet.finish_tick(&TickInput { user_idle_duration: now - later, ..input(now) }).state
        })
        .collect();
    assert_eq!(seen[0], BehaviorState::Wake);
    assert!(seen.contains(&BehaviorState::Stretch));
    assert!(!seen.contains(&BehaviorState::Greet));
}

#[test]
fn without_a_greeting_fresh_input_wakes_a_sleeper_at_once() {
    let mut pet = phone_pet();
    pet.greet_morning(UNLOCK, 0);
    pet.morning = None;
    assert_eq!(tick(&mut pet, UNLOCK).state, BehaviorState::Wake);
}
