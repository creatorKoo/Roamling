// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! A video on the screen (R35, R36), with the shell's half of the bargain
//! played here: it looks when the core asks, no sooner than the interval it
//! was given, and says what was moving -- the pet itself included, which
//! breathes while it stands. Once a second it says whether anything plays.

use super::*;
use crate::activity::CompanionEventKind;

const SCREEN: WorldRect = WorldRect {
    origin: WorldPoint { x: 0.0, y: 0.0 },
    size: WorldSize { width: 1_707.0, height: 1_067.0 },
};
const BODY: WorldSize = WorldSize { width: 96.0, height: 104.0 };
const COLUMNS: usize = 64;
const ROWS: usize = 40;

const UPRIGHT: WorldRect = WorldRect {
    origin: WorldPoint { x: 553.0, y: 0.0 },
    size: WorldSize { width: 600.0, height: 1_067.0 },
};

#[derive(Debug, Clone, Copy, PartialEq)]
enum Showing {
    /// A desktop with nothing on it.
    Desktop,
    /// The whole screen, playing.
    Film,
    /// The same, not being redrawn.
    PausedFilm,
    /// The same film in a window with the display to itself.
    Cinema,
    /// The card between two episodes: a picture anyone may see.
    Card,
    /// In a window, with the browser's bar above it.
    Window(WorldRect),
    /// An ordinary video on the whole screen: a dim scene with a face in it,
    /// so most of the picture is as empty as a wall.
    Tube,
    PausedTube,
    /// The same in a window.
    TubeWindow(WorldRect),
    /// A player that is only maximised: the taskbar is all it leaves.
    Player,
    /// Held upright, on the whole screen, with black on both sides.
    Upright,
    /// A maximised window an agent is writing in, with a song playing
    /// somewhere: the display is kept on and most of it keeps being drawn.
    Streaming,
}

fn look(showing: Showing) -> (LuminanceField, ScreenMotion) {
    let cell = WorldSize::new(SCREEN.size.width / COLUMNS as f64, SCREEN.size.height / ROWS as f64);
    let samples = (0..COLUMNS * ROWS)
        .map(|index| {
            let (column, row) = (index % COLUMNS, index / COLUMNS);
            let point = WorldPoint::new(
                (column as f64 + 0.5) * cell.width,
                (row as f64 + 0.5) * cell.height,
            );
            let busy = 0.3 + 0.4 * ((column + row) % 2) as f64;
            let desktop = 0.35 + 0.1 * point.y / SCREEN.size.height;
            let scene = |frame: WorldRect| {
                let face = WorldRect::new(
                    frame.min_x() + frame.size.width * 0.55, frame.min_y() + frame.size.height * 0.2,
                    frame.size.width * 0.2, frame.size.height * 0.5,
                );
                if face.contains(point) { busy } else { 0.05 }
            };
            match showing {
                Showing::Desktop => desktop,
                Showing::Tube | Showing::PausedTube => scene(SCREEN),
                Showing::Player if point.y < 1_019.0 => scene(SCREEN),
                Showing::Player => busy,
                Showing::Upright if UPRIGHT.contains(point) => scene(UPRIGHT),
                Showing::Upright => 0.0,
                Showing::TubeWindow(window) if window.contains(point) => scene(window),
                Showing::TubeWindow(_) if point.y > 1_019.0 => busy,
                Showing::TubeWindow(_) => desktop,
                // Its lines, with the margins the pet likes to sit in.
                Showing::Streaming if (400.0..1_200.0).contains(&point.x) => busy,
                Showing::Streaming => 0.95,
                Showing::Film | Showing::PausedFilm | Showing::Cinema => 0.0,
                Showing::Card => busy,
                Showing::Window(window) if window.contains(point) => 0.0,
                Showing::Window(window)
                    if WorldRect::new(
                        window.min_x(), window.min_y() - 90.0, window.size.width, 90.0,
                    )
                    .contains(point) => busy,
                Showing::Window(_) if point.y > 1_019.0 => busy,
                Showing::Window(_) => desktop,
            }
        })
        .collect();
    let redrawn = match showing {
        Showing::Film | Showing::Cinema | Showing::Card | Showing::Tube | Showing::Streaming => {
            vec![SCREEN]
        }
        Showing::Window(window) | Showing::TubeWindow(window) => vec![window],
        Showing::Player => vec![WorldRect::new(0.0, 0.0, SCREEN.size.width, 1_019.0)],
        Showing::Upright => vec![UPRIGHT],
        _ => Vec::new(),
    };
    let motion = ScreenMotion {
        moments: if redrawn.is_empty() { Vec::new() } else { vec![redrawn; 3] },
        is_full_screen: matches!(
            showing,
            Showing::Tube | Showing::PausedTube | Showing::Upright | Showing::Cinema
        ),
    };
    (LuminanceField::new(SCREEN, COLUMNS, ROWS, samples).unwrap(), motion)
}

fn display(id: &str, frame: WorldRect) -> DisplaySnapshot {
    DisplaySnapshot {
        id: id.into(),
        name: id.into(),
        frame,
        visible_frame: WorldRect::new(
            frame.min_x(), frame.min_y(), frame.size.width, frame.size.height - 48.0,
        ),
        scale: 1.0,
    }
}

struct Room {
    pet: PetRuntime,
    now: f64,
    showing: Showing,
    looked_at: f64,
    asked_at: f64,
    /// Seconds since the user last touched anything; grows with the clock.
    touched_at: f64,
    pointer: WorldPoint,
}

