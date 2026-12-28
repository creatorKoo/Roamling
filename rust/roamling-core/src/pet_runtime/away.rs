// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! Off the screen while a video has all of it (R35, R36).
//!
//! With the video everywhere there is no spot left that is not on it, and the
//! placement table's answer to that is to stay put. So the pet notices, runs
//! out at the side, looks back in once, and stays out of sight until the film
//! is over. While it is out this owns the pet: placement, rest and the cursor
//! are not asked. Agents are still heard, and one waiting for an answer brings
//! the pet's face back. `docs/protected-video.md` 3.2.

use super::*;
use crate::behavior::timing::SPARK;

/// Hurrying off, as a multiple of the walk. The gait is sped up with it.
const RUN_SCALE: f64 = 1.4;
/// More than it takes to stop from any speed the panel allows.
const BRAKING_ROOM: f64 = 2_000.0;
/// Gone for a beat before the face comes back in.
const OUT_OF_SIGHT_SECONDS: f64 = 0.8;
const SLIDE_IN_SECONDS: f64 = 0.5;
const SLIDE_OUT_SECONDS: f64 = 0.4;
/// How long the first look lasts once the pet is in place, and the look round
/// before it comes back.
const PEEK_SECONDS: f64 = 2.5;
const LAST_PEEK_SECONDS: f64 = 1.0;
/// How much of the body shows while it peeks.
const PEEK_SHARE: f64 = 76.0 / 144.0;
/// Past the edge by this much, so not a pixel of it is left.
const EDGE_GAP: f64 = 4.0;
/// How long the film has to be over. The card between two episodes is not
/// protected and looks exactly like an ending.
const OVER_SECONDS: f64 = 15.0;
/// The same once the full screen was left. Somebody did that, and no episode
/// ends that way: only a change of mind is waited out.
const LEFT_SECONDS: f64 = 2.0;
/// How far back in it runs when nowhere is known to be better, in bodies.
const RETURN_DEPTH: f64 = 2.6;
/// Someone who picked it up gets to keep it on the screen this long.
const AFTER_HAND_SECONDS: f64 = 8.0;

/// What the shell last said of whoever is keeping the display on.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Playback {
    pub(super) keeps_display_on: bool,
    is_full_screen: bool,
    /// Since the last look.
    pub(super) has_changed: bool,
}

/// The side of its display the pet left by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenSide {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    /// The hop of having noticed.
    Noticing { until: f64 },
    RunningOut,
    OutOfSight { until: f64 },
    SlidingIn { since: f64 },
    Peeking { until: f64 },
    SlidingOut { since: f64 },
    Hidden,
    RunningIn,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Away {
    /// The display the video is on.
    display: WorldRect,
    side: ScreenSide,
    /// Where it stood when it noticed. What a launch comes back to.
    pub(super) home: WorldPoint,
    step: Step,
    /// The film is over and this look is the one before coming back.
    is_returning: bool,
    over_since: Option<f64>,
    /// The video had the display to itself, until now if it is over.
    was_film: bool,
}

/// What is known of the display the pet comes back to.
struct Inside<'a> {
    display: WorldRect,
    usable: WorldRect,
    map: Option<crate::clearance::ClearanceMap<'a>>,
    video: Option<&'a VideoArea>,
    /// Places to run to when straight ahead will not do.
    places: Vec<WorldPoint>,
}

impl PetRuntime {
    /// One look at a display: how bright it is, and what was moving on it. A
    /// shell that cannot say what moved hands over the field alone, with
    /// `set_luminance`, and never sends the pet away.
    pub fn see_screen(&mut self, field: LuminanceField, motion: &ScreenMotion, now: f64) {
        self.playback.has_changed = false;
        let (at, body) = (self.movement.position(), self.object_size);
        let pet = WorldRect::new(
            at.x - body.width / 2.0, at.y - body.height / 2.0, body.width, body.height,
        );
        self.video.see(field, motion, pet, now);
        self.take_video_into_account();
        self.stop_short_of_video(now);
    }

