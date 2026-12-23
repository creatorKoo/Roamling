// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! What the pet says when something ends -- a finished turn, a failed one, a
//! goodbye -- against the work app that is waiting in front to take the seat
//! the same instant (B13).

use super::*;
use crate::activity::{ActivitySourceType, CompanionEventKind};
use crate::behavior::timing::{FULL_CELEBRATE, SAD};
use crate::source_state::{Milestone, SourceLevel, StateDeclaration};
use crate::world::FocusSnapshot;

const STEP: f64 = 1.0 / 30.0;
const EDITOR: &str = "app:editor";
const SLIDES: &str = "app:slides";

fn seat(x: f64) -> LocationHint {
    LocationHint::new(Some(WorldRect::new(x, 200.0, 400.0, 400.0)), 0.8)
}

fn declare(pet: &mut PetRuntime, app: &str, level: SourceLevel, milestone: Option<Milestone>, hint: bool, now: f64) {
    pet.declare_state(
        StateDeclaration {
            source_id: app.into(),
            source_type: ActivitySourceType::System,
            level,
            focused: level != SourceLevel::Away,
            hint: hint.then(|| seat(100.0)),
            milestone,
        },
        now,
    );
}

fn event(pet: &mut PetRuntime, kind: CompanionEventKind, now: f64) {
    pet.handle_activity_event(
        CompanionEvent::new(format!("e{now}"), "claude-code:s", now, kind, 1.0, Some(seat(700.0))),
        now,
    );
}

fn desk_pet() -> PetRuntime {
    let mut pet = PetRuntime::new(WorldPoint::new(600.0, 400.0), RuntimeTuning::default(), 7);
    let frame = WorldRect::new(0.0, 0.0, 1280.0, 800.0);
    pet.set_displays(vec![DisplaySnapshot {
        id: "main".into(), name: "main".into(), frame, visible_frame: frame, scale: 1.0,
    }]);
    pet.set_flags(false, true, true);
    pet.set_celebrate_track("celebrate", FULL_CELEBRATE);
    pet.set_greet_track("greeting", FULL_CELEBRATE);
    pet
}

/// Ticks from `from` to `until`, declaring `app` twice a second as the shell
/// does, and answers with the state worn at each tick.
fn run(pet: &mut PetRuntime, app: Option<(&str, SourceLevel, bool)>, from: f64, until: f64) -> Vec<(f64, BehaviorState)> {
    let mut seen = Vec::new();
    for i in 0.. {
        let now = from + f64::from(i) * STEP;
        if now > until {
            break;
        }
        if let Some((app, level, hint)) = app {
            if i % 15 == 0 {
                declare(pet, app, level, None, hint, now);
            }
        }
        pet.begin_tick(now);
        let state = pet.finish_tick(&TickInput {
            now, pointer: WorldPoint::new(-1000.0, -1000.0),
            primary_button_down: false, user_idle_duration: 0.0,
            capture_authorized: false, focus_authorized: false,
            did_query_focus: false, queried_focus: None,
            pointer_is_over_pet: false, affection_held: false,
        }).state;
        seen.push((now, state));
    }
    seen
}

fn seconds(seen: &[(f64, BehaviorState)], state: BehaviorState) -> f64 {
    seen.iter().filter(|(_, worn)| *worn == state).count() as f64 * STEP
}

/// An agent working while the user types in the editor in front.
fn agent_beside_typing(hint: bool) -> PetRuntime {
    let mut pet = desk_pet();
    event(&mut pet, CompanionEventKind::HighIntensity, 100.0);
    declare(&mut pet, EDITOR, SourceLevel::Beside, None, hint, 100.1);
    declare(&mut pet, EDITOR, SourceLevel::Active, Some(Milestone::SittingStarted), hint, 100.2);
    run(&mut pet, Some((EDITOR, SourceLevel::Active, hint)), 100.3, 112.0);
    assert_eq!(pet.state(), BehaviorState::Work);
    pet
}