impl Room {
    fn new(at: WorldPoint) -> Self {
        Self::with(vec![display("main", SCREEN)], at, 7)
    }

    fn with(displays: Vec<DisplaySnapshot>, at: WorldPoint, seed: u64) -> Self {
        let mut pet = PetRuntime::new(at, RuntimeTuning::default(), seed);
        pet.set_displays(displays);
        pet.set_object_size(BODY);
        // Standing still until a test says otherwise.
        pet.set_next_wander_at(f64::INFINITY);
        Self {
            pet,
            now: 100.0,
            showing: Showing::Desktop,
            looked_at: f64::NEG_INFINITY,
            asked_at: f64::NEG_INFINITY,
            touched_at: 100.0,
            pointer: WorldPoint::new(1_690.0, 20.0),
        }
    }

    fn tick(&mut self) -> TickOutput {
        self.now += self.pet.preferred_tick_interval(self.now);
        if self.now - self.asked_at >= 1.0 {
            self.asked_at = self.now;
            let (_, motion) = look(self.showing);
            self.pet.note_playback(!motion.moments.is_empty(), motion.is_full_screen);
        }
        self.pet.begin_tick(self.now);
        let output = self.pet.finish_tick(&TickInput {
            now: self.now,
            pointer: self.pointer,
            primary_button_down: false,
            user_idle_duration: self.now - self.touched_at,
            capture_authorized: true,
            focus_authorized: false,
            did_query_focus: false,
            queried_focus: None,
            pointer_is_over_pet: false,
            affection_held: false,
        });
        if let Some(request) = output.luminance_requests.first() {
            if SCREEN.contains(request.region.center())
                && self.now - self.looked_at >= request.interval
            {
                self.looked_at = self.now;
                let (field, mut motion) = look(self.showing);
                for moment in &mut motion.moments {
                    moment.push(WorldRect::new(
                        output.position.x - BODY.width / 2.0,
                        output.position.y - BODY.height / 2.0,
                        BODY.width,
                        BODY.height,
                    ));
                }
                self.pet.see_screen(field, &motion, self.now);
            }
        }
        output
    }

    /// Every tick for this long, the latest last.
    fn run(&mut self, seconds: f64) -> Vec<(f64, TickOutput)> {
        let until = self.now + seconds;
        let mut seen = Vec::new();
        while self.now < until {
            let output = self.tick();
            seen.push((self.now, output));
        }
        seen
    }

    fn event(&mut self, kind: CompanionEventKind, intensity: f64) {
        self.event_at(WorldRect::new(300.0, 200.0, 900.0, 600.0), kind, intensity);
    }

    /// The shell gives the window in front for where the agent is, and while a
    /// video is watched that is the player's.
    fn event_at(&mut self, front: WorldRect, kind: CompanionEventKind, intensity: f64) {
        let event = CompanionEvent::new(
            format!("e{}", self.now), "claude-code:s", self.now, kind, intensity,
            Some(LocationHint::new(Some(front), 0.6)),
        );
        self.pet.handle_activity_event(event, self.now);
    }

    /// An agent at work the whole time, its hooks coming in every few seconds.
    fn work(&mut self, front: Option<WorldRect>, seconds: f64) -> Vec<(f64, TickOutput)> {
        let mut seen = Vec::new();
        let until = self.now + seconds;
        while self.now < until {
            if let Some(front) = front {
                self.event_at(front, CompanionEventKind::HighIntensity, 0.8);
            }
            seen.extend(self.run((until - self.now).min(7.0)));
        }
        seen
    }

    fn is_on_screen(&self) -> bool {
        shows(self.pet.position())
    }
}

/// Whether any of the pet is on the screen.
fn shows(at: WorldPoint) -> bool {
    at.x + BODY.width / 2.0 > SCREEN.min_x() && at.x - BODY.width / 2.0 < SCREEN.max_x()
}

fn covers(at: WorldPoint, video: WorldRect) -> bool {
    at.x + BODY.width / 2.0 > video.min_x()
        && at.x - BODY.width / 2.0 < video.max_x()
        && at.y + BODY.height / 2.0 > video.min_y()
        && at.y - BODY.height / 2.0 < video.max_y()
}

/// A room where the film has been on long enough for the pet to be out.
fn during_the_film() -> Room {
    let mut room = Room::new(WorldPoint::new(500.0, 700.0));
    room.run(1.0);
    room.showing = Showing::Film;
    room.run(30.0);
    assert!(!room.is_on_screen(), "out of sight by now");
    room
}

