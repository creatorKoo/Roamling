// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! Thrown (R37). The hand is played the way the shells play it: a move for
//! every few milliseconds of mouse, and the pet's own ticks in between.

use super::*;
use crate::activity::CompanionEventKind;
use crate::behavior::timing;

const BODY: WorldSize = WorldSize { width: 96.0, height: 104.0 };
const TICK: f64 = 1.0 / 60.0;

fn display(id: &str, x: f64, y: f64, width: f64, height: f64) -> DisplaySnapshot {
    DisplaySnapshot {
        id: id.into(), name: id.into(),
        frame: WorldRect::new(x, y, width, height),
        visible_frame: WorldRect::new(x, y, width, height - 48.0),
        scale: 1.0,
    }
}

fn one() -> Vec<DisplaySnapshot> {
    vec![display("one", 0.0, 0.0, 1_920.0, 1_080.0)]
}

/// The short side of `one`, and its floor for a pet of this size.
const UNIT: f64 = 1_032.0;
const FLOOR: f64 = 1_032.0 - 52.0;

struct Desk {
    pet: PetRuntime,
    pointer: WorldPoint,
    now: f64,
    tick: f64,
}

impl Desk {
    fn new(displays: Vec<DisplaySnapshot>, at: WorldPoint) -> Self {
        let mut pet = PetRuntime::new(at, RuntimeTuning::default(), 7);
        pet.set_object_size(BODY);
        pet.set_displays(displays);
        // Standing still between strolls, so that what moves it is the throw.
        pet.set_flags(false, true, true);
        let mut desk =
            Self { pet, pointer: WorldPoint::new(-9_000.0, -9_000.0), now: 50.0, tick: TICK };
        desk.run(1.0);
        desk
    }

    fn step(&mut self, is_down: bool) -> TickOutput {
        self.now += self.tick;
        let body = WorldRect::new(
            self.pet.position().x - 48.0, self.pet.position().y - 52.0, BODY.width, BODY.height,
        );
        self.pet.begin_tick(self.now);
        self.pet.finish_tick(&TickInput {
            now: self.now, pointer: self.pointer,
            primary_button_down: is_down, user_idle_duration: 0.0,
            capture_authorized: false, focus_authorized: false,
            did_query_focus: false, queried_focus: None,
            pointer_is_over_pet: body.contains(self.pointer), affection_held: false,
        })
    }

    fn run(&mut self, seconds: f64) -> Vec<TickOutput> {
        let ticks = (seconds / self.tick).round() as usize;
        (0..ticks).map(|_| self.step(false)).collect()
    }

    fn grab(&mut self) {
        self.pointer = self.pet.position();
        self.pet.pointer_down(self.pointer, self.now);
        assert_eq!(self.pet.state(), BehaviorState::Caught);
    }

    /// The hand goes on at `velocity` for `seconds`, moving every 8 ms.
    fn swing(&mut self, velocity: WorldVector, seconds: f64) {
        let start = self.pointer;
        for _ in 0..(seconds / 0.008).round() as usize {
            self.now += 0.008;
            self.pointer = self.pointer.offset(velocity.scaled(0.008));
            self.pet.pointer_dragged(self.pointer, self.pointer.distance(start) + 5.0, self.now);
        }
    }

    fn let_go(&mut self) -> InteractionOutput {
        self.pet.pointer_up(self.pointer, true, self.now)
    }

    fn throw(&mut self, velocity: WorldVector) {
        self.grab();
        self.swing(velocity, 0.12);
        let out = self.let_go();
        assert_eq!(self.pet.state(), BehaviorState::Thrown, "{velocity:?}");
        assert_eq!(out.reschedule_after, Some(1.0 / 60.0));
        assert!(!out.persist_position, "where it was let go is not where it ends");
        // The hand is gone from the screen, unless a test puts it back.
        self.pointer = WorldPoint::new(-9_000.0, -9_000.0);
    }

    fn say(&mut self, kind: CompanionEventKind) {
        let now = self.now;
        self.pet.handle_activity_event(
            CompanionEvent::new(format!("e{now}"), "claude-code:s", now, kind, 1.0, None), now,
        );
    }
}

fn states(seen: &[TickOutput]) -> Vec<BehaviorState> {
    let mut states: Vec<_> = seen.iter().map(|out| out.state).collect();
    states.dedup();
    states
}