/// The user's call, 2026-12-23: a denied or interrupted approval sends no hook,
/// so an ask nobody answers is let go after five minutes rather than held
/// until the next event, which may never come.
#[test]
fn an_approval_nobody_answers_is_let_go_after_five_minutes() {
    let mut pet = desk_pet();
    event(&mut pet, CompanionEventKind::AttentionRequired, 10.0);
    let seen = run(&mut pet, None, 10.0, 330.0);
    let asking: Vec<f64> = seen.iter().filter(|s| s.1 == BehaviorState::WaitingForUser).map(|s| s.0).collect();
    let (first, last) = (asking[0], asking[asking.len() - 1]);
    assert!(first < 30.0, "it did not start asking until {first}");
    assert!((309.0..310.5).contains(&last), "it stopped asking at {last}");
    let held = seen.iter().filter(|s| s.0 >= first && s.0 <= last);
    assert!(held.clone().all(|s| s.1 == BehaviorState::WaitingForUser), "it stopped asking part way");
}

#[test]
fn a_finished_turn_is_celebrated_in_full_before_the_work_app_gets_the_pet() {
    for (kind, worn, length) in [
        (CompanionEventKind::Achievement, BehaviorState::Celebrate, FULL_CELEBRATE),
        (CompanionEventKind::Negative, BehaviorState::Sad, SAD),
    ] {
        for hint in [true, false] {
            let mut pet = agent_beside_typing(hint);
            event(&mut pet, kind, 112.0);
            assert_eq!(pet.state(), worn);
            let seen = run(&mut pet, Some((EDITOR, SourceLevel::Active, hint)), 112.0, 118.0);
            let shown = seconds(&seen, worn);
            assert!((shown - length).abs() <= 2.0 * STEP, "{kind:?} hint {hint}: {worn:?} for {shown:.2} s");
            // And then the hop it owed the first keystroke, and the work.
            assert!(seconds(&seen, BehaviorState::Spark) > 0.7, "hint {hint}: the hop was lost, {seen:?}");
            assert_eq!(pet.state(), BehaviorState::Work, "hint {hint}: never took the seat");
        }
    }
}

#[test]
fn a_goodbye_is_waved_in_full_when_another_work_app_comes_straight_to_the_front() {
    for hint in [true, false] {
        let mut pet = desk_pet();
        declare(&mut pet, EDITOR, SourceLevel::Active, Some(Milestone::SittingStarted), hint, 100.0);
        run(&mut pet, Some((EDITOR, SourceLevel::Active, hint)), 100.0, 112.0);
        // One sample, two declarations: `FocusActivity::observe`.
        declare(&mut pet, EDITOR, SourceLevel::Away, Some(Milestone::SittingEnded), hint, 112.0);
        declare(&mut pet, SLIDES, SourceLevel::Beside, None, hint, 112.0);
        let seen = run(&mut pet, Some((SLIDES, SourceLevel::Beside, hint)), 112.0, 116.0);
        let shown = seconds(&seen, BehaviorState::Greet);
        assert!((shown - FULL_CELEBRATE).abs() <= 2.0 * STEP, "hint {hint}: waved for {shown:.2} s");
        assert_eq!(pet.activity.active_source_id(), Some(SLIDES), "hint {hint}");
    }
}

/// Leaving the editor while the pet is still cheering: the sitting ended beside
/// an agent, and a goodbye right behind the cheer is the late one the user saw
/// and turned down.
#[test]
fn a_sitting_that_ends_during_the_cheer_is_not_waved_after_it() {
    let mut pet = agent_beside_typing(false);
    event(&mut pet, CompanionEventKind::Achievement, 112.0);
    run(&mut pet, None, 112.0, 112.3);
    declare(&mut pet, EDITOR, SourceLevel::Away, Some(Milestone::SittingEnded), false, 112.4);
    let seen = run(&mut pet, None, 112.4, 118.0);
    assert!(seconds(&seen, BehaviorState::Celebrate) > 0.7, "{seen:?}");
    assert_eq!(seconds(&seen, BehaviorState::Greet), 0.0, "{seen:?}");
    assert_eq!(pet.activity.active_source_id(), None);
}

/// Only the desk waits. The user starting the next turn is newer than the
/// cheer for the last one.
#[test]
fn the_next_turn_does_not_wait_for_the_cheer() {
    let mut pet = agent_beside_typing(false);
    event(&mut pet, CompanionEventKind::Achievement, 112.0);
    run(&mut pet, Some((EDITOR, SourceLevel::Active, false)), 112.0, 112.3);
    assert_eq!(pet.state(), BehaviorState::Celebrate);
    event(&mut pet, CompanionEventKind::ActivityStarted, 112.4);
    let seen = run(&mut pet, Some((EDITOR, SourceLevel::Active, false)), 112.4, 112.6);
    assert_eq!(seconds(&seen, BehaviorState::Celebrate), 0.0, "the next turn does not wait: {seen:?}");
    assert_eq!(pet.activity.active_source_id(), Some("claude-code:s"));
}