#[test]
fn a_film_on_the_whole_screen_sends_it_out_for_one_look_back() {
    let home = WorldPoint::new(500.0, 700.0);
    let mut room = Room::new(home);
    room.run(1.0);
    room.showing = Showing::Film;
    let seen = room.run(60.0);

    let hop = seen.iter().position(|(_, out)| out.state == BehaviorState::Spark).expect("a hop");
    let run = seen.iter().position(|(_, out)| out.state == BehaviorState::Wander).expect("a run");
    let gone = seen.iter().position(|(_, out)| !shows(out.position)).expect("out");
    let peeks: Vec<_> = seen.iter().filter(|(_, out)| out.peeking_from.is_some()).collect();
    assert!(hop < run && run < gone);
    assert!((seen[run].0 - seen[hop].0 - crate::behavior::timing::SPARK).abs() < 0.05);
    assert_eq!(seen[run].1.capability, PetCapability::MoveLeft);
    // Off the left edge, 500 away, in a hurry: the walk alone is 160.
    let speed = (seen[run].1.position.x - seen[gone].1.position.x) / (seen[gone].0 - seen[run].0);
    assert!(speed > 190.0, "{speed} is a walk");

    assert!(peeks.iter().all(|(_, out)| out.peeking_from == Some(ScreenSide::Left)));
    let first = peeks.first().unwrap().0;
    let last = peeks.last().unwrap().0;
    assert!((first - seen[gone].0 - OUT_BEFORE_PEEK).abs() < 0.2, "{}", first - seen[gone].0);
    assert!((last - first - 3.4).abs() < 0.2, "looked for {}", last - first);
    let furthest_in = peeks.iter().map(|(_, out)| out.position.x).fold(f64::MIN, f64::max);
    assert!((furthest_in + 48.0 - 96.0 * 76.0 / 144.0).abs() < 1e-6, "{furthest_in}");

    // And after that, nothing, for as long as it plays.
    let hidden = room.run(7_200.0);
    assert!(hidden.iter().all(|(_, out)| !shows(out.position) && out.peeking_from.is_none()));
    assert!(hidden.iter().all(|(_, out)| !out.persist_position && !out.interaction_enabled));
    assert_eq!(room.pet.resting_place(), home);
    assert!(!room.pet.is_quiet_for_restart(room.now), "a relaunch would land on the film");
    assert!(hidden.len() < 7_200 * 3, "{} ticks for two hours of nothing", hidden.len());
}

/// The run's last stretch past the edge, and the beat out of sight.
const OUT_BEFORE_PEEK: f64 = 0.9;

#[test]
fn it_looks_round_once_and_runs_back_in_when_the_film_is_over() {
    let mut room = during_the_film();
    room.showing = Showing::Desktop;
    let ended = room.now;
    let seen = room.run(60.0);
    let peek = seen.iter().find(|(_, out)| out.peeking_from.is_some()).expect("a look round").0;
    assert!((15.0..=22.0).contains(&(peek - ended)), "back after {}", peek - ended);
    let run = seen.iter().find(|(_, out)| out.state == BehaviorState::Wander).expect("a run in");
    assert!((run.0 - peek - 1.5).abs() < 0.2, "looked round for {}", run.0 - peek);
    assert_eq!(run.1.capability, PetCapability::MoveRight);
    assert!(seen.iter().any(|(_, out)| out.persist_position), "home again is worth remembering");
    assert!(SCREEN.contains(room.pet.position()));
    assert_eq!(room.pet.resting_place(), room.pet.position());

    // And it goes on with its life.
    room.touched_at = room.now;
    let at = room.pet.position();
    let seen = room.run(70.0);
    assert!(seen.iter().any(|(_, out)| out.position.distance(at) > 100.0), "never strolled again");
}

#[test]
fn the_card_between_two_episodes_does_not_bring_it_back() {
    let mut room = during_the_film();
    room.showing = Showing::Card;
    let mut seen = room.run(12.0);
    room.showing = Showing::Film;
    seen.extend(room.run(120.0));
    assert!(seen.iter().all(|(_, out)| !shows(out.position)));
}

#[test]
fn a_pause_keeps_it_out_for_ten_minutes() {
    let mut room = during_the_film();
    room.showing = Showing::PausedFilm;
    let seen = room.run(9.5 * 60.0);
    assert!(seen.iter().all(|(_, out)| !shows(out.position)));
    room.run(2.0 * 60.0);
    assert!(room.is_on_screen(), "nobody is watching any more");
    // Played again, it leaves again.
    room.showing = Showing::Film;
    room.run(40.0);
    assert!(!room.is_on_screen());
}

#[test]
fn a_question_brings_its_face_back_until_it_is_answered() {
    let mut room = during_the_film();
    room.event(CompanionEventKind::ActivityStarted, 0.6);
    room.event(CompanionEventKind::HighIntensity, 0.8);
    assert!(room.run(20.0).iter().all(|(_, out)| !shows(out.position)), "work is not news");

    room.event(CompanionEventKind::AttentionRequired, 1.0);
    room.run(2.0);
    let seen = room.run(60.0);
    assert!(seen.iter().all(|(_, out)| out.peeking_from == Some(ScreenSide::Left)), "still asking");

    // The approved tool finishing is all there is to hear of the answer.
    room.event(CompanionEventKind::Positive, 0.1);
    room.run(2.0);
    assert!(room.run(20.0).iter().all(|(_, out)| !shows(out.position)));

    // Nobody answers this one, and it does not look in for the rest of the film.
    room.event(CompanionEventKind::AttentionRequired, 1.0);
    let seen = room.run(6.0 * 60.0);
    let looked = seen.iter().filter(|(_, out)| shows(out.position)).map(|(at, _)| *at);
    let (first, last) = looked.fold((f64::MAX, f64::MIN), |(a, b), at| (a.min(at), b.max(at)));
    assert!((last - first - 300.0).abs() < 5.0, "asked for {}", last - first);
}

#[test]
fn what_an_agent_finished_during_the_film_is_not_cheered_after_it() {
    let mut room = during_the_film();
    room.event(CompanionEventKind::ActivityStarted, 0.6);
    room.run(10.0);
    room.event(CompanionEventKind::Achievement, 0.8);
    assert!(room.run(10.0).iter().all(|(_, out)| !shows(out.position)));
    room.showing = Showing::Desktop;
    let seen = room.run(60.0);
    assert!(room.is_on_screen());
    assert!(seen.iter().all(|(_, out)| {
        !matches!(out.state, BehaviorState::Celebrate | BehaviorState::Spark)
    }));

    // One that is still at it is where the pet goes.
    let mut room = during_the_film();
    room.event(CompanionEventKind::HighIntensity, 0.8);
    room.showing = Showing::Desktop;
    room.touched_at = room.now;
    let seen = room.run(60.0);
    assert!(seen.iter().any(|(_, out)| out.state == BehaviorState::Work));
    assert!(room.is_on_screen());
}