/// All of the body is on some display, shared between two of them or not.
fn is_shown(displays: &[DisplaySnapshot], at: WorldPoint) -> bool {
    [(-47.9, -51.9), (47.9, -51.9), (-47.9, 51.9), (47.9, 51.9), (0.0, 0.0)].iter().all(|(x, y)| {
        displays.iter().any(|display| {
            display.visible_frame.contains(WorldPoint::new(at.x + x, at.y + y))
        })
    })
}

#[test]
fn a_flick_is_a_throw_and_a_drag_is_not() {
    let middle = WorldPoint::new(960.0, 500.0);
    // Let go while still moving, but no faster than things are moved about.
    let mut desk = Desk::new(one(), middle);
    desk.grab();
    desk.swing(WorldVector::new(-0.6 * UNIT, 0.0), 0.4);
    let out = desk.let_go();
    assert!(out.persist_position);
    assert_eq!(desk.pet.state(), BehaviorState::Dropped);

    // Rushed across the screen, and stopped there before letting go.
    let mut desk = Desk::new(one(), middle);
    desk.grab();
    desk.swing(WorldVector::new(3.0 * UNIT, 0.0), 0.2);
    let there = desk.pet.position();
    desk.now += 0.15;
    desk.let_go();
    assert_eq!(desk.pet.state(), BehaviorState::Dropped);
    assert_eq!(desk.pet.position(), there);

    // A click is not a swing, however the pointer got there.
    let mut desk = Desk::new(one(), middle);
    desk.grab();
    desk.pet.pointer_up(desk.pointer, false, desk.now + 0.05);
    assert_eq!(desk.pet.state(), BehaviorState::Dragged);

    let mut desk = Desk::new(one(), middle);
    desk.throw(WorldVector::new(1.2 * UNIT, 0.0));
}

#[test]
fn it_falls_in_an_arc_bounces_and_sits_there_dizzy() {
    let mut desk = Desk::new(one(), WorldPoint::new(300.0, 500.0));
    desk.throw(WorldVector::new(1.0 * UNIT, -1.0 * UNIT));
    let from = desk.pet.position();
    let seen = desk.run(9.0);
    assert_eq!(states(&seen), [BehaviorState::Thrown, BehaviorState::Dizzy, BehaviorState::Idle]);

    let flight: Vec<_> = seen.iter().take_while(|out| out.state == BehaviorState::Thrown).collect();
    let seconds = flight.len() as f64 * TICK;
    assert!((1.0..4.0).contains(&seconds), "flew for {seconds}");
    let top = flight.iter().map(|out| out.position.y).fold(f64::MAX, f64::min);
    assert!(top < from.y - 150.0, "went up before it came down: {top}");
    // Touches the floor, leaves it, and leaves it less far the next time.
    let heights: Vec<f64> = flight.iter().map(|out| FLOOR - out.position.y).collect();
    let peaks: Vec<f64> = heights
        .windows(3)
        .filter(|near| near[1] > near[0] && near[1] >= near[2] && near[1] > 4.0)
        .map(|near| near[1])
        .collect();
    assert!(peaks.len() >= 2 && peaks.windows(2).all(|two| two[1] < two[0]), "{peaks:?}");
    assert_eq!(flight[0].capability, PetCapability::Thrown);

    let dizzy: Vec<_> = seen.iter().filter(|out| out.state == BehaviorState::Dizzy).collect();
    assert!((dizzy.len() as f64 * TICK - timing::DIZZY).abs() < 0.05);
    assert!(dizzy.iter().all(|out| out.position == dizzy[0].position));
    assert!((dizzy[0].position.y - FLOOR).abs() < 0.001, "on the floor");
    assert_eq!(dizzy[0].capability, PetCapability::Dizzy);
    // Written down once, where it came to rest.
    assert_eq!(seen.iter().filter(|out| out.persist_position).count(), 1);
}

#[test]
fn it_turns_as_fast_as_it_flies() {
    let mut desk = Desk::new(one(), WorldPoint::new(960.0, 300.0));
    desk.throw(WorldVector::new(2.5 * UNIT, 0.0));
    let seen = desk.run(9.0);
    let flight: Vec<_> = seen.iter().take_while(|out| out.state == BehaviorState::Thrown).collect();
    let (first, last) = (flight[0].locomotion_rate, flight[flight.len() - 1].locomotion_rate);
    assert!(first > 1.2 && last < 0.5, "{first} then {last}");
    // The way it goes, and the other way once it has come off the wall.
    let mut turns: Vec<_> = flight.iter().map(|out| out.capability).collect();
    turns.dedup();
    assert_eq!(turns[..2], [PetCapability::Thrown, PetCapability::ThrownLeft]);
    assert_eq!(desk.pet.movement.velocity(), WorldVector::ZERO);
}