/// A tool that fails while the pet is still on its way over. It stops, slumps
/// for as long as the slump lasts, and then walks the rest. Two things used to
/// cut it: what the walk was going to end with, one tick later, and behind that
/// the seat review, which sends a pet standing short of the window on again.
#[test]
fn a_tool_that_fails_during_the_walk_over_is_slumped_at_before_walking_on() {
    for (kind, app) in [
        (CompanionEventKind::ActivityStarted, None),
        (CompanionEventKind::Inspecting, None),
        (CompanionEventKind::HighIntensity, None),
        (CompanionEventKind::AttentionRequired, None),
        (CompanionEventKind::HighIntensity, Some((EDITOR, SourceLevel::Active, true))),
    ] {
        let mut pet = walking_over(kind, app);
        let stopped_at = pet.position();
        event(&mut pet, CompanionEventKind::Setback, 101.0);
        let seen = run(&mut pet, app, 101.0, 101.0 + SAD - STEP);
        assert!(seen.iter().all(|(_, worn)| *worn == BehaviorState::Sad), "{kind:?} app {}: {seen:?}", app.is_some());
        assert!(pet.position().distance(stopped_at) < 10.0, "{kind:?}: slid while slumping");

        let seen = run(&mut pet, app, 101.0 + SAD, 110.0);
        assert!(seconds(&seen, BehaviorState::Sad) <= 2.0 * STEP, "{kind:?}: slumped twice");
        assert!(seconds(&seen, BehaviorState::TravelToInterest) > 1.0, "{kind:?}: never walked on");
        for owed in [BehaviorState::Spark, BehaviorState::Work, BehaviorState::WaitingForUser] {
            assert_eq!(seconds(&seen, owed), 0.0, "{kind:?}: {owed:?} came late");
        }
        assert!(pet.placement.is_seated() && pet.position().x > 550.0, "{kind:?}: not beside the window");
        assert_eq!(pet.activity.active_source_id(), Some("claude-code:s"), "{kind:?}: let go of the agent");
    }
}

/// Stopped on the line being typed, it leaves at the next review as it always
/// has: a slump is a moment, standing on the user's work is a condition.
#[test]
fn a_slump_on_the_users_caret_gives_way() {
    let mut pet = walking_over(CompanionEventKind::HighIntensity, None);
    let stopped_at = pet.position();
    let screen = WorldRect::new(0.0, 0.0, 1280.0, 800.0);
    let caret = WorldRect::new(stopped_at.x, stopped_at.y, 2.0, 18.0);
    event(&mut pet, CompanionEventKind::Setback, 101.0);
    let mut slumped = 0.0;
    for i in 0..60 {
        let now = 101.0 + f64::from(i) * STEP;
        pet.begin_tick(now);
        let state = pet.finish_tick(&TickInput {
            now, pointer: WorldPoint::new(-1000.0, -1000.0),
            primary_button_down: false, user_idle_duration: 0.0,
            capture_authorized: false, focus_authorized: true, did_query_focus: true,
            queried_focus: Some(FocusSnapshot::new(Some(screen), None, Some(caret), 0.9)),
            pointer_is_over_pet: false, affection_held: false,
        }).state;
        if state == BehaviorState::Sad {
            slumped += STEP;
        }
    }
    assert!(slumped < 0.6, "stood on the caret slumping for {slumped:.2} s");
    assert!(pet.position().distance(stopped_at) > 60.0, "still on the caret");
}

/// Part of the way to the agent's window, with what `kind` asked for still owed.
fn walking_over(kind: CompanionEventKind, app: Option<(&str, SourceLevel, bool)>) -> PetRuntime {
    let mut pet = desk_pet();
    pet.movement.teleport(WorldPoint::new(100.0, 400.0), true);
    event(&mut pet, kind, 100.0);
    run(&mut pet, app, 100.0, 100.97);
    assert_eq!(pet.state(), BehaviorState::TravelToInterest, "{kind:?}: not walking");
    pet
}
