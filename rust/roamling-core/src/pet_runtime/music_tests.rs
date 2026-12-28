// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! Nodding along (R38). The shell is played the way the Windows one is: a word
//! about what is playing once a second, and the pet's own ticks in between at
//! the pace it asks for.

use super::*;
use crate::activity::{ActivitySourceType, CompanionEventKind};
use crate::behavior::timing::NOD_BEAT;
use crate::source_state::SourceLevel;
use music::{
    LONGEST_REST_SECONDS, NOD_SECONDS, OVER_SECONDS, SETTLED_SECONDS, SHORTEST_REST_SECONDS,
};

const FAR: WorldPoint = WorldPoint { x: -9_000.0, y: -9_000.0 };
/// A beat of slack for a word that comes once a second, and a tick.
const SLACK: f64 = 1.2;

#[derive(Clone, Copy)]
enum Media {
    Nothing,
    Listening,
    Watching,
}

struct Desk {
    pet: PetRuntime,
    now: f64,
    media: Media,
    said_at: f64,
    pointer: WorldPoint,
    user_idle: f64,
    seen: Vec<(f64, BehaviorState, WorldPoint)>,
}

impl Desk {
    fn new(roams: bool) -> Self {
        let mut pet = PetRuntime::new(WorldPoint::new(900.0, 600.0), RuntimeTuning::default(), 7);
        let frame = WorldRect::new(0.0, 0.0, 1_920.0, 1_032.0);
        pet.set_object_size(WorldSize::new(96.0, 104.0));
        pet.set_displays(vec![DisplaySnapshot {
            id: "one".into(), name: "one".into(), frame, visible_frame: frame, scale: 1.0,
        }]);
        pet.set_flags(roams, true, true);
        let mut desk = Self {
            pet, now: 50.0, media: Media::Nothing, said_at: f64::NEG_INFINITY, pointer: FAR,
            user_idle: 0.0, seen: Vec::new(),
        };
        desk.run(1.0);
        desk
    }

    fn step(&mut self) -> BehaviorState {
        self.now += self.pet.preferred_tick_interval(self.now);
        if self.now - self.said_at >= 1.0 {
            self.said_at = self.now;
            match self.media {
                Media::Nothing => self.pet.note_media(false, false),
                Media::Listening => self.pet.note_media(true, false),
                Media::Watching => self.pet.note_media(true, true),
            }
        }
        let at = self.pet.position();
        let body = WorldRect::new(at.x - 48.0, at.y - 52.0, 96.0, 104.0);
        self.pet.begin_tick(self.now);
        let out = self.pet.finish_tick(&TickInput {
            now: self.now, pointer: self.pointer, primary_button_down: false,
            user_idle_duration: self.user_idle, capture_authorized: false, focus_authorized: false,
            did_query_focus: false, queried_focus: None,
            pointer_is_over_pet: body.contains(self.pointer), affection_held: false,
        });
        self.seen.push((self.now, out.state, out.position));
        out.state
    }

    /// What it passed through, without repeats.
    fn run(&mut self, seconds: f64) -> Vec<BehaviorState> {
        self.seen.clear();
        let end = self.now + seconds;
        while self.now < end {
            self.step();
        }
        let mut states: Vec<_> = self.seen.iter().map(|(_, state, _)| *state).collect();
        states.dedup();
        states
    }

    fn run_until(&mut self, state: BehaviorState, within: f64) -> f64 {
        let start = self.now;
        while self.step() != state {
            assert!(self.now - start < within, "no {state:?} within {within} s");
        }
        self.now - start
    }

    fn say(&mut self, kind: CompanionEventKind) {
        let now = self.now;
        self.pet.handle_activity_event(
            CompanionEvent::new(format!("e{now}"), "claude-code:s", now, kind, 1.0, None), now,
        );
    }
}