#[test]
fn a_sleeper_gets_up_the_way_it_always_does_before_it_leaves() {
    let mut room = Room::new(WorldPoint::new(850.0, 500.0));
    room.touched_at = 0.0;
    room.run(60.0);
    assert_eq!(room.pet.state(), BehaviorState::Sleep);
    room.showing = Showing::Film;
    let mut states = Vec::new();
    for (_, out) in room.run(30.0) {
        if states.last() != Some(&out.state) {
            states.push(out.state);
        }
    }
    assert_eq!(states, [
        BehaviorState::Sleep, BehaviorState::Wake, BehaviorState::Stretch, BehaviorState::Spark,
        BehaviorState::Wander, BehaviorState::Idle,
    ]);
    assert!(!room.is_on_screen());
}

#[test]
fn it_never_hides_on_the_display_next_door() {
    let left = display("left", WorldRect::new(-1_000.0, 0.0, 1_000.0, 800.0));
    let right = display("right", WorldRect::new(1_707.0, 0.0, 1_000.0, 1_067.0));
    let main = display("main", SCREEN);
    let at = WorldPoint::new(400.0, 700.0);

    // The near side is taken, so it is the far one.
    let mut room = Room::with(vec![main.clone(), left.clone()], at, 7);
    room.showing = Showing::Film;
    let seen = room.run(60.0);
    assert!(room.pet.position().x > SCREEN.max_x());
    assert!(seen.iter().filter_map(|(_, out)| out.peeking_from).all(|side| side == ScreenSide::Right));

    // Beside the pet that display does not reach: it is off the screen there.
    let mut room = Room::with(vec![main.clone(), left.clone()], WorldPoint::new(400.0, 900.0), 7);
    room.showing = Showing::Film;
    room.run(60.0);
    assert!(room.pet.position().x < SCREEN.min_x());

    // Taken all the way down on both sides, it goes to sleep in a corner and stays there,
    // whoever is moving the mouse.
    let mut room = Room::with(
        vec![main, display("left", WorldRect::new(-1_000.0, 0.0, 1_000.0, 1_067.0)), right], at, 7,
    );
    room.showing = Showing::Film;
    room.run(90.0);
    let seen = {
        room.touched_at = room.now;
        room.run(0.5);
        room.run(300.0)
    };
    assert!(seen.iter().all(|(_, out)| out.state == BehaviorState::Sleep));
    let bed = room.pet.position();
    assert!(bed.y > 800.0 || bed.y < 270.0, "{bed:?} is in the picture");
    assert!(!(500.0..1_200.0).contains(&bed.x), "{bed:?} is in the picture");
}

#[test]
fn it_stays_where_it_was_put_with_roaming_off_and_in_the_hand() {
    let mut room = Room::new(WorldPoint::new(500.0, 700.0));
    room.pet.set_flags(false, true, true);
    room.showing = Showing::Film;
    room.run(60.0);
    assert_eq!(room.pet.position(), WorldPoint::new(500.0, 700.0));

    // Caught by the face it shows, carried in, and off again a while later.
    let mut room = during_the_film();
    room.event(CompanionEventKind::AttentionRequired, 1.0);
    room.run(2.0);
    let grab = WorldPoint::new(10.0, room.pet.position().y);
    room.pet.pointer_down(grab, room.now);
    assert_eq!(room.pet.state(), BehaviorState::Caught);
    room.pet.pointer_dragged(WorldPoint::new(700.0, 500.0), 690.0, room.now);
    room.pet.pointer_up(WorldPoint::new(700.0, 500.0), true, room.now);
    room.event(CompanionEventKind::Positive, 0.1);
    let seen = room.run(7.0);
    assert!(seen.iter().all(|(_, out)| out.peeking_from.is_none() && shows(out.position)));
    room.run(30.0);
    assert!(!room.is_on_screen());
}

/// Nobody put it where a throw ends, so it does not get those seconds there.
#[test]
fn thrown_on_to_the_film_it_leaves_as_soon_as_it_is_up() {
    let mut room = during_the_film();
    room.event(CompanionEventKind::AttentionRequired, 1.0);
    room.run(2.0);
    room.event(CompanionEventKind::ActivityEnded, 1.0);
    let mut hand = WorldPoint::new(10.0, room.pet.position().y);
    room.pet.pointer_down(hand, room.now);
    for _ in 0..12 {
        room.now += 0.01;
        hand = hand.offset(WorldVector::new(25.0, -10.0));
        room.pet.pointer_dragged(hand, 50.0, room.now);
    }
    room.pet.pointer_up(hand, true, room.now);
    assert_eq!(room.pet.state(), BehaviorState::Thrown);
    let seen = room.run(9.0);
    let mut states: Vec<_> = seen.iter().map(|(_, out)| out.state).collect();
    states.dedup();
    assert_eq!(
        states[..4],
        // The hop is it noticing.
        [BehaviorState::Thrown, BehaviorState::Dizzy, BehaviorState::Spark, BehaviorState::Wander],
    );
    let up = seen.iter().position(|(_, out)| out.state == BehaviorState::Spark).unwrap();
    assert!(seen[..up].iter().all(|(_, out)| shows(out.position)));
    room.run(6.0);
    assert!(!room.is_on_screen());
}