#[test]
fn it_never_leaves_the_screen_and_always_comes_to_rest_on_the_floor() {
    for speed in [1.1, 2.0, 3.0, 12.0] {
        for direction in 0..16 {
            for at in [(60.0, 60.0), (960.0, 500.0), (1_860.0, 970.0)] {
                let mut desk = Desk::new(one(), WorldPoint::new(at.0, at.1));
                let angle = f64::from(direction) * std::f64::consts::PI / 8.0;
                desk.throw(WorldVector::new(angle.cos(), angle.sin()).scaled(speed * UNIT));
                let case = format!("{speed} at {direction} from {at:?}");
                let seen = desk.run(9.0);
                assert!(seen.iter().all(|out| is_shown(&one(), out.position)), "{case}");
                assert_eq!(desk.pet.state(), BehaviorState::Idle, "{case}");
                assert!((desk.pet.position().y - FLOOR).abs() < 0.001, "{case}");
                let flew = seen.iter().filter(|out| out.state == BehaviorState::Thrown).count();
                assert!((flew as f64) * TICK < 4.5, "{case}: flew {flew} ticks");
            }
        }
    }
}

/// The tick comes at the shell's pace, and a busy PC's is not even.
#[test]
fn a_slower_tick_flies_the_same_way() {
    let landed = |tick: f64| {
        let mut desk = Desk::new(one(), WorldPoint::new(300.0, 500.0));
        desk.tick = tick;
        desk.throw(WorldVector::new(1.0 * UNIT, -1.0 * UNIT));
        desk.run(9.0);
        desk.pet.position().x
    };
    let (smooth, slow) = (landed(1.0 / 60.0), landed(1.0 / 20.0));
    assert!((smooth - slow).abs() < 0.03 * UNIT, "{smooth} and {slow}");
}

#[test]
fn it_flies_on_over_a_seam_and_bounces_where_nothing_joins() {
    // The second one is lower and shorter, with floors of its own.
    let desk_of_two = vec![
        display("left", 0.0, 0.0, 1_920.0, 1_080.0),
        display("right", 1_920.0, 200.0, 1_280.0, 1_000.0),
    ];
    let mut crossed = 0;
    let mut rolled_off = 0;
    for speed in [1.1, 1.5, 2.0, 3.0] {
        for direction in 0..16 {
            for at in [(1_000.0, 400.0), (1_800.0, 900.0), (2_100.0, 600.0)] {
                let mut desk = Desk::new(desk_of_two.clone(), WorldPoint::new(at.0, at.1));
                let angle = f64::from(direction) * std::f64::consts::PI / 8.0;
                desk.throw(WorldVector::new(angle.cos(), angle.sin()).scaled(speed * UNIT));
                let case = format!("{speed} at {direction} from {at:?}");
                let seen = desk.run(9.0);
                let stray = seen.iter().find(|out| !is_shown(&desk_of_two, out.position));
                assert!(stray.is_none(), "{case}: {:?}", stray.map(|out| out.position));
                // No jump of its own at the end, on to one display or the other.
                let jump = seen
                    .windows(2)
                    .map(|two| two[0].position.distance(two[1].position))
                    .fold(0.0, f64::max);
                assert!(jump < 4.0 * UNIT * TICK, "{case}: jumped {jump}");
                let end = desk.pet.position();
                let floor = if end.x < 1_920.0 { FLOOR } else { 1_152.0 - 52.0 };
                assert!((end.y - floor).abs() < 0.001, "{case}: stopped at {end:?}");
                assert!((end.x - 1_920.0).abs() >= 47.9, "{case}: astride at {end:?}");
                crossed += usize::from((end.x < 1_920.0) != (at.0 < 1_920.0));
                rolled_off += usize::from(seen.windows(2).any(|two| {
                    (two[0].position.y - FLOOR).abs() < 0.001 && two[1].position.y > FLOOR + 0.1
                }));
            }
        }
    }
    assert!(crossed > 10, "only {crossed} went over");
    assert!(rolled_off > 0, "none came off the higher floor");
}