#[test]
fn it_nods_for_a_while_and_then_only_now_and_then() {
    let mut desk = Desk::new(false);
    desk.media = Media::Listening;
    let waited = desk.run_until(BehaviorState::Nod, 10.0);
    assert!((SETTLED_SECONDS..SETTLED_SECONDS + SLACK).contains(&waited), "{waited}");
    let lasted = desk.run_until(BehaviorState::Idle, 20.0);
    assert!((lasted - NOD_SECONDS).abs() < 0.05, "{lasted}");

    let mut rests = Vec::new();
    for _ in 0..6 {
        rests.push(desk.run_until(BehaviorState::Nod, LONGEST_REST_SECONDS + SLACK));
        desk.run_until(BehaviorState::Idle, 20.0);
    }
    assert!(rests.iter().all(|rest| *rest > SHORTEST_REST_SECONDS - 0.1), "{rests:?}");
    assert!(rests.iter().any(|rest| (rest - rests[0]).abs() > 5.0), "like clockwork: {rests:?}");
}

#[test]
fn a_chime_and_a_film_get_nothing() {
    let mut desk = Desk::new(false);
    for _ in 0..20 {
        desk.media = Media::Listening;
        assert_eq!(desk.run(3.0), [BehaviorState::Idle]);
        desk.media = Media::Nothing;
        assert_eq!(desk.run(3.0), [BehaviorState::Idle]);
    }
    desk.media = Media::Watching;
    assert_eq!(desk.run(600.0), [BehaviorState::Idle]);
}

/// Whether the music was stopped or its picture was brought up, the head comes
/// up again before it stops.
#[test]
fn it_stops_with_the_music_but_not_halfway_down() {
    for quiet in [Media::Nothing, Media::Watching] {
        let mut desk = Desk::new(false);
        desk.media = Media::Listening;
        desk.run_until(BehaviorState::Nod, 10.0);
        let started = desk.now;
        desk.run(3.0);
        desk.media = quiet;
        let after = desk.run_until(BehaviorState::Idle, 3.5);
        assert!(after < 1.0 + NOD_BEAT + 0.1, "{after}");
        let beats = (desk.now - started) / NOD_BEAT;
        assert!(beats - beats.floor() < 0.1, "stopped at {beats} beats");
    }
}

#[test]
fn the_next_song_is_not_a_new_beginning_but_the_next_evening_is() {
    let mut desk = Desk::new(false);
    desk.media = Media::Listening;
    desk.run_until(BehaviorState::Nod, 10.0);
    desk.run_until(BehaviorState::Idle, 20.0);
    // The gap between two songs, and a pause to answer somebody.
    for gap in [2.0, 30.0] {
        desk.media = Media::Nothing;
        desk.run(gap);
        desk.media = Media::Listening;
        assert_eq!(desk.run(60.0), [BehaviorState::Idle]);
    }
    desk.media = Media::Nothing;
    desk.run(OVER_SECONDS + SLACK);
    desk.media = Media::Listening;
    desk.run_until(BehaviorState::Nod, SETTLED_SECONDS + SLACK);
}

#[test]
fn an_agent_has_it_at_once_and_for_as_long_as_it_works() {
    for (kind, state) in [
        (CompanionEventKind::ActivityStarted, BehaviorState::Spark),
        (CompanionEventKind::AttentionRequired, BehaviorState::WaitingForUser),
        (CompanionEventKind::Setback, BehaviorState::Sad),
    ] {
        let mut desk = Desk::new(false);
        desk.media = Media::Listening;
        desk.run_until(BehaviorState::Nod, 10.0);
        desk.run(1.0);
        desk.say(kind);
        assert_eq!(desk.pet.state(), state, "{kind:?}");
        assert!(!desk.run(8.0).contains(&BehaviorState::Nod), "{kind:?}");
    }
    let mut desk = Desk::new(false);
    desk.say(CompanionEventKind::ActivityStarted);
    desk.media = Media::Listening;
    for _ in 0..20 {
        desk.say(CompanionEventKind::HighIntensity);
        assert!(!desk.run(10.0).contains(&BehaviorState::Nod));
    }
}

/// Beside a working app the pet sits still, and that is what is wanted of it.
#[test]
fn it_sits_still_beside_a_working_app() {
    let mut desk = Desk::new(false);
    desk.media = Media::Listening;
    desk.run_until(BehaviorState::Nod, 10.0);
    for _ in 0..700 {
        let now = desk.now;
        desk.pet.declare_state(StateDeclaration {
            source_id: "app:word".into(), level: SourceLevel::Beside, milestone: None, hint: None,
            source_type: ActivitySourceType::System, focused: true,
        }, now);
        desk.run(0.5);
        assert!(!desk.seen.iter().skip(1).any(|(_, state, _)| *state == BehaviorState::Nod));
    }
}