#[test]
fn hiding_resizing_and_a_changed_desk_leave_it_where_it_can_be_found() {
    // Shown again from the menu, it shows itself.
    let mut room = during_the_film();
    room.pet.set_hidden(true);
    room.run(20.0);
    room.pet.set_hidden(false);
    assert!(room.run(3.0).iter().any(|(_, out)| out.peeking_from.is_some()));
    room.run(5.0);
    assert!(!room.is_on_screen());

    room.pet.set_scale(WorldSize::new(192.0, 208.0));
    room.run(1.0);
    assert!(room.pet.position().x + 96.0 < 0.0, "twice the size, and still out of sight");
    room.pet.set_scale(BODY);

    // A display plugged in on the far side is none of its business.
    let far = display("far", WorldRect::new(1_707.0, 0.0, 1_000.0, 1_067.0));
    let at = room.pet.position();
    room.pet.handle_display_change(vec![display("main", SCREEN), far], at, room.now);
    assert!(!room.is_on_screen());
    // One plugged in where it is hiding would show it there.
    let near = display("near", WorldRect::new(-1_000.0, 0.0, 1_000.0, 1_067.0));
    room.pet.handle_display_change(vec![display("main", SCREEN), near], at, room.now);
    assert!(SCREEN.contains(room.pet.position()));
}

#[test]
fn a_screen_no_longer_looked_at_does_not_keep_it_out() {
    let mut room = during_the_film();
    room.pet.set_luminance(None);
    let mut now = room.now;
    for _ in 0..60 * 30 {
        now += 1.0 / 30.0;
        room.pet.begin_tick(now);
        room.pet.finish_tick(&TickInput {
            now, pointer: room.pointer, primary_button_down: false, user_idle_duration: 0.0,
            capture_authorized: false, focus_authorized: false, did_query_focus: false,
            queried_focus: None, pointer_is_over_pet: false, affection_held: false,
        });
    }
    assert!(room.is_on_screen());
}

/// The measurement the plan rests on: with the capture taken at its word the
/// pet spent 99.8% of this on the video.
#[test]
fn a_video_in_a_window_is_walked_round_and_slept_beside() {
    let window = WorldRect::new(200.0, 190.0, 1_100.0, 630.0);
    for seed in 1..=4u64 {
        let mut room = Room::with(
            vec![display("main", SCREEN)], WorldPoint::new(1_500.0, 900.0), seed * 7_919,
        );
        room.showing = Showing::Window(window);
        room.run(1.0);
        room.pet.set_next_wander_at(0.0);
        // Strolling, the user at the mouse; then left to itself, and asleep.
        room.touched_at = f64::INFINITY;
        let mut seen = room.run(300.0);
        room.touched_at = room.now;
        seen.extend(room.run(300.0));
        // Where it stops. The way there may still cross the window.
        let on_it = seen
            .windows(2)
            .filter(|pair| pair[0].1.position == pair[1].1.position)
            .filter(|pair| covers(pair[1].1.position, window))
            .count();
        assert_eq!(on_it, 0, "seed {seed}");
        assert_eq!(room.pet.state(), BehaviorState::Sleep);
        assert!(seen.iter().all(|(_, out)| shows(out.position)), "there is room beside it");

        // One that opens on top of the pet is left.
        let mut room = Room::with(vec![display("main", SCREEN)], window.center(), seed * 7_919);
        room.run(1.0);
        room.showing = Showing::Window(window);
        room.run(30.0);
        assert!(!covers(room.pet.position(), window), "seed {seed}");
    }
}

/// "유튜브도 넷플릭스처럼 똑같이": out, one look back, hidden, and home when
/// the full screen is over.
#[test]
fn an_ordinary_video_on_the_whole_screen_is_left_the_same_way() {
    let mut room = Room::new(WorldPoint::new(500.0, 700.0));
    room.run(1.0);
    room.showing = Showing::Tube;
    let seen = room.run(30.0);
    let gone = seen.iter().position(|(_, out)| !shows(out.position)).expect("out");
    assert!(seen[..gone].iter().any(|(_, out)| out.state == BehaviorState::Spark));
    assert!(seen[gone..].iter().any(|(_, out)| out.peeking_from == Some(ScreenSide::Left)));
    assert!(!room.is_on_screen());

    // Paused, and played again.
    room.showing = Showing::PausedTube;
    assert!(room.run(9.5 * 60.0).iter().all(|(_, out)| !shows(out.position)));
    room.showing = Showing::Tube;
    assert!(room.run(3_600.0).iter().all(|(_, out)| !shows(out.position)));

    // Back in its window and still playing: home, and beside it.
    let window = WorldRect::new(200.0, 190.0, 1_100.0, 630.0);
    room.showing = Showing::TubeWindow(window);
    let ended = room.now;
    let seen = room.run(60.0);
    let back = seen.iter().find(|(_, out)| shows(out.position)).expect("back").0;
    assert!((2.0..=5.0).contains(&(back - ended)), "back after {}", back - ended);
    assert!(room.is_on_screen() && !covers(room.pet.position(), window));
}