    /// What the shell can tell without looking at the screen: whether anything
    /// keeps the display on, the way a player does, and whether one window has
    /// all of it. Either of them changing is worth a look at once -- the next
    /// ordinary one is seconds away, and the pet spends them on the picture.
    pub fn note_playback(&mut self, keeps_display_on: bool, is_full_screen: bool) {
        // A pause lets the display go, and while the pet is out the window
        // still has to be watched: it may be left before it plays again.
        let is_full_screen = is_full_screen && (keeps_display_on || self.is_away());
        if keeps_display_on && !self.playback.keeps_display_on
            || is_full_screen != self.playback.is_full_screen
        {
            self.playback.has_changed = true;
        }
        self.playback.keeps_display_on = keeps_display_on;
        self.playback.is_full_screen = is_full_screen;
    }

    /// Out of the display because of a video, or on its way out or back.
    pub fn is_away(&self) -> bool {
        self.away.is_some()
    }

    pub(super) fn take_video_into_account(&mut self) {
        let field = self.video.marked();
        let area = self.video.area();
        let (mut has_room, mut has_place) = (true, true);
        if let (Some(display), Some(field), Some(area)) = (self.video_display(), &field, &area) {
            let within = placement_frame(display, &self.displays);
            has_room = crate::clearance::ClearanceMap::new(field)
                .rooms(within, self.object_size)
                .next()
                .is_some();
            has_place = has_room || area.rooms_off(within, self.object_size).next().is_some();
        }
        self.has_room_beside_video = has_room;
        self.has_place_off_video = has_place;
        self.video_area = area;
        self.replace_luminance(field);
    }

    /// A walk was chosen before the video was seen. One that would take the
    /// pet over it ends here, and where to be is asked again. The way off it is
    /// left alone, unless that now ends on it too.
    fn stop_short_of_video(&mut self, now: f64) {
        let (Some(video), Some(destination)) = (&self.video_area, self.movement.destination()) else {
            return;
        };
        let leads_onto_it = if self.is_leaving_video {
            video.is_under(destination, self.object_size)
        } else {
            video.is_crossed(self.movement.position(), destination, self.object_size)
        };
        if self.away.is_none()
            && self.behavior.state() == BehaviorState::Wander
            && self.movement.has_route()
            && leads_onto_it
        {
            self.abandon_walk(false, now);
            self.next_wander_at = now + 2.0;
        }
    }

    fn video_display(&self) -> Option<&DisplaySnapshot> {
        let bounds = self.video.bounds()?;
        self.displays.iter().find(|display| display.frame == bounds)
    }

    /// The display the pet stands on, when a video has left it nowhere to be.
    fn filled_display(&self) -> Option<&DisplaySnapshot> {
        self.video_display().filter(|display| {
            !self.has_room_beside_video
                && (self.video.covers_display() || !self.has_place_off_video)
                && display.frame.contains(self.movement.position())
        })
    }

    /// The nearer side of the display that is really off the screen. Beside
    /// another display it is not, and a pet that hides there is on that one.
    fn way_out(&self, display: &DisplaySnapshot) -> Option<ScreenSide> {
        let position = self.movement.position();
        let nearer_left =
            position.x - display.frame.min_x() <= display.frame.max_x() - position.x;
        let sides = if nearer_left {
            [ScreenSide::Left, ScreenSide::Right]
        } else {
            [ScreenSide::Right, ScreenSide::Left]
        };
        let y = display.visible_frame.clamped_center(position, self.object_size).y;
        sides.into_iter().find(|side| self.is_out_of_sight(display.frame, *side, y))
    }

    /// Whether past this side, at this height, is off every display.
    fn is_out_of_sight(&self, display: WorldRect, side: ScreenSide, y: f64) -> bool {
        let body = WorldRect::new(
            self.x_showing(display, side, 0.0) - self.object_size.width / 2.0,
            y - self.object_size.height / 2.0,
            self.object_size.width,
            self.object_size.height,
        );
        self.displays.iter().all(|other| !other.frame.intersects(&body, 0.0))
    }

    /// Where the pet's centre is with `share` of its body past the edge into
    /// the display. Nothing at all is a little further out than none.
    fn x_showing(&self, display: WorldRect, side: ScreenSide, share: f64) -> f64 {
        let width = self.object_size.width;
        let inside = width * share - width / 2.0 - EDGE_GAP * (1.0 - share / PEEK_SHARE);
        match side {
            ScreenSide::Left => display.min_x() + inside,
            ScreenSide::Right => display.max_x() - inside,
        }
    }