#[test]
fn it_can_be_caught_in_the_air_and_while_it_reels() {
    let mut desk = Desk::new(one(), WorldPoint::new(300.0, 500.0));
    desk.throw(WorldVector::new(1.0 * UNIT, -1.0 * UNIT));
    desk.run(0.3);
    desk.pointer = desk.pet.position();
    assert!(desk.step(false).interaction_enabled, "the shell lets the press through");
    desk.grab();
    let held = desk.pet.position();
    for _ in 0..30 {
        desk.step(true);
    }
    assert_eq!(desk.pet.position(), held, "it does not fly on in the hand");
    desk.now += 0.2;
    desk.let_go();
    assert_eq!(desk.pet.state(), BehaviorState::Dropped);

    desk.run(3.0);
    desk.throw(WorldVector::new(-1.0 * UNIT, -1.0 * UNIT));
    while desk.pet.state() == BehaviorState::Thrown {
        desk.step(false);
    }
    assert_eq!(desk.pet.state(), BehaviorState::Dizzy);
    // Which a second throw does.
    desk.throw(WorldVector::new(0.0, -2.0 * UNIT));
}

/// The cursor is where the pet was let go, and the pet may fall back on it.
#[test]
fn the_cursor_is_nothing_to_it_until_it_is_up_again() {
    let mut desk = Desk::new(one(), WorldPoint::new(960.0, 700.0));
    desk.throw(WorldVector::new(0.0, -1.5 * UNIT));
    let mut seen = Vec::new();
    while desk.pet.state() != BehaviorState::Idle && seen.len() < 900 {
        desk.pointer = desk.pet.position().offset(WorldVector::new(30.0, 0.0));
        seen.push(desk.step(false));
    }
    assert_eq!(
        states(&seen)[..2], [BehaviorState::Thrown, BehaviorState::Dizzy], "{:?}", states(&seen),
    );
}

#[test]
fn what_an_agent_says_meanwhile_is_answered_afterwards() {
    let mut desk = Desk::new(one(), WorldPoint::new(960.0, 500.0));
    desk.throw(WorldVector::new(1.2 * UNIT, 0.0));
    desk.run(0.2);
    desk.say(CompanionEventKind::ActivityStarted);
    let seen = states(&desk.run(9.0));
    assert_eq!(seen[..3], [BehaviorState::Thrown, BehaviorState::Dizzy, BehaviorState::Spark]);
}

#[test]
fn a_display_unplugged_or_a_pet_hidden_mid_flight_ends_well() {
    let two = vec![
        display("left", 0.0, 0.0, 1_920.0, 1_080.0),
        display("right", 1_920.0, 0.0, 1_920.0, 1_080.0),
    ];
    let mut desk = Desk::new(two, WorldPoint::new(2_500.0, 500.0));
    desk.throw(WorldVector::new(1.2 * UNIT, -0.5 * UNIT));
    desk.run(0.2);
    let carried = desk.pet.position();
    desk.pet.handle_display_change(one(), carried, desk.now);
    assert_eq!(desk.pet.state(), BehaviorState::Dizzy);
    assert!(is_shown(&one(), desk.pet.position()));
    desk.run(3.0);
    assert_eq!(desk.pet.state(), BehaviorState::Idle);

    let mut desk = Desk::new(one(), WorldPoint::new(960.0, 500.0));
    desk.throw(WorldVector::new(1.2 * UNIT, 0.0));
    desk.pet.set_hidden(true);
    desk.run(9.0);
    desk.pet.set_hidden(false);
    assert_eq!(desk.pet.state(), BehaviorState::Idle);
    assert!(is_shown(&one(), desk.pet.position()));
}

/// On a phone it is the finger that is lost sight of first: the tick finds the
/// button up before the shell has said so.
#[test]
fn a_release_the_tick_sees_first_is_a_throw_all_the_same() {
    let mut desk = Desk::new(vec![display("phone", 0.0, 0.0, 400.0, 800.0)], WorldPoint::new(200.0, 400.0));
    desk.grab();
    desk.swing(WorldVector::new(300.0, -900.0), 0.12);
    desk.step(false);
    assert_eq!(desk.pet.state(), BehaviorState::Thrown);
    let out = desk.pet.pointer_up(desk.pointer, true, desk.now);
    assert!(!out.render && desk.pet.state() == BehaviorState::Thrown, "said twice is once");
}