/// "큰화면으로 보다가 작은화면으로 바꾸면 다시 안나오는것 같긴한데": it came,
/// seventeen seconds later. Whoever leaves the full screen is not between two
/// episodes, and sees the pet look in while still looking at the window.
#[test]
fn leaving_the_full_screen_brings_it_back_at_once_and_not_over_the_video() {
    let half = |x: f64| WorldRect::new(x, 0.0, 853.0, 1_019.0);
    for window in [
        WorldRect::new(200.0, 190.0, 1_100.0, 630.0),
        WorldRect::new(60.0, 500.0, 690.0, 388.0),
        // In the corner it left by, and over that whole side.
        WorldRect::new(0.0, 600.0, 690.0, 419.0),
        half(0.0),
        half(854.0),
    ] {
        // Still playing, and left while it was paused.
        for (before, after) in [
            (Showing::Tube, Showing::TubeWindow(window)),
            (Showing::PausedTube, Showing::Desktop),
        ] {
            for at in [WorldPoint::new(500.0, 700.0), WorldPoint::new(1_400.0, 300.0)] {
                let mut room = Room::new(at);
                room.run(1.0);
                room.showing = Showing::Tube;
                room.run(30.0);
                room.showing = before;
                room.run(20.0);
                assert!(!room.is_on_screen());
                room.showing = after;
                let ended = room.now;
                let seen = room.run(30.0);
                let back = seen.iter().find(|(_, out)| shows(out.position)).expect("back").0;
                assert!((2.0..=5.0).contains(&(back - ended)), "{window:?} after {}", back - ended);
                let home = seen.iter().find(|(_, out)| out.persist_position).expect("home").0;
                assert!(home - ended <= 12.0, "{window:?} home after {}", home - ended);
                if after != Showing::Desktop {
                    assert!(
                        seen.iter().all(|(_, out)| !covers(out.position, window)),
                        "{window:?} from {at:?}: over the video on its way",
                    );
                }
            }
        }
    }
}

/// The same with its face already in: at the start of the film, or because an
/// agent is asking.
#[test]
fn a_full_screen_left_while_it_looks_in_ends_the_same_way() {
    let window = WorldRect::new(0.0, 500.0, 690.0, 519.0);
    for is_asked in [false, true] {
        let mut room = Room::new(WorldPoint::new(500.0, 700.0));
        room.run(1.0);
        room.showing = Showing::Tube;
        if is_asked {
            room.run(30.0);
            room.event(CompanionEventKind::AttentionRequired, 1.0);
        }
        while room.tick().peeking_from.is_none() {}
        room.run(1.0);
        room.showing = Showing::TubeWindow(window);
        let left = room.now;
        let seen = room.run(30.0);
        let home = seen.iter().find(|(_, out)| out.persist_position).expect("home").0;
        assert!(home - left <= 12.0, "home after {}", home - left);
        let run: Vec<_> = seen.iter().filter(|(at, out)| *at <= home && out.state == BehaviorState::Wander).collect();
        assert!(!run.is_empty() && run.iter().all(|(_, out)| !covers(out.position, window)));
    }
}

/// The first look finds the window where it is on its way from.
#[test]
fn it_looks_again_at_where_the_window_ended_up_before_it_comes_in() {
    let (first, last) = (
        WorldRect::new(1_000.0, 100.0, 600.0, 340.0), WorldRect::new(0.0, 500.0, 690.0, 519.0),
    );
    let mut room = Room::new(WorldPoint::new(500.0, 700.0));
    room.run(1.0);
    room.showing = Showing::Tube;
    room.run(30.0);
    room.showing = Showing::TubeWindow(first);
    room.run(1.5);
    room.showing = Showing::TubeWindow(last);
    let seen = room.run(30.0);
    assert!(room.is_on_screen());
    assert!(seen.iter().all(|(_, out)| !covers(out.position, last)));
}

#[test]
fn a_glance_away_from_the_full_screen_does_not_bring_it_back() {
    let mut room = Room::new(WorldPoint::new(500.0, 700.0));
    room.run(1.0);
    room.showing = Showing::Tube;
    room.run(30.0);
    room.showing = Showing::Desktop;
    let mut seen = room.run(1.5);
    room.showing = Showing::Tube;
    seen.extend(room.run(60.0));
    assert!(seen.iter().all(|(_, out)| !shows(out.position)));
}

/// A film in a window that is only maximised says nothing of who ended it.
#[test]
fn a_film_that_goes_on_in_its_window_waits_for_its_episodes_again() {
    let mut room = Room::new(WorldPoint::new(500.0, 700.0));
    room.run(1.0);
    room.showing = Showing::Cinema;
    room.run(30.0);
    assert!(!room.is_on_screen());
    room.showing = Showing::Film;
    room.run(30.0);
    room.showing = Showing::Card;
    let mut seen = room.run(10.0);
    room.showing = Showing::Film;
    seen.extend(room.run(60.0));
    assert!(seen.iter().all(|(_, out)| !shows(out.position)));
}

/// Most of the display, and most of that a plain dark scene: taken at its word,
/// the middle of it is the emptiest place there is. What it leaves is a strip
/// down one side that none of the points a stroll is drawn from falls in.
#[test]
fn a_video_that_leaves_only_a_strip_is_left_for_the_strip() {
    let window = WorldRect::new(40.0, 60.0, 1_460.0, 880.0);
    for showing in [Showing::TubeWindow(window), Showing::Window(window)] {
        for seed in 1..=4u64 {
            // It opens on top of the pet, awake.
            let mut room = Room::with(vec![display("main", SCREEN)], window.center(), seed * 7_919);
            room.showing = showing;
            room.run(1.0);
            room.pet.set_next_wander_at(0.0);
            room.touched_at = f64::INFINITY;
            room.run(30.0);
            assert!(!covers(room.pet.position(), window), "{showing:?} seed {seed}");
            let mut seen = room.run(300.0);
            room.touched_at = room.now;
            seen.extend(room.run(300.0));
            assert!(seen.iter().all(|(_, out)| shows(out.position)), "there is room beside it");
            let on_it = seen
                .windows(2)
                .filter(|pair| pair[0].1.position == pair[1].1.position)
                .filter(|pair| covers(pair[1].1.position, window))
                .count();
            assert_eq!(on_it, 0, "{showing:?} seed {seed}");
            assert_eq!(room.pet.state(), BehaviorState::Sleep);

            // And asleep.
            let mut room = Room::with(vec![display("main", SCREEN)], window.center(), seed * 7_919);
            room.touched_at = 0.0;
            room.run(60.0);
            assert_eq!(room.pet.state(), BehaviorState::Sleep);
            room.showing = showing;
            room.pet.set_next_wander_at(0.0);
            room.run(60.0);
            assert!(!covers(room.pet.position(), window), "{showing:?} seed {seed}, from its sleep");
        }
    }
}