    /// A video everywhere, and either a display on both sides or a window that
    /// is only maximised: it sleeps in a corner, chosen the way it is without a
    /// capture, because every spot is on the video and the capture cannot tell
    /// them apart. Beside an agent it keeps working, and goes to the corner as
    /// it goes anywhere else.
    pub(super) fn is_cornered(&self) -> bool {
        self.away.is_none()
            && self.is_roaming_enabled
            && !self.activity.is_watching_window()
            && self.filled_display().is_some_and(|display| {
                !self.video.covers_display() || self.way_out(display).is_none()
            })
    }

    pub(super) fn update_cornered(&mut self, now: f64) {
        let is_cornered = self.is_cornered();
        if is_cornered && !self.was_cornered {
            // Asleep in the middle of the picture is where this found it.
            self.cancel_rest_for_activity(now);
            self.rest_retry_at = now;
        }
        self.was_cornered = is_cornered;
    }

    /// Runs the pet while it is on its way out, out, or on its way back.
    /// Returns whether it did, in which case nothing else moves it this tick.
    pub(super) fn update_away(&mut self, now: f64, delta_time: f64, hand_is_near: bool) -> bool {
        if self.away.is_none() && !self.leave_for_video(now, hand_is_near) {
            return false;
        }
        let Some(mut away) = self.away else { return false };
        let is_over = !self.video.is_still_there() || self.has_room_beside_video;
        away.over_since = if is_over { away.over_since.or(Some(now)) } else { None };
        away.was_film = self.video.is_film() || away.was_film && is_over;
        let wait = if away.has_been_left(self.video.is_film()) { LEFT_SECONDS } else { OVER_SECONDS };
        let has_settled = away.over_since.is_some_and(|since| now - since >= wait);

        // A step that ends in a run starts it on the same tick: a tick of
        // standing in between is a picture of its own.
        match away.step {
            Step::Noticing { until } if now >= until && !is_over => {
                away.step = Step::RunningOut;
            }
            // It was looking in when the film ended. Over a video is no way
            // in, so then it goes out once more and comes from somewhere else.
            Step::Peeking { until }
                if now >= until
                    && (away.is_returning || has_settled && self.has_way_in(&away)) =>
            {
                away.step = Step::RunningIn;
            }
            _ => {}
        }

        match away.step {
            Step::Noticing { .. } => {
                self.movement.cancel_route(false);
                self.movement.update_route(delta_time);
                if is_over {
                    // Gone before the pet was: it never left.
                    self.come_back(now);
                    return true;
                }
            }
            Step::RunningOut => {
                // Aimed well past the edge, so it is still at full speed when
                // the last of it goes. Slowing down there reads as slinking.
                let position = self.movement.position();
                let out = self.x_showing(away.display, away.side, 0.0);
                let (beyond, is_out) = match away.side {
                    ScreenSide::Left => (out - BRAKING_ROOM, position.x <= out),
                    ScreenSide::Right => (out + BRAKING_ROOM, position.x >= out),
                };
                self.run_to(WorldPoint::new(beyond, position.y), now, delta_time);
                if is_out {
                    self.behavior.handle(BehaviorInput::Arrived, now);
                    away.step = Step::OutOfSight { until: now + OUT_OF_SIGHT_SECONDS };
                }
            }
            Step::OutOfSight { until } => {
                self.stand_at_edge(&away, 0.0);
                if now >= until {
                    away.is_returning = has_settled;
                    self.turn_to_a_way_in(&mut away);
                    away.step = Step::SlidingIn { since: now };
                }
            }
            Step::SlidingIn { since } => {
                let progress = (now - since) / SLIDE_IN_SECONDS;
                self.stand_at_edge(&away, PEEK_SHARE * eased(progress));
                if progress >= 1.0 {
                    let look = if away.is_returning { LAST_PEEK_SECONDS } else { PEEK_SECONDS };
                    away.step = Step::Peeking { until: now + look };
                }
            }
            Step::Peeking { until } => {
                self.stand_at_edge(&away, PEEK_SHARE);
                if now >= until && (has_settled || !self.activity.is_agent_waiting()) {
                    away.step = Step::SlidingOut { since: now };
                }
            }
            Step::SlidingOut { since } => {
                let progress = (now - since) / SLIDE_OUT_SECONDS;
                self.stand_at_edge(&away, PEEK_SHARE * (1.0 - eased(progress)));
                if progress >= 1.0 {
                    away.step = Step::Hidden;
                }
            }
            Step::Hidden => {
                self.stand_at_edge(&away, 0.0);
                if has_settled || self.activity.is_agent_waiting() {
                    away.is_returning = has_settled;
                    self.turn_to_a_way_in(&mut away);
                    away.step = Step::SlidingIn { since: now };
                }
            }
            Step::RunningIn => {
                let destination = match self.movement.destination() {
                    Some(destination) if self.movement.has_route() => destination,
                    _ => self.way_back(&away),
                };
                if self.run_to(destination, now, delta_time) {
                    self.come_back(now);
                    self.persist_position = true;
                    return true;
                }
            }
        }
        self.away = Some(away);
        self.record("away", away.describe());
        self.request_luminance_while_away(&away);
        true
    }