/// It keeps its place while it nods and takes its walks in between.
#[test]
fn a_roaming_pet_stands_still_for_it_and_walks_on_after() {
    let mut desk = Desk::new(true);
    desk.media = Media::Listening;
    let states = desk.run(1_200.0);
    assert!(states.contains(&BehaviorState::Wander));
    let mut nods = 0;
    for pair in desk.seen.windows(2) {
        let (before, after) = (pair[0], pair[1]);
        nods += usize::from(before.1 != BehaviorState::Nod && after.1 == BehaviorState::Nod);
        if before.1 == BehaviorState::Nod {
            assert_eq!(before.2, after.2, "nodding along the screen");
            assert!(matches!(after.1, BehaviorState::Nod | BehaviorState::Idle), "{:?}", after.1);
        }
    }
    assert!((4..=7).contains(&nods), "{nods} in twenty minutes");
}

#[test]
fn a_cursor_going_by_is_let_go_by_but_a_near_one_and_a_hand_are_not() {
    let nodding = || {
        let mut desk = Desk::new(false);
        desk.media = Media::Listening;
        desk.run_until(BehaviorState::Nod, 10.0);
        desk
    };
    let tuning = RuntimeTuning::default().pointer_configuration();

    let mut desk = nodding();
    let at = desk.pet.position();
    let watching = (tuning.awareness_distance + tuning.slow_evade_distance) / 2.0;
    desk.pointer = WorldPoint::new(at.x + watching, at.y);
    assert_eq!(desk.run(2.0), [BehaviorState::Nod]);

    let mut desk = nodding();
    desk.pointer = WorldPoint::new(at.x + tuning.slow_evade_distance * 0.7, at.y);
    assert!(desk.run(1.0).contains(&BehaviorState::EvadePointer));
    desk.pointer = FAR;
    assert!(!desk.run(60.0).contains(&BehaviorState::Nod), "picked up where it left off");

    let mut desk = nodding();
    desk.pet.pointer_down(at, desk.now);
    assert_eq!(desk.pet.state(), BehaviorState::Caught);
}

#[test]
fn it_neither_wakes_for_it_nor_stays_up_for_it() {
    // Nobody has touched anything for an hour.
    let mut desk = Desk::new(false);
    desk.user_idle = 3_600.0;
    desk.run(30.0);
    assert_eq!(desk.pet.state(), BehaviorState::Sleep);
    desk.media = Media::Listening;
    assert_eq!(desk.run(900.0), [BehaviorState::Sleep]);

    let mut desk = Desk::new(false);
    desk.media = Media::Listening;
    desk.run_until(BehaviorState::Nod, 10.0);
    desk.user_idle = 3_600.0;
    let states = desk.run(30.0);
    assert_eq!(states[0], BehaviorState::Nod);
    assert_eq!(*states.last().unwrap(), BehaviorState::Sleep, "{states:?}");
}

#[test]
fn a_hidden_pet_saves_it_for_when_it_is_seen() {
    let mut desk = Desk::new(false);
    desk.pet.set_hidden(true);
    desk.media = Media::Listening;
    assert_eq!(desk.run(60.0), [BehaviorState::Idle]);
    desk.pet.set_hidden(false);
    desk.run_until(BehaviorState::Nod, 1.0);
    desk.pet.set_hidden(true);
    desk.run_until(BehaviorState::Idle, 0.5);
}

/// Standing on the user's work, it gets off whatever it was doing.
#[test]
fn nodding_does_not_hold_it_on_the_users_work() {
    let mut behavior = BehaviorController::default();
    assert!(behavior.handle(BehaviorInput::BeginNod, 1.0).changed);
    assert_eq!(behavior.handle(BehaviorInput::BeginWander, 2.0).to, BehaviorState::Wander);
    // And it is not something a walk is dropped for.
    assert!(!behavior.handle(BehaviorInput::BeginNod, 3.0).changed);
}