#[test]
fn a_song_playing_while_an_agent_writes_does_not_send_it_away() {
    let mut room = Room::new(WorldPoint::new(200.0, 700.0));
    room.showing = Showing::Streaming;
    room.event(CompanionEventKind::HighIntensity, 0.8);
    let seen = room.run(300.0);
    assert!(seen.iter().all(|(_, out)| shows(out.position) && out.peeking_from.is_none()));
    assert!(seen.iter().any(|(_, out)| out.state == BehaviorState::Work), "it is still at work");
}

/// "작은 화면에서 재생하면 감지 못 하는 것 같다": it was seen every time, and
/// the pet stood on it. With an agent at work the seats offered were the ones
/// round the window in front, which was the video's own.
#[test]
fn a_small_video_is_left_whoever_the_pet_is_with() {
    let whole = WorldRect::new(0.0, 0.0, SCREEN.size.width, 1_019.0);
    let videos = [
        WorldRect::new(98.0, 512.0, 690.0, 388.0),
        WorldRect::new(692.0, 763.0, 427.0, 240.0),
        WorldRect::new(1_180.0, 40.0, 500.0, 281.0),
        WorldRect::new(16.0, 200.0, 1_183.0, 665.0),
    ];
    for video in videos {
        let page = WorldRect::new(
            video.min_x() - 14.0, video.min_y() - 90.0, video.size.width + 28.0, video.size.height + 100.0,
        );
        for front in [None, Some(page), Some(whole)] {
            // In the middle of it, across an edge, on a corner.
            for at in [
                video.center(),
                WorldPoint::new(video.min_x(), video.center().y),
                WorldPoint::new(video.max_x() - 30.0, video.max_y() - 30.0),
            ] {
                let mut room = Room::new(WorldPoint::new(at.x.max(60.0), at.y));
                room.pet.set_next_wander_at(0.0);
                room.touched_at = f64::INFINITY;
                room.showing = Showing::TubeWindow(video);
                let from = room.now;
                let seen = room.work(front, 40.0);
                let what = format!("{video:?}, in front {front:?}, from {at:?}");
                let off = seen
                    .iter()
                    .position(|(_, out)| !covers(out.position, video))
                    .unwrap_or_else(|| panic!("never left {what}"));
                // Seen, seen again, and out of there from as far in as it can be.
                let furthest = video.size.width.min(video.size.height) / 2.0 + 100.0;
                let limit = 3.0 + furthest / 110.0;
                assert!(seen[off].0 - from < limit, "{} s to leave {what}", seen[off].0 - from);
                // And neither back onto it nor across it again.
                let settled = seen.iter().position(|(at, _)| *at > seen[off].0 + 1.0).unwrap();
                assert!(
                    seen[settled..].iter().all(|(_, out)| !covers(out.position, video)),
                    "back on {what}",
                );
            }
        }
    }
}

/// Off the picture at a run, whoever it is with, and no further than that.
#[test]
fn it_runs_while_it_is_on_a_video_and_walks_from_there() {
    let video = WorldRect::new(300.0, 100.0, 1_300.0, 731.0);
    let page = WorldRect::new(286.0, 10.0, 1_328.0, 831.0);
    for front in [None, Some(page)] {
        let mut room = Room::new(WorldPoint::new(700.0, 420.0));
        room.pet.set_next_wander_at(0.0);
        room.touched_at = f64::INFINITY;
        room.showing = Showing::TubeWindow(video);
        let walking = room.pet.walking_speed();
        let seen = room.work(front, 12.0);
        let fastest = seen
            .windows(2)
            .filter(|pair| covers(pair[0].1.position, video))
            .map(|pair| pair[0].1.position.distance(pair[1].1.position) / (pair[1].0 - pair[0].0))
            .fold(0.0, f64::max);
        assert!(
            (walking * 1.3..walking * 1.45).contains(&fastest),
            "{fastest} pt/s on the video with {front:?} in front, and it walks at {walking}",
        );
        assert!(!covers(room.pet.position(), video));
        assert!(room.pet.pace() == walking, "it is off it and still running");
    }
}

/// On its way to bed it ambles, and off a video it does not.
#[test]
fn a_pet_going_to_bed_hurries_off_a_video_as_well() {
    let video = WorldRect::new(300.0, 100.0, 1_300.0, 731.0);
    let mut room = Room::new(WorldPoint::new(700.0, 420.0));
    room.showing = Showing::TubeWindow(video);
    room.touched_at = room.now - 600.0;
    let walking = room.pet.walking_speed();
    let seen = room.run(30.0);
    let fastest = seen
        .windows(2)
        .filter(|pair| {
            covers(pair[0].1.position, video) && pair[0].1.state == BehaviorState::FindSleepSpot
        })
        .map(|pair| pair[0].1.position.distance(pair[1].1.position) / (pair[1].0 - pair[0].0))
        .fold(0.0, f64::max);
    assert!(fastest > walking, "{fastest} pt/s to bed over the video, and it walks at {walking}");
    assert!(!covers(room.pet.position(), video));
}