    /// Notices the video, if there is one to notice and the pet is free to.
    fn leave_for_video(&mut self, now: f64, hand_is_near: bool) -> bool {
        if self.is_hidden || !self.is_roaming_enabled || hand_is_near || now < self.away_after {
            return false;
        }
        let Some((display, side)) = self
            .filled_display()
            .filter(|_| self.video.covers_display())
            .and_then(|display| self.way_out(display).map(|side| (display.frame, side)))
        else {
            return false;
        };
        if self.behavior.state().is_resting() {
            // Up first, stretch and all. It is noticed again once it stands.
            self.cancel_rest_for_activity(now);
            return false;
        }
        let is_busy = self.is_waking()
            || self.is_evade_transitioning
            || self.crossing_clear.is_some()
            || now < self.landing_until
            || matches!(
                self.behavior.state(),
                BehaviorState::Caught
                    | BehaviorState::Dragged
                    | BehaviorState::Dropped
                    | BehaviorState::Celebrate
                    | BehaviorState::Sad
                    | BehaviorState::Greet
                    | BehaviorState::Spark
                    | BehaviorState::Thrown
                    | BehaviorState::Dizzy
            );
        if is_busy {
            return false;
        }
        // The seat goes with it: when it is back, everything is decided anew.
        self.placement.let_go();
        self.escape_route_active = false;
        self.effects.clear();
        self.movement.cancel_route(false);
        self.behavior.handle(BehaviorInput::Reaction(CompanionReaction::Spark), now);
        self.away = Some(Away {
            display,
            side,
            home: self.movement.position(),
            step: Step::Noticing { until: now + SPARK },
            is_returning: false,
            over_since: None,
            was_film: self.video.is_film(),
        });
        true
    }

    /// True once there. The walking frames are only worn while it moves.
    fn run_to(&mut self, destination: WorldPoint, now: f64, delta_time: f64) -> bool {
        let speed = self.walking_speed() * RUN_SCALE;
        self.movement.set_maximum_speed(speed);
        if !self.movement.has_route() {
            self.movement.set_route(vec![destination]);
            // Off at a run, not working up to one.
            let heading = destination.vector_from(self.movement.position()).normalized();
            self.movement.set_velocity(heading.scaled(speed));
        }
        if self.behavior.state() != BehaviorState::Wander {
            self.behavior.handle(BehaviorInput::Reaction(CompanionReaction::Calm), now);
            self.behavior.handle(BehaviorInput::BeginWander, now);
        }
        if self.movement.update_route(delta_time).reached_destination {
            self.behavior.handle(BehaviorInput::Arrived, now);
            return true;
        }
        false
    }

    fn stand_at_edge(&mut self, away: &Away, share: f64) {
        let y = self.movement.position().y;
        self.movement.cancel_route(true);
        self.movement
            .teleport(WorldPoint::new(self.x_showing(away.display, away.side, share), y), true);
    }

    /// The display the pet left, as it is now.
    fn inside(&self, away: &Away) -> Option<Inside<'_>> {
        let display = self.displays.iter().find(|display| display.frame == away.display)?;
        let usable = placement_frame(display, &self.displays);
        let safe = usable.inset_by(self.object_size.width / 2.0, self.object_size.height / 2.0);
        const COLUMNS: usize = 13;
        const ROWS: usize = 9;
        let field = self.luminance.as_ref().filter(|field| field.bounds == away.display);
        Some(Inside {
            display: away.display,
            usable,
            map: field.map(crate::clearance::ClearanceMap::new),
            video: self.video_area.as_deref().filter(|_| self.video.bounds() == Some(away.display)),
            places: (0..COLUMNS * ROWS)
                .map(|index| {
                    WorldPoint::new(
                        safe.min_x()
                            + safe.size.width * (index % COLUMNS) as f64 / (COLUMNS - 1) as f64,
                        safe.min_y()
                            + safe.size.height * (index / COLUMNS) as f64 / (ROWS - 1) as f64,
                    )
                })
                .collect(),
        })
    }

    fn straight_in(&self, inside: &Inside, side: ScreenSide, y: f64) -> WorldPoint {
        let depth = swift_min(self.object_size.width * RETURN_DEPTH, inside.display.size.width / 2.0);
        let x = match side {
            ScreenSide::Left => inside.display.min_x() + depth,
            ScreenSide::Right => inside.display.max_x() - depth,
        };
        inside.usable.clamped_center(WorldPoint::new(x, y), self.object_size)
    }

    /// Somewhere clear, as near the way in as there is. The next stroll starts
    /// from there. None when there is no such place, or a video is in the way
    /// of it.
    fn way_in(&self, inside: &Inside, side: ScreenSide, from: WorldPoint) -> Option<WorldPoint> {
        let is_open = |point: &WorldPoint| {
            inside.map.as_ref().is_none_or(|map| {
                map.distance(*point, self.object_size).is_some_and(|distance| distance >= 0.0)
            }) && inside.video.is_none_or(|video| !video.is_crossed(from, *point, self.object_size))
        };
        let straight_in = self.straight_in(inside, side, from.y);
        if is_open(&straight_in) {
            return Some(straight_in);
        }
        let open: Vec<WorldPoint> = inside.places.iter().filter(|place| is_open(place)).copied().collect();
        crate::world::first_minimum(&open, |point| point.distance(from)).copied()
    }

    /// Nobody can see which side it is on, or how high, so it comes back where
    /// the window that was left is not: over a video is no way in.
    fn turn_to_a_way_in(&mut self, away: &mut Away) {
        if !away.is_returning {
            return;
        }
        let here = self.movement.position();
        let found = self.inside(away).and_then(|inside| {
            let mut heights = vec![here.y];
            let rows = inside.places.iter().map(|place| place.y);
            heights.extend(rows.filter(|y| (y - here.y).abs() > 1.0));
            heights.sort_by(|a, b| (a - here.y).abs().total_cmp(&(b - here.y).abs()));
            heights.dedup();
            let sides = match away.side {
                ScreenSide::Left => [ScreenSide::Left, ScreenSide::Right],
                ScreenSide::Right => [ScreenSide::Right, ScreenSide::Left],
            };
            sides.into_iter().find_map(|side| {
                let at = |share: f64, y: f64| {
                    WorldPoint::new(self.x_showing(away.display, side, share), y)
                };
                // It looks in from there first, and starts from where it looks.
                heights.iter().copied().find(|y| {
                    let (out, face) = (at(0.0, *y), at(PEEK_SHARE, *y));
                    self.is_out_of_sight(away.display, side, *y)
                        && inside.video.is_none_or(|video| !video.is_crossed(out, face, self.object_size))
                        && self.way_in(&inside, side, face).is_some()
                }).map(|y| (side, y))
            })
        });
        if let Some((side, y)) = found {
            away.side = side;
            self.movement.teleport(WorldPoint::new(self.x_showing(away.display, side, 0.0), y), true);
        }
    }

    fn has_way_in(&self, away: &Away) -> bool {
        self.inside(away).is_none_or(|inside| {
            self.way_in(&inside, away.side, self.movement.position()).is_some()
        })
    }

    fn way_back(&self, away: &Away) -> WorldPoint {
        let position = self.movement.position();
        let Some(inside) = self.inside(away) else {
            return self.world.clamp(away.home, self.object_size);
        };
        self.way_in(&inside, away.side, position)
            .unwrap_or_else(|| self.straight_in(&inside, away.side, position.y))
    }

    fn come_back(&mut self, now: f64) {
        self.away = None;
        self.movement.cancel_route(false);
        self.next_wander_at = now + 2.0;
        self.record("away", "back");
    }

    /// Only the display the pet left. An agent's window on another one would
    /// have the shell look there, and the film would be forgotten for it.
    fn request_luminance_while_away(&mut self, away: &Away) {
        if self.is_hidden {
            return;
        }
        // Coming in is decided on what is there now, not on the window halfway
        // to its new size.
        let is_leaving_film = away.over_since.is_some() && away.has_been_left(self.video.is_film());
        let interval = if self.playback.has_changed || is_leaving_film {
            SECOND_LOOK_INTERVAL
        } else {
            RESTING_LUMINANCE_REFRESH_INTERVAL
        };
        self.luminance_requests.push(LuminanceRequest { region: away.display, interval });
    }

    /// The hand has it now, wherever it was, and it does not run off again the
    /// moment it lands.
    pub(super) fn is_in_hand(&mut self) {
        self.away = None;
    }

    pub(super) fn was_put_down(&mut self, now: f64) {
        self.away_after = now + AFTER_HAND_SECONDS;
    }

    /// Unhidden from the menu while out of sight: one look in, or turning it
    /// back on would show nothing at all.
    pub(super) fn show_face(&mut self) {
        if let Some(away) = &mut self.away {
            if matches!(away.step, Step::Hidden | Step::SlidingOut { .. }) {
                away.step = Step::OutOfSight { until: f64::NEG_INFINITY };
            }
        }
    }

    /// The desk changed while it was out. It stays out if its display is still
    /// there and still ends where the pet is standing.
    pub(super) fn stays_away_on(&self, displays: &[DisplaySnapshot]) -> bool {
        self.away.is_some_and(|away| {
            let out = WorldRect::new(
                self.x_showing(away.display, away.side, 0.0) - self.object_size.width / 2.0,
                self.movement.position().y - self.object_size.height / 2.0,
                self.object_size.width,
                self.object_size.height,
            );
            displays.iter().any(|display| display.frame == away.display)
                && displays.iter().all(|display| !display.frame.intersects(&out, 0.0))
        })
    }

    /// Which edge the pet is looking in at, if it is. The shell shows it
    /// standing, turned to the screen: the last frame of the walk away from
    /// that edge.
    pub(super) fn peeking_from(&self) -> Option<ScreenSide> {
        self.away.and_then(|away| match away.step {
            Step::SlidingIn { .. } | Step::Peeking { .. } | Step::SlidingOut { .. } => {
                Some(away.side)
            }
            _ => None,
        })
    }

    pub(super) fn running_scale(&self) -> f64 {
        match self.away.map(|away| away.step) {
            Some(Step::RunningOut | Step::RunningIn) => RUN_SCALE,
            None if self.is_on_video() => RUN_SCALE,
            _ => 1.0,
        }
    }

    pub(super) fn is_on_video(&self) -> bool {
        self.video_area
            .as_ref()
            .is_some_and(|video| video.is_under(self.movement.position(), self.object_size))
    }

    /// How fast it walks where it is: it hurries over a video.
    pub(super) fn pace(&self) -> f64 {
        self.walking_speed() * self.running_scale()
    }
}