/// It breathes, and that never stops either: it used to take itself for the
/// video, get off it, and do so again wherever it went.
#[test]
fn a_pet_beside_a_video_is_not_a_video() {
    let video = WorldRect::new(200.0, 190.0, 700.0, 394.0);
    let page = WorldRect::new(186.0, 100.0, 728.0, 500.0);
    for front in [None, Some(page)] {
        // Every way of lying across the cells of the grid.
        for step in 0..6 {
            let at = WorldPoint::new(1_150.0 + f64::from(step) * 5.0, 300.0 + f64::from(step) * 5.0);
            let mut room = Room::new(at);
            room.touched_at = f64::INFINITY;
            room.showing = Showing::TubeWindow(video);
            let seen = room.work(front, 20.0);
            let settled = room.pet.position();
            assert!(front.is_some() || settled == at, "{at:?} left for {settled:?}");
            assert!(seen.iter().all(|(_, out)| !covers(out.position, video)));
            room.work(front, 40.0);
            assert_eq!(room.pet.position(), settled, "it does not keep moving, from {at:?}");
        }
    }
}

/// Not the whole screen, so it does not leave; nothing free, so there is
/// nowhere beside it. It stood in the middle of the film.
#[test]
fn a_maximised_player_gets_the_picture_to_itself() {
    let whole = WorldRect::new(0.0, 0.0, SCREEN.size.width, 1_019.0);
    let middle = WorldRect::new(200.0, 160.0, 1_307.0, 700.0);
    for front in [None, Some(whole)] {
        let mut room = Room::new(WorldPoint::new(700.0, 500.0));
        room.pet.set_next_wander_at(0.0);
        room.touched_at = f64::INFINITY;
        room.showing = Showing::Player;
        room.work(front, 25.0);
        let seen = room.work(front, 60.0);
        assert!(seen.iter().all(|(_, out)| shows(out.position) && out.peeking_from.is_none()));
        assert!(
            seen.iter().all(|(_, out)| !covers(out.position, middle)),
            "in the picture, with {front:?} in front: {:?}", room.pet.position(),
        );
        let walked: f64 =
            seen.windows(2).map(|pair| pair[0].1.position.distance(pair[1].1.position)).sum();
        assert!(walked < 1.0, "it walked {walked} about the corner");
    }
}

#[test]
fn an_upright_video_on_the_whole_screen_is_a_film_too() {
    let mut room = Room::new(WorldPoint::new(200.0, 700.0));
    room.run(1.0);
    room.showing = Showing::Upright;
    room.run(30.0);
    assert!(!room.is_on_screen());
}

/// The next ordinary look is up to six seconds away. The player says at once
/// that it has started, and that is worth one look, and one more.
#[test]
fn a_player_starting_is_looked_at_without_waiting_for_the_next_look() {
    let video = WorldRect::new(200.0, 190.0, 1_100.0, 630.0);
    for wait in [0.5, 2.0, 4.5] {
        let mut room = Room::new(video.center());
        room.pet.set_next_wander_at(0.0);
        room.touched_at = f64::INFINITY;
        room.pet.set_next_wander_at(f64::INFINITY);
        room.run(7.0);
        while room.now - room.looked_at > 0.1 {
            room.tick();
        }
        room.run(wait);
        room.showing = Showing::TubeWindow(video);
        let started = room.now;
        let seen = room.run(6.0);
        let off = seen.iter().find(|(_, out)| out.state == BehaviorState::Wander).expect("up").0;
        assert!(off - started < 3.2, "{} s, {wait} s after a look", off - started);
    }
}

/// A walk begun before the video was there does not finish across it.
#[test]
fn a_stroll_stops_short_of_a_video_that_appears_in_its_way() {
    let video = WorldRect::new(600.0, 300.0, 500.0, 600.0);
    let mut room = Room::new(WorldPoint::new(200.0, 600.0));
    room.touched_at = f64::INFINITY;
    room.run(1.0);
    let now = room.now;
    room.pet.begin_stroll(WorldPoint::new(1_500.0, 600.0), now, 0.0);
    room.run(0.5);
    room.showing = Showing::TubeWindow(video);
    let seen = room.run(60.0);
    assert!(seen.iter().all(|(_, out)| !covers(out.position, video)), "it walked over it");
}

/// The cursor is on the video or beside it, where the hand left it.
#[test]
fn it_gets_off_beside_the_cursor_rather_than_into_it() {
    let video = WorldRect::new(500.0, 300.0, 640.0, 360.0);
    let start = WorldPoint::new(600.0, 480.0);
    let way_out = |pointer: WorldPoint| {
        let mut room = Room::new(start);
        room.touched_at = f64::INFINITY;
        room.pointer = pointer;
        room.showing = Showing::TubeWindow(video);
        room.run(30.0);
        assert!(!covers(room.pet.position(), video), "the cursor at {pointer:?} kept it there");
        room.pet.position()
    };
    let nearest = way_out(WorldPoint::new(1_690.0, 20.0));
    assert!(nearest.x < video.min_x());
    let round_it = way_out(nearest);
    assert!(round_it.distance(nearest) > 100.0, "{round_it:?}");
}