impl Away {
    fn has_been_left(&self, is_film: bool) -> bool {
        self.was_film && !is_film
    }

    pub(super) fn tick_interval(&self) -> f64 {
        match self.step {
            Step::RunningOut | Step::RunningIn => 1.0 / 60.0,
            Step::SlidingIn { .. } | Step::SlidingOut { .. } => 1.0 / 60.0,
            Step::Noticing { .. } | Step::OutOfSight { .. } => 1.0 / 30.0,
            Step::Peeking { .. } => 1.0 / 12.0,
            Step::Hidden => 1.0 / 2.0,
        }
    }

    /// What the pet is doing, and not why: the log says nothing about what is
    /// on the screen.
    fn describe(&self) -> &'static str {
        match (self.step, self.side) {
            (Step::Noticing { .. }, _) => "nowhere to stand",
            (Step::RunningOut, ScreenSide::Left) => "running out, left",
            (Step::RunningOut, ScreenSide::Right) => "running out, right",
            (Step::OutOfSight { .. } | Step::Hidden, _) => "out of sight",
            (Step::SlidingIn { .. } | Step::Peeking { .. } | Step::SlidingOut { .. }, _) => "peeking",
            (Step::RunningIn, _) => "running in",
        }
    }
}

/// Starts and ends still.
fn eased(progress: f64) -> f64 {
    let t = crate::geometry::clamped(progress, 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
