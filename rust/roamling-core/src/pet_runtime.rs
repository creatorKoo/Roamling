// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! The tick body, ported from `Sources/RoamlingEngine/RoamlingRuntime.swift`.
//!
//! Everything the pet decides, in one object: where it walks, when it evades,
//! when it sits down, what it wears. The runtime around it keeps only the parts
//! that are not decisions -- the timer, the defaults, the diagnostics file, the
//! agent subscriptions and the sprite sheet.
//!
//! This is the unit a second shell needs. `docs/history/windows.md` unit 6c: a Rust
//! Windows shell has nothing to call until the orchestrator is here, because
//! Rust cannot call Swift.
//!
//! It answers in values rather than reaching for anything. Two questions have
//! to go back out mid-tick -- whether to pay for an accessibility round trip,
//! and whether to ask for a screen capture -- so the tick is two calls with the
//! platform's answer in between.

mod away;
mod evade;
mod greeting;
mod holding;
mod music;
mod names;
mod rest;
mod roaming;
mod throwing;

#[cfg(test)]
mod avoidance_off_tests;
#[cfg(test)]
mod away_tests;
#[cfg(test)]
mod greeting_tests;
#[cfg(test)]
mod hidden_tests;
#[cfg(test)]
mod moment_tests;
#[cfg(test)]
mod movement_policy_tests;
#[cfg(test)]
mod music_tests;
#[cfg(test)]
mod parked_cursor_tests;
#[cfg(test)]
mod rest_tests;
#[cfg(test)]
mod restart_tests;
#[cfg(test)]
mod roaming_style_tests;
#[cfg(test)]
mod throwing_tests;
#[cfg(test)]
mod unplugged_tests;
#[cfg(test)]
mod walk_cut_short_tests;

use away::Playback;
pub use away::ScreenSide;
use names::{describe, proximity_name, state_name};

use crate::activity::{CompanionEvent, CompanionReaction};
use crate::activity_director::{ActivityDirector, ActivityEffect, DeskAccess};
use crate::behavior::BehaviorController;
use crate::behavior::{BehaviorInput, BehaviorState};
use crate::capability::{capability_for, PetCapability};
use crate::display_policy::{crossing, placement_frame, placement_world};
use crate::emptiness::LuminanceField;
use crate::geometry::{clamped, swift_max, swift_min, WorldPoint, WorldRect, WorldSize, WorldVector};
use crate::movement::{MovementConfiguration, MovementController};
use crate::placement::{
    PetSituation, PlacementConfiguration, PlacementDirector, PlacementIntent, PlacementPolicy,
    PlacementTravelReason, RestPhase,
};
use crate::pointer::{PointerDecision, PointerInteractionModel, PointerProximity};
use crate::source_state::StateDeclaration;
use crate::topology::DisplayTopology;
use crate::tuning::RuntimeTuning;
use crate::video::{ScreenMotion, VideoArea, VideoMemory};
use crate::world::{DesktopWorldSnapshot, DisplaySnapshot, FocusSnapshot, LocationHint};

/// How long the pet dozes before the capture is asked for again.
const LUMINANCE_REFRESH_INTERVAL: f64 = 3.0;
const RESTING_LUMINANCE_REFRESH_INTERVAL: f64 = 6.0;
const ROAMING_LUMINANCE_REFRESH_INTERVAL: f64 = 6.0;
/// One look at a screen that may be a video is not enough to act on, and the
/// next ordinary one is seconds away.
const SECOND_LOOK_INTERVAL: f64 = 1.0;
const FOCUS_REFRESH_INTERVAL: f64 = 0.5;
const WANDER_CANDIDATE_COUNT: usize = 6;
/// A thoughtful head tilt: the built-in 1.01 s waiting loop takes 2.02 s.
const HEAD_TILT_BASE_RATE: f64 = 0.5;
const PETTING_MAX_RATE: f64 = 2.5;
/// Ignore tiny hand jitter; a deliberate stroke reaches the upper cadence.
const PETTING_SPEED_DEAD_ZONE: f64 = 20.0;
const PETTING_FULL_SPEED: f64 = 400.0;
const PETTING_RESPONSE_SECONDS: f64 = 0.12;
const PETTING_SETTLE_SECONDS: f64 = 0.30;

/// The footprint the walking speed is tuned for: every shell's pet at 1x.
const WALKING_BASE_WIDTH: f64 = 96.0;
/// The slowest a shrunken pet walks, as a share of the tuned speed. Below this
/// a phone pet at 0.1x would crawl a 300 dp stroll for twenty seconds of
/// 60 Hz ticks; a speck that size cannot show its feet sliding anyway.
const WALKING_SCALE_FLOOR: f64 = 0.4;

/// Sitting and waking are authored pacing rather than a preference, so only the
/// idle threshold is tunable. Ported from `RestConfiguration`.
const SITTING_DURATION: f64 = 2.4;
/// The wake and the stretch, then the same 0.8 s of stillness there was when
/// the two together took 1.7 s and this was 2.5.
const WAKE_WANDER_DELAY: f64 = crate::behavior::timing::WAKE
    + crate::behavior::timing::FULL_STRETCH
    + 0.8;

/// The pet's aimlessness, made repeatable.
///
/// Deliberately the same xorshift the recorded session was captured with, down
/// to the modulus: the port is proved by replaying that session, and a
/// different sequence would only prove that both implementations are random.
#[derive(Debug, Clone, Copy)]
pub struct Aimlessness {
    seed: u64,
    draws: u64,
}

impl Aimlessness {
    /// A zero seed makes xorshift produce nothing but zeros, so it is refused
    /// rather than silently turning the pet metronomic.
    pub fn new(seed: u64) -> Self {
        Self {
            seed: if seed == 0 {
                0x2545_F491_4F6C_DD1D
            } else {
                seed
            },
            draws: 0,
        }
    }

    pub fn draws(&self) -> u64 {
        self.draws
    }

    pub fn unit(&mut self) -> f64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.draws += 1;
        (self.seed % 1_000_000) as f64 / 1_000_000.0
    }

    /// A draw turned into an index. The clamp is spelled out because a 1.0
    /// would step off the end of the array.
    fn index(&mut self, count: usize) -> usize {
        if count == 0 {
            return 0;
        }
        let raw = (self.unit() * count as f64) as i64;
        raw.clamp(0, count as i64 - 1) as usize
    }
}

/// Where a stroll may go, by the shape of the screen the pet lives on.
///
/// A desktop has a floor -- the taskbar or the Dock -- and the desktop rule
/// keeps most strolls along it. A phone held upright has none, and the same
/// rule turned its tall, narrow screen into long climbs up and down
/// (`docs/walk-sound-colour-design.md` 1.1). The shell says which one it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RoamingStyle {
    #[default]
    Desktop,
    Handheld,
}

/// What the platform gathered for this tick.
#[derive(Debug, Clone)]
pub struct TickInput {
    pub now: f64,
    pub pointer: WorldPoint,
    pub primary_button_down: bool,
    pub user_idle_duration: f64,
    /// True when the capture permission is granted, which is a different thing
    /// from having a capture: a seat chosen blind is re-decided when one lands.
    pub capture_authorized: bool,
    pub focus_authorized: bool,
    /// Whether the caller actually paid for the query this tick. A query that
    /// came back empty is not the same as no query: it still resets the clock
    /// on the next one.
    pub did_query_focus: bool,
    pub queried_focus: Option<FocusSnapshot>,
    /// Whether the cursor is inside the pet's hit region. Only the platform
    /// knows how big that is once the panel has scaled it.
    pub pointer_is_over_pet: bool,
    /// The user is holding the affection key -- left Command on macOS, left
    /// Control on Windows. A cursor that comes close while it is held is a
    /// hand, not a threat: the pet watches it instead of stepping away, and
    /// once the hand is on it, sits up for it. Catching still works, since a
    /// hand can also pick the pet up.
    pub affection_held: bool,
}

/// A capture the runtime would like, near a region it cares about. The caller
/// owns the permission, the task and the throttle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LuminanceRequest {
    pub region: WorldRect,
    pub interval: f64,
}

/// What the platform must do about this tick.
#[derive(Debug, Clone)]
pub struct TickOutput {
    /// The clamped step this tick advanced by. The caller drives the animation
    /// player with it, scaled by `locomotion_rate`.
    pub delta_time: f64,
    pub position: WorldPoint,
    pub state: BehaviorState,
    pub capability: PetCapability,
    /// Only while the pet is looking at the cursor; nil turns the head back.
    pub look_direction_degrees: Option<f64>,
    /// A multiple of the authored cadence, for the animation player.
    pub locomotion_rate: f64,
    pub interaction_enabled: bool,
    /// The pet is looking in from off the screen, at this edge. Shown as the
    /// last frame of the walk away from that edge -- standing, turned to the
    /// screen -- in place of `capability`.
    pub peeking_from: Option<ScreenSide>,
    pub luminance_requests: Vec<LuminanceRequest>,
    pub diagnostics: Vec<(String, String)>,
    /// The pet came to rest somewhere worth remembering across launches.
    pub persist_position: bool,
}

/// What a click or a drag did.
#[derive(Debug, Clone)]
pub struct InteractionOutput {
    pub position: WorldPoint,
    pub capability: PetCapability,
    pub look_direction_degrees: Option<f64>,
    /// Absent leaves the panel's ownership alone.
    pub set_interaction_enabled: Option<bool>,
    pub render: bool,
    /// The click reaction needs a fast beat to play out; the caller reschedules.
    pub reschedule_after: Option<f64>,
    pub persist_position: bool,
}

pub struct PetRuntime {
    movement: MovementController,
    behavior: BehaviorController,
    pointer_model: PointerInteractionModel,
    placement: PlacementDirector,
    activity: ActivityDirector,
    tuning: RuntimeTuning,
    rng: Aimlessness,

    displays: Vec<DisplaySnapshot>,
    world: DesktopWorldSnapshot,
    /// What the scorers read. Where a video is, it says content.
    luminance: Option<LuminanceField>,
    video: VideoMemory,
    /// Where it is, for as long as there is one.
    video_area: Option<std::sync::Arc<VideoArea>>,
    /// A clear spot is left on its display, and one that at least is not on it.
    has_room_beside_video: bool,
    has_place_off_video: bool,
    /// The walk under way is the one that takes the pet off it.
    is_leaving_video: bool,
    playback: Playback,
    away: Option<away::Away>,
    away_after: f64,
    was_cornered: bool,
    cached_focus: Option<FocusSnapshot>,
    focus_queried_at: f64,
    object_size: WorldSize,
    roaming_style: RoamingStyle,

    is_roaming_enabled: bool,
    is_pointer_avoidance_enabled: bool,
    are_interactions_enabled: bool,
    is_hidden: bool,

    last_tick_at: Option<f64>,
    next_wander_at: f64,
    approach_hold_until: f64,
    caught_animation_until: f64,
    click_reaction_until: f64,
    /// How long the pet is allowed to land for before it notices the cursor.
    ///
    /// The cursor is on top of the pet the instant it is dropped, because that
    /// is where it was put down -- so proximity there is a by-product of the
    /// gesture, not a signal. Without this the pointer input arrives on the
    /// very next tick and `Dropped` never survives one, which made the landing
    /// animation unreachable by construction: a 0.84 s state and an authored
    /// 0.50 s track that nobody had ever seen. `docs/behavior-flow.md` 7.
    landing_until: f64,
    is_click_reaction_pending: bool,
    is_dragging: bool,
    drag_offset: WorldVector,
    /// Where the hand has just been, and what became of it when it let go.
    grip: throwing::Grip,
    flight: Option<throwing::Flight>,
    last_pointer_decision: Option<PointerDecision>,
    is_evade_transitioning: bool,
    /// The current walk is one the pet owes the user: it is standing on their
    /// work and leaving. Cleared as soon as the route is gone, however it went.
    escape_route_active: bool,
    /// Once at a shared edge, keep walking until the whole pet is inside.
    crossing_clear: Option<WorldPoint>,
    /// The affection key is held and the cursor is on the pet: see `TickInput`.
    is_petted: bool,
    petting_animation_rate: f64,
    effects: crate::effects::EffectSystem,
    rest_retry_at: f64,
    caught_transition_duration: f64,
    dragged_cycle_duration: f64,
    /// A phone's morning greeting in progress (R32); never set on a desktop.
    morning: Option<greeting::MorningGreeting>,
    music: music::Music,

    diagnostics: Vec<(String, String)>,
    luminance_requests: Vec<LuminanceRequest>,
    persist_position: bool,
}

impl PetRuntime {
    pub fn new(position: WorldPoint, tuning: RuntimeTuning, seed: u64) -> Self {
        Self {
            movement: MovementController::new(
                position,
                WorldVector::ZERO,
                MovementConfiguration::new(tuning.walking_speed, 90.0, 115.0, 1.5),
            ),
            behavior: BehaviorController::default()
                .with_stretch_duration(crate::behavior::timing::FULL_STRETCH),
            pointer_model: PointerInteractionModel::new(tuning.pointer_configuration()),
            placement: PlacementDirector::new(
                PlacementPolicy::ClearOfContent,
                PlacementConfiguration::default(),
            ),
            activity: ActivityDirector::default()
                .keeping_pending_current()
                .resuming_after_approval()
                .dropping_arrival_on_setback(),
            tuning,
            rng: Aimlessness::new(seed),
            displays: Vec::new(),
            world: DesktopWorldSnapshot::new(Vec::new(), Vec::new()),
            luminance: None,
            video: VideoMemory::default(),
            video_area: None,
            has_room_beside_video: true,
            has_place_off_video: true,
            is_leaving_video: false,
            playback: Playback::default(),
            away: None,
            away_after: f64::NEG_INFINITY,
            was_cornered: false,
            cached_focus: None,
            focus_queried_at: f64::NEG_INFINITY,
            object_size: WorldSize::new(96.0, 104.0),
            roaming_style: RoamingStyle::Desktop,
            is_roaming_enabled: true,
            is_pointer_avoidance_enabled: true,
            are_interactions_enabled: true,
            is_hidden: false,
            last_tick_at: None,
            next_wander_at: 0.0,
            approach_hold_until: 0.0,
            caught_animation_until: 0.0,
            click_reaction_until: 0.0,
            landing_until: 0.0,
            is_click_reaction_pending: false,
            is_dragging: false,
            drag_offset: WorldVector::ZERO,
            grip: throwing::Grip::default(),
            flight: None,
            last_pointer_decision: None,
            is_evade_transitioning: false,
            escape_route_active: false,
            crossing_clear: None,
            is_petted: false,
            petting_animation_rate: HEAD_TILT_BASE_RATE,
            effects: crate::effects::EffectSystem::default(),
            rest_retry_at: 0.0,
            caught_transition_duration: 0.0,
            dragged_cycle_duration: 0.4,
            morning: None,
            music: music::Music::default(),
            diagnostics: Vec::new(),
            luminance_requests: Vec::new(),
            persist_position: false,
        }
    }

    // ------------------------------------------------------------- accessors

    pub fn position(&self) -> WorldPoint {
        self.movement.position()
    }

    /// Where a new launch should put the pet: where it stands, or where it
    /// stood before it went off the screen.
    pub fn resting_place(&self) -> WorldPoint {
        self.away.map_or(self.movement.position(), |away| away.home)
    }

    pub fn state(&self) -> BehaviorState {
        self.behavior.state()
    }

    pub fn is_placement_travelling(&self) -> bool {
        self.placement.is_travelling()
    }

    pub fn is_watching_window(&self) -> bool {
        self.activity.is_watching_window()
    }

    pub fn active_source_id(&self) -> Option<&str> {
        self.activity.active_source_id()
    }

    /// Whether the shell may restart the process now, to put a new version in
    /// place, without the user seeing more than a blink. Not while hidden: a
    /// fresh launch always shows the pet (`docs/hiding.md`), and for the same
    /// reason not while it is keeping off a film. Not while an agent
    /// or a working app holds it, not while it is doing anything but standing,
    /// and not while a hand is on its way. `docs/windows.md` "자동 업데이트".
    pub fn is_quiet_for_restart(&self, now: f64) -> bool {
        !self.is_hidden
            && self.away.is_none()
            && self.activity.active_source_id().is_none()
            && self.behavior.state() == BehaviorState::Idle
            && now > self.approach_hold_until
    }

    pub fn draws(&self) -> u64 {
        self.rng.draws()
    }

    pub fn tuning(&self) -> RuntimeTuning {
        self.tuning
    }

    /// Geometry for the independent, click-through decoration layer.
    pub fn effect_frames(&self) -> Vec<crate::effects::EffectFrame> {
        self.effects.frames()
    }

    /// Effects can raise a slow display cadence, never lower a fast one.
    pub fn preferred_tick_interval(&self, now: f64) -> f64 {
        if now <= self.approach_hold_until {
            return 1.0 / 60.0;
        }
        if let Some(away) = &self.away {
            return away.tick_interval();
        }
        let interval: f64 = match self.behavior.state() {
            BehaviorState::Wander
            | BehaviorState::EvadePointer
            | BehaviorState::FindSleepSpot
            | BehaviorState::TravelToInterest
            | BehaviorState::Thrown => 1.0 / 60.0,
            BehaviorState::Caught
            | BehaviorState::Dragged
            | BehaviorState::Dropped
            | BehaviorState::Wake
            | BehaviorState::Stretch
            | BehaviorState::Celebrate
            | BehaviorState::Greet
            | BehaviorState::Dizzy
            | BehaviorState::Nod => 1.0 / 30.0,
            BehaviorState::LookAtPointer => 1.0 / 16.0,
            BehaviorState::Sleep => 1.0 / 2.0,
            _ => 1.0 / 12.0,
        };
        // A morning greeting gets up on time rather than on the next of the
        // sleeper's slow ticks.
        let interval = match self.morning {
            Some(greeting::MorningGreeting::Asleep { until }) => {
                interval.min((until - now).max(1.0 / 60.0))
            }
            _ => interval,
        };
        if self.effects.is_active() { interval.min(1.0 / 30.0) } else { interval }
    }

    // --------------------------------------------------------------- setters

    pub fn set_displays(&mut self, displays: Vec<DisplaySnapshot>) {
        if self.displays != displays {
            self.crossing_clear = None;
        }
        self.displays = displays.clone();
        self.world = DesktopWorldSnapshot::new(displays, Vec::new());
    }

    /// macOS hands the current field over on every tick and Windows only when
    /// a capture lands, so "set" does not mean "new". Only a field that differs
    /// drops the rest-spot verdict; the same field at the same spot has the
    /// same answer, and a sleeping pet was recomputing it on every tick.
    pub fn set_luminance(&mut self, field: Option<LuminanceField>) {
        self.video = VideoMemory::default();
        self.video_area = None;
        self.has_room_beside_video = true;
        self.has_place_off_video = true;
        self.replace_luminance(field);
    }

    fn replace_luminance(&mut self, field: Option<LuminanceField>) {
        if self.luminance != field {
            self.placement.forget_rest_check();
        }
        self.luminance = field;
    }

    pub fn set_object_size(&mut self, size: WorldSize) {
        self.object_size = size;
    }

    /// The shell's answer to "is there a floor". Only where strolls go
    /// changes; how often and how fast stay with the tuning.
    pub fn set_roaming_style(&mut self, style: RoamingStyle) {
        if self.roaming_style != style {
            self.record("roaming", &format!("style {style:?}"));
        }
        self.roaming_style = style;
    }

    /// The speed a walk travels at for this footprint.
    ///
    /// The drawn gait covers ground in proportion to the drawn body, and its
    /// playback rate is not touched (`tuning.rs` `locomotion_animation_rate`).
    /// So a pet shown at 0.65x has to travel at 0.65x for the same cycle to
    /// read as the same walk -- at the tuned 160 it covered 2.7 body widths a
    /// cycle where 1x covers 1.8 (`docs/walk-sound-colour-design.md` 3.1).
    /// At 96 wide this is exactly the tuned speed, so a pet at 1x, and the
    /// recorded session, walk as they always did. Evading is left alone: it
    /// has to clear the cursor whatever the size.
    fn walking_speed(&self) -> f64 {
        let scale = (self.object_size.width / WALKING_BASE_WIDTH).max(WALKING_SCALE_FLOOR);
        if scale.is_finite() {
            self.tuning.walking_speed * scale
        } else {
            self.tuning.walking_speed
        }
    }

    pub fn set_flags(&mut self, roaming: bool, avoidance: bool, interactions: bool) {
        self.is_roaming_enabled = roaming;
        self.is_pointer_avoidance_enabled = avoidance;
        self.are_interactions_enabled = interactions;
    }

    /// Turning roaming off stops the walk in progress; turning it back on
    /// gives the pet a moment before it sets off, so the menu item does not
    /// read as a launch button.
    pub fn set_roaming_enabled(&mut self, enabled: bool, now: f64) {
        let changed = self.is_roaming_enabled != enabled;
        self.is_roaming_enabled = enabled;
        if !enabled {
            self.abandon_walk(false, now);
            self.next_wander_at = f64::INFINITY;
        } else if changed {
            self.next_wander_at = now + 0.8;
        }
    }

    /// A pet mid-way through an escape across a display seam has to be let go
    /// of, or it finishes a journey the user just turned off.
    pub fn set_pointer_avoidance_enabled(&mut self, enabled: bool) {
        self.is_pointer_avoidance_enabled = enabled;
        if !enabled && self.is_evade_transitioning {
            self.is_evade_transitioning = false;
            self.movement.cancel_route(false);
        }
    }

    /// Returns whether the caller should release the panel: an approach
    /// reaction already under way must not survive the switch being turned off.
    pub fn set_interactions_enabled(&mut self, enabled: bool) -> bool {
        self.are_interactions_enabled = enabled;
        if !enabled {
            self.effects.clear();
            self.approach_hold_until = 0.0;
        }
        !enabled
    }

    /// Hiding is only a presentation switch: ticks, movement and activity
    /// sources stay alive. A hidden pet cannot keep or start an approach reaction, and it
    /// has no visible seat worth paying for a luminance capture to choose.
    pub fn set_hidden(&mut self, hidden: bool) {
        self.is_hidden = hidden;
        if hidden {
            self.effects.clear();
            self.approach_hold_until = 0.0;
            // Locked again before it got up: it stays curled, and the next
            // unlock wakes it the ordinary way, without a second wave.
            self.morning = None;
            self.luminance_requests.clear();
        } else {
            self.show_face();
        }
    }

    /// Frame timings the sprite sheet decides. The caught transition is capped
    /// because a pet held for a whole second reads as stuck.
    pub fn set_animation_durations(&mut self, caught: f64, dragged: f64) {
        self.caught_transition_duration = caught;
        self.dragged_cycle_duration = dragged;
    }

    /// Which track this pet celebrates with, and how long one pass takes. The
    /// shell sends it whenever the pet changes.
    ///
    /// The `waving` row is Petdex's and is paced for Petdex's 0.7 s: hold it
    /// longer and it plays again. A track the pet draws for this and nothing
    /// else has no such contract, so the state waits for it to finish, up to
    /// `FULL_CELEBRATE`.
    pub fn set_celebrate_track(&mut self, name: &str, seconds: f64) {
        self.behavior.set_celebrate_duration(gesture_duration(name, seconds));
    }

    /// The same for the track it says hello and goodbye with.
    pub fn set_greet_track(&mut self, name: &str, seconds: f64) {
        self.behavior.set_greet_duration(gesture_duration(name, seconds));
    }

    pub fn set_position(&mut self, position: WorldPoint) {
        self.movement.teleport(position, false);
    }

    /// Drops a click reaction that is still playing. Shutting down and
    /// swapping the sprite sheet both do this; only the swap also drops the
    /// caught pose, because its length came from the sheet being replaced.
    pub fn clear_click_reaction(&mut self, clear_caught_transition: bool) {
        self.effects.clear();
        self.click_reaction_until = 0.0;
        self.is_click_reaction_pending = false;
        self.landing_until = 0.0;
        if clear_caught_transition {
            self.caught_animation_until = 0.0;
        }
    }

    pub fn set_next_wander_at(&mut self, timestamp: f64) {
        self.next_wander_at = timestamp;
    }

    /// The panel moved a slider. The pointer model forgets its previous sample,
    /// because a changed radius would otherwise be measured against a distance
    /// taken under the old one.
    pub fn apply_tuning(&mut self, proposed: RuntimeTuning, now: f64) {
        let pause_changed = (proposed.wander_pause - self.tuning.wander_pause).abs() > 0.001;
        self.tuning = proposed;
        self.pointer_model
            .set_configuration(proposed.pointer_configuration());
        self.pointer_model.reset();
        self.movement.set_maximum_speed(self.walking_speed());
        if pause_changed && !self.movement.has_route() && !self.behavior.state().is_in_play() {
            self.next_wander_at = now + proposed.wander_delay(0.5);
        }
    }

    /// The desk changed shape. The caller has already converted the pet's old
    /// position into the new coordinate space, because only it knows what the
    /// window server did.
    pub fn handle_display_change(
        &mut self,
        displays: Vec<DisplaySnapshot>,
        carried_position: WorldPoint,
        now: f64,
    ) -> WorldPoint {
        if self.stays_away_on(&displays) {
            self.set_displays(displays);
            return self.movement.position();
        }
        let carried_position = self.away.take().map_or(carried_position, |away| away.home);
        self.set_displays(displays);
        let clamped = self.world.clamp(carried_position, self.object_size);
        self.is_evade_transitioning = false;
        self.abandon_walk(true, now);
        self.placement.forget_travel_off(&self.world, self.object_size);
        self.movement.teleport(clamped, true);
        self.next_wander_at = now + 1.0;
        if self.flight.is_some() {
            // Its walls and its floor are gone.
            self.end_flight(now);
        }
        clamped
    }

    /// Drops the route of a stroll or a walk to something interesting, and
    /// the walk with it. Only arriving ends those states, so with the route
    /// cancelled and nothing else said the pet played its walk frames on the
    /// spot -- until the next stroll, or for as long as roaming stayed off.
    /// A phone keyboard taking the bottom of the screen mid-stroll is where it
    /// showed: the world shrinks and roaming stops together, and the pet ran in
    /// place for the whole time the user typed.
    fn abandon_walk(&mut self, stop: bool, now: f64) {
        self.movement.cancel_route(stop);
        self.behavior.handle(BehaviorInput::Arrived, now);
    }

    /// The panel resized the pet. Its footprint changed, so where it may stand
    /// changed with it.
    pub fn set_scale(&mut self, size: WorldSize) -> WorldPoint {
        self.object_size = size;
        if self.away.is_some() {
            // Off the screen on purpose; its next step fits the new size.
            return self.movement.position();
        }
        let clamped = self.world.clamp(self.movement.position(), size);
        self.movement.teleport(clamped, false);
        clamped
    }

    // --------------------------------------------------------------- the tick

    /// Everything before the platform is asked anything. Returns whether an
    /// accessibility query is worth paying for: it is a synchronous round trip,
    /// so it only runs while there is a window whose caret would move the pet.
    pub fn begin_tick(&mut self, now: f64) -> bool {
        self.diagnostics.clear();
        self.luminance_requests.clear();
        self.persist_position = false;

        self.behavior.handle(BehaviorInput::Tick, now);
        self.update_morning_greeting(now);
        if self.video.expire(now) {
            self.take_video_into_account();
        }
        let effects = self
            .activity
            .expire_states(self.desk_access(), now);
        self.apply_activity(effects, now);
        let effects = self
            .activity
            .expire_silent(self.cannot_react(), now);
        self.apply_activity(effects, now);
        // The draw happens whether or not anything is pending, because the
        // Swift original evaluated it as an argument. Moving it inside the
        // branch would shift every draw after it.
        let roll = self.rng.unit();
        let effects = self.activity.resume_pending_if_ready(
            self.behavior.state() == BehaviorState::Idle,
            self.behavior.state().is_in_play(),
            self.cannot_react(),
            roll,
            now,
        );
        self.apply_activity(effects, now);

        self.activity.is_watching_window()
            && self.away.is_none()
            && now - self.focus_queried_at >= FOCUS_REFRESH_INTERVAL
    }

    pub fn finish_tick(&mut self, input: &TickInput) -> TickOutput {
        let now = input.now;
        let delta_time = swift_min(swift_max(now - self.last_tick_at.unwrap_or(now), 0.0), 0.1);
        self.last_tick_at = Some(now);

        // The morning greeting is found asleep although the unlock that
        // brought it back is fresh input; it gets up on its own time.
        if input.user_idle_duration < 0.8
            && self.behavior.state().is_resting()
            && !self.is_morning_asleep()
            // The mouse is moved all through a film, and there is nothing to
            // get up for.
            && !self.was_cornered
        {
            self.cancel_rest_for_activity(now);
        }
        if self.behavior.state().is_held() && !input.primary_button_down {
            // The button was seen up before the shell's own word of it came.
            let is_thrown = self.is_dragging && self.throw(input.pointer, now);
            if !is_thrown
                && (!self.is_click_reaction_pending || now >= self.click_reaction_until)
            {
                self.finish_drop(now);
            }
        }

        if !self.movement.has_route() {
            self.escape_route_active = false;
            self.is_leaving_video = false;
            self.crossing_clear = None;
        }
        if self.crossing_clear.is_none() && !self.behavior.state().is_in_play() {
            if let Some((clear, route)) = crossing(
                &self.displays, self.movement.position(),
                self.movement.remaining_waypoints(), self.object_size,
            ) {
                self.crossing_clear = Some(clear);
                self.movement.set_route(route);
            }
        }

        let decision = self
            .pointer_model
            .evaluate(input.pointer, self.movement.position(), now);
        self.last_pointer_decision = Some(decision);
        // Under the affection key every close approach reads as the glance:
        // the pet stops and looks, and never evades. The catch below still
        // reads the real decision, so the hand can still pick it up.
        let is_adored = input.affection_held && decision.proximity != PointerProximity::Far;
        // Only a hand actually on the pet is petting it. Beside it, the pet
        // just watches as it would any cursor -- minus the stepping away.
        let was_petted = self.is_petted;
        self.is_petted = is_adored && input.pointer_is_over_pet;
        if self.is_petted && was_petted {
            let motion = ((decision.kinematics.speed - PETTING_SPEED_DEAD_ZONE)
                / (PETTING_FULL_SPEED - PETTING_SPEED_DEAD_ZONE)).clamp(0.0, 1.0);
            let target = HEAD_TILT_BASE_RATE + motion * (PETTING_MAX_RATE - HEAD_TILT_BASE_RATE);
            let response = if target > self.petting_animation_rate {
                PETTING_RESPONSE_SECONDS
            } else {
                PETTING_SETTLE_SECONDS
            };
            let blend = 1.0 - (-delta_time / response).exp();
            self.petting_animation_rate += (target - self.petting_animation_rate) * blend;
        } else {
            // Enter calmly: the approach onto the body is not a stroke yet.
            self.petting_animation_rate = HEAD_TILT_BASE_RATE;
        }
        let allows_pointer_glance = is_adored
            || (self.activity.sustained_reaction() != Some(CompanionReaction::Work)
                && matches!(self.behavior.state(),
                    BehaviorState::Idle | BehaviorState::Sit | BehaviorState::LookAtPointer)
                && !self.movement.has_route()
                && self.movement.velocity().length() <= 1.0);
        let proximity = if is_adored {
            PointerProximity::Watching
        } else if !allows_pointer_glance
            && matches!(decision.proximity, PointerProximity::Watching | PointerProximity::Catchable)
        {
            // A passing cursor gets a tail wag only from a seated pet. Work,
            // walks and one-shot reactions keep their motion; close evasion
            // and an actual click still use the unmodified pointer decision.
            PointerProximity::Far
        } else {
            decision.proximity
        };

        if !self.is_click_reaction_pending
            && decision.is_fast_approach()
            && self.are_interactions_enabled
            && !self.is_hidden
        {
            self.approach_hold_until =
                swift_max(self.approach_hold_until, now + self.tuning.approach_hold);
        }
        let approach_held = !self.is_click_reaction_pending
            && self.are_interactions_enabled
            && !self.is_hidden
            && now <= self.approach_hold_until;

        self.update_cornered(now);
        let is_away = self.update_away(now, delta_time, approach_held || is_adored);
        let is_thrown = self.update_throw(now, delta_time);

        if !is_away && !is_thrown && !self.behavior.state().is_held() {
            // Gather, decide, apply. The decision runs every tick even when
            // something else owns the pet, so the seat verdict is never stale
            // by the time placement is allowed to act on it.
            let was_travelling = self.placement.is_travelling();
            let situation = self.make_situation(
                now, input, proximity, is_adored, approach_held && allows_pointer_glance,
            );
            let intent = if self.crossing_clear.is_some() {
                PlacementIntent::None
            } else {
                self.placement.decide(&situation)
            };
            // Arriving is an event, and this is where it happens: the director
            // stops travelling on the tick it decides the walk is over, whether
            // the pet reached the seat or the trip timed out. Guarded on still
            // watching something, because the director also drops a walk when
            // the agent goes quiet -- that is the pet being let go.
            let did_arrive = was_travelling
                && !self.placement.is_travelling()
                && self.activity.is_watching_window();
            let mut wore_arrival_reaction = false;

            self.record(
                "capture",
                if input.capture_authorized {
                    if self.luminance.is_none() {
                        "authorised, none yet"
                    } else {
                        "available"
                    }
                } else {
                    "not authorised"
                },
            );
            let state_name = state_name(self.behavior.state());
            self.record("pet", state_name);
            let described = describe(&intent);
            self.record("place", &described);
            let agent = match self.activity.active_source_id() {
                Some(id) => format!(
                    "{id} window={}",
                    if self.activity.hint().is_none() {
                        "none"
                    } else {
                        "found"
                    }
                ),
                None => "none".to_string(),
            };
            self.record("agent", &agent);

            // A resting pet is left to the rest lifecycle below, which wakes
            // it: this branch sends the pointer straight to the state machine,
            // and from `Sleep` that is `Wake` and `LookAtPointer` in one call.
            if approach_held
                && self.crossing_clear.is_none()
                && allows_pointer_glance
                && !self.cannot_react()
            {
                self.is_evade_transitioning = false;
                self.movement.cancel_route(false);
                self.behavior
                    .handle(BehaviorInput::Pointer(PointerProximity::Catchable), now);
                self.movement.set_maximum_speed(self.walking_speed());
                self.movement.update_route(delta_time);
                self.next_wander_at = swift_max(self.next_wander_at, now + 1.0);
            } else if let Some(clear) = self.crossing_clear {
                // The approach reaction stays held, but a passing cursor
                // cannot park the panel astride two macOS displays.
                self.movement.update_route(delta_time);
                if !self.movement.remaining_waypoints().contains(&clear) {
                    self.crossing_clear = None;
                }
            } else if self.is_evade_transitioning {
                self.update_evade_transition(now, delta_time);
            } else if intent.travel_reason().is_some() && self.behavior.state().is_resting() {
                // Stepping out from under the user's text is the one thing that
                // outranks a nap, and the only reason placement may end one. It
                // ends the nap and no more: the walk starts once the pet is up,
                // because the director repeats a travel until it is taken.
                self.cancel_rest_for_activity(now);
                self.movement.update_route(delta_time);
            } else if self.update_rest_lifecycle(
                situation.user_idle_duration,
                // Suppressing a tail wag does not make the nearby hand absent
                // for waking up or deciding whether it is time to sleep.
                if is_adored { PointerProximity::Watching } else { decision.proximity },
                &situation,
                &intent,
                now,
                delta_time,
            ) {
                // Rest owns movement until input wakes the creature.
            } else if self.is_waking() {
                // Getting up is finished before anything else has the pet: the
                // cursor, a walk, a reaction. Only a catch interrupts it, and
                // that does not come through here. Placed after rest because
                // rest is what starts a wake, and returns false on that tick --
                // the branches below would overwrite it within the same tick.
                self.movement.cancel_route(false);
                self.movement.update_route(delta_time);
            } else if now < self.landing_until {
                // Landing. The cursor is only where it is because the user put
                // the pet there, so the pet finishes the animation first.
                wore_arrival_reaction = self.apply_intent(&intent, now, delta_time);
            } else if is_adored
                || (self.is_pointer_avoidance_enabled
                    && !self.walk_outranks_glance(&intent, proximity))
            {
                self.behavior.handle(BehaviorInput::Pointer(proximity), now);
                match proximity {
                    PointerProximity::SlowEvade | PointerProximity::FastEvade => {
                        self.apply_evade(decision.escape_velocity, delta_time, now);
                    }
                    PointerProximity::Watching | PointerProximity::Catchable => {
                        self.movement.cancel_route(false);
                        self.movement.set_maximum_speed(self.walking_speed());
                        self.movement.update_route(delta_time);
                        self.next_wander_at = swift_max(self.next_wander_at, now + 0.8);
                    }
                    PointerProximity::Far => {
                        wore_arrival_reaction = self.apply_intent(&intent, now, delta_time);
                    }
                }
            } else {
                // With avoidance off this is the only branch left to end what
                // the cursor started: an escape has nothing to escape from any
                // more, and a glance is over once the hand has gone.
                if !self.is_pointer_avoidance_enabled
                    && (self.behavior.state() == BehaviorState::EvadePointer
                        || decision.proximity == PointerProximity::Far)
                {
                    self.behavior
                        .handle(BehaviorInput::Pointer(PointerProximity::Far), now);
                }
                wore_arrival_reaction = self.apply_intent(&intent, now, delta_time);
            }

            // After the move, so a seat taken this tick is where the reaction is
            // worn. The arrival reaction falls back to `observe` when nothing is
            // owed, which is what ends the walk: a pet that has arrived is
            // watching, not still walking.
            //
            // Skipped when holding the seat already wore it this tick. Both run
            // on the tick a walk ends, and the second call finds nothing left
            // owed, so it fell back to whatever lasting condition the seat
            // carries: `observe` after `ActivityStarted`, which replaced the
            // greeting hop in the same tick it was played, and a silent
            // re-apply of `work` or `paw` after the other two. The visible loss
            // was the hop -- nobody ever saw a pet arrive and greet.
            if did_arrive {
                // Delivering spends the reaction whether or not the pet could
                // wear it, so a pet still getting up keeps it owed.
                if !wore_arrival_reaction && !self.is_waking() {
                    let effects = self
                        .activity
                        .deliver_arrival_reaction(self.behavior.state().is_resting(), now);
                    self.apply_activity(effects, now);
                }
                // Outside the guard: the pet has stopped somewhere new either
                // way, and that is what is worth writing down.
                self.persist_position = true;
            }
        }
        // Last, so that the pet is only `Idle` here if nothing else had it.
        self.update_music(now);

        // A direct click is intent on its own. The fast-approach window still
        // drives anticipation, but must not gate the shell's mouse events.
        let catch_is_live = self.are_interactions_enabled
            && !self.is_click_reaction_pending && input.pointer_is_over_pet;
        let owns_pointer = self.behavior.state().is_held() && !self.is_click_reaction_pending;

        if self.is_hidden || !self.are_interactions_enabled {
            self.effects.clear();
        } else {
            let petting = self.is_petted && self.behavior.state() == BehaviorState::LookAtPointer;
            let motion = (self.petting_animation_rate - HEAD_TILT_BASE_RATE)
                / (PETTING_MAX_RATE - HEAD_TILT_BASE_RATE);
            self.effects.update(delta_time, petting, motion);
        }

        TickOutput {
            delta_time,
            position: self.movement.position(),
            state: self.behavior.state(),
            capability: self.current_capability(now),
            look_direction_degrees: if self.behavior.state() == BehaviorState::LookAtPointer {
                decision.look_direction_degrees
            } else {
                None
            },
            locomotion_rate: self.locomotion_rate(),
            interaction_enabled: !self.is_hidden && (owns_pointer || catch_is_live),
            peeking_from: self.peeking_from(),
            luminance_requests: std::mem::take(&mut self.luminance_requests),
            diagnostics: std::mem::take(&mut self.diagnostics),
            persist_position: self.persist_position,
        }
    }

    // ------------------------------------------------------------ the pointer

    /// The agent adapters deliver on their own schedule, so this is its own
    /// entry point rather than part of the tick.
    pub fn handle_activity_event(
        &mut self,
        event: CompanionEvent,
        now: f64,
    ) -> Vec<LuminanceRequest> {
        self.luminance_requests.clear();
        let roll = self.rng.unit();
        let effects = self.activity.handle_event(
            event,
            self.behavior.state().is_in_play(),
            self.cannot_react(),
            roll,
            now,
        );
        self.apply_activity(effects, now);
        std::mem::take(&mut self.luminance_requests)
    }

    /// A state source declares its current fact independently of the event
    /// path. The director owns rest deferral, source precedence and placement.
    pub fn declare_state(
        &mut self,
        declaration: StateDeclaration,
        now: f64,
    ) -> Vec<LuminanceRequest> {
        self.luminance_requests.clear();
        let effects =
            self.activity
                .declare_state(declaration, self.desk_access(), now);
        self.apply_activity(effects, now);
        std::mem::take(&mut self.luminance_requests)
    }

    // -------------------------------------------------------------- internals

    fn interaction(
        &mut self,
        now: f64,
        set_interaction_enabled: Option<bool>,
        render: bool,
    ) -> InteractionOutput {
        InteractionOutput {
            position: self.movement.position(),
            capability: self.current_capability(now),
            look_direction_degrees: None,
            set_interaction_enabled,
            render,
            reschedule_after: None,
            persist_position: false,
        }
    }

    fn current_capability(&self, now: f64) -> PetCapability {
        capability_for(
            self.behavior.state(),
            self.movement.velocity().dx,
            now < self.caught_animation_until,
            self.is_petted,
        )
    }

    /// Only the states that actually travel at the tuned walking speed scale
    /// their cadence. Watching the pointer scales too, but on distance rather
    /// than on tuning: the closer the pointer, the faster the pet's tail goes.
    /// Waiting and a still petting hand share an unhurried head tilt. Strokes
    /// accelerate only petting, using pointer motion rather than proximity.
    fn locomotion_rate(&self) -> f64 {
        match self.behavior.state() {
            BehaviorState::Wander
            | BehaviorState::FindSleepSpot
            | BehaviorState::TravelToInterest => {
                self.tuning.locomotion_animation_rate() * self.running_scale()
            }
            BehaviorState::Thrown => self.spin_rate(),
            BehaviorState::WaitingForUser => HEAD_TILT_BASE_RATE,
            BehaviorState::LookAtPointer if self.is_petted => self.petting_animation_rate,
            BehaviorState::LookAtPointer => self
                .last_pointer_decision
                .map_or(1.0, |decision| decision.attention_rate),
            _ => 1.0,
        }
    }

    fn record(&mut self, category: &str, message: &str) {
        self.diagnostics
            .push((category.to_string(), message.to_string()));
    }

    fn apply_activity(&mut self, effects: Vec<ActivityEffect>, now: f64) {
        for effect in effects {
            match effect {
                // Off the screen the news is taken in and nothing is made of
                // it: a hop nobody sees now would be a hop too late afterwards.
                ActivityEffect::CancelRest
                | ActivityEffect::SettleInPlace { .. }
                | ActivityEffect::CancelRoute
                | ActivityEffect::ApplyReaction { .. }
                | ActivityEffect::RequestLuminance { .. }
                    if self.away.is_some() => {}
                ActivityEffect::CancelRest => self.cancel_rest_for_activity(now),
                ActivityEffect::SettleInPlace { source_id } => {
                    self.placement.settle_in_place(Some(&source_id), now)
                }
                ActivityEffect::CancelRoute => {
                    if self.crossing_clear.is_none() {
                        self.movement.cancel_route(false);
                    }
                }
                ActivityEffect::SetNextWanderAt { timestamp } => self.next_wander_at = timestamp,
                ActivityEffect::ApplyReaction { reaction } => {
                    self.behavior.handle(BehaviorInput::Reaction(reaction), now);
                }
                ActivityEffect::RequestLuminance { region } => {
                    self.request_luminance(region, LUMINANCE_REFRESH_INTERVAL)
                }
            }
        }
    }

    fn request_luminance(&mut self, region: WorldRect, requested: f64) {
        if self.is_hidden {
            return;
        }
        let interval = if self.behavior.state().is_resting() {
            swift_max(requested, RESTING_LUMINANCE_REFRESH_INTERVAL)
        } else {
            requested
        };
        let interval = if self.playback.has_changed
            || self.video.wants_second_look(self.last_tick_at.unwrap_or(0.0))
        {
            swift_min(interval, SECOND_LOOK_INTERVAL)
        } else if self.playback.keeps_display_on {
            swift_min(interval, LUMINANCE_REFRESH_INTERVAL)
        } else {
            interval
        };
        let centre = region.center();
        if self.world.display_containing(centre).is_none()
            && self.world.nearest_display(centre).is_none()
        {
            return;
        }
        self.luminance_requests
            .push(LuminanceRequest { region, interval });
    }

    /// Whether the walk under way outranks the cursor on this tick. Stopping
    /// to look at the cursor is a moment; standing on the user's work is a
    /// condition, and a moment must not cancel the remedy for a condition.
    /// Which walks qualify is `PlacementIntent::outranks_glance`; the director
    /// carries a travel intent every tick, so only roaming's one-shot escape
    /// needs the flag below to survive past the tick it was issued.
    fn walk_outranks_glance(&self, intent: &PlacementIntent, proximity: PointerProximity) -> bool {
        if proximity != PointerProximity::Watching {
            return false;
        }
        if intent.outranks_glance() {
            return true;
        }
        self.escape_route_active && self.movement.has_route()
    }

    /// Collects everything the placement decision is allowed to look at.
    /// Nothing here decides anything.
    fn make_situation(
        &mut self,
        now: f64,
        input: &TickInput,
        proximity: PointerProximity,
        is_adored: bool,
        approach_held: bool,
    ) -> PetSituation {
        let pointer = input.pointer;
        let is_watching = self.activity.is_watching_window();
        let is_cornered = self.was_cornered;
        let is_roaming = self.is_roaming_enabled && !is_watching && !is_cornered
            && self.activity.sustained_reaction() != Some(CompanionReaction::Work);
        let is_stroll_due = is_roaming && !self.movement.has_route() && now >= self.next_wander_at;

        if is_watching {
            if let Some(region) = self
                .activity
                .hint()
                .and_then(|hint| hint.approximate_region)
            {
                self.request_luminance(region, LUMINANCE_REFRESH_INTERVAL);
            }
        } else if !self.movement.has_route() || self.playback.keeps_display_on {
            self.request_luminance_for_roaming();
        }

        let candidates = if is_roaming && !self.movement.has_route() {
            self.stroll_candidates()
        } else {
            Vec::new()
        };

        // The accessibility query costs a synchronous round trip, so it only
        // runs while there is a window whose caret the answer would move the
        // pet away from. Revoking the permission has to take effect on the next
        // event rather than leaving a stale caret behind, and a query that came
        // back empty still resets the clock.
        let focus = if !is_watching {
            None
        } else if !input.focus_authorized {
            self.cached_focus = None;
            None
        } else if input.did_query_focus {
            self.focus_queried_at = now;
            self.cached_focus = input.queried_focus.clone();
            self.cached_focus.clone()
        } else {
            self.cached_focus.clone()
        };

        let mut world = placement_world(&self.world);
        world.focus = focus;
        world.luminance = if is_cornered { None } else { self.luminance.clone() };

        PetSituation {
            timestamp: now,
            world,
            video: if is_cornered { None } else { self.video_area.clone() },
            position: self.movement.position(),
            object_size: self.object_size,
            pointer_position: Some(pointer),
            pointer_clearance: if self.is_pointer_avoidance_enabled {
                self.tuning.pointer_awareness_distance
            } else {
                0.0
            },
            // The distance the rest lifecycle wakes at, which is the pointer
            // model's and does not care whether avoidance is on.
            pointer_wake_distance: self.pointer_model.configuration().awareness_distance,
            pointer_evade_distance: if self.is_pointer_avoidance_enabled {
                self.pointer_model.configuration().slow_evade_distance
            } else {
                0.0
            },
            walking_speed: self.walking_speed(),
            // Being petted owns the pet outright, and is not a glance: a
            // glance is something the pet tires of, and this is not.
            is_pointer_owned: approach_held
                || is_adored
                || matches!(
                    self.behavior.state(),
                    BehaviorState::Caught | BehaviorState::Dragged | BehaviorState::EvadePointer
                )
                || (self.is_pointer_avoidance_enabled
                    && proximity != PointerProximity::Far
                    && proximity != PointerProximity::Watching),
            is_pointer_watching: !is_adored
                && self.is_pointer_avoidance_enabled
                && (proximity == PointerProximity::Watching
                    || self.behavior.state() == BehaviorState::LookAtPointer),
            is_evading: self.is_evade_transitioning,
            is_walking: self.movement.has_route(),
            is_resting: self.behavior.state().is_resting(),
            rest_phase: self.rest_phase(now),
            activity_source_id: self.activity.active_source_id().map(str::to_owned),
            activity_hint: self.activity.hint().cloned(),
            user_idle_duration: if is_cornered {
                swift_max(input.user_idle_duration, self.tuning.idle_before_rest)
            } else {
                input.user_idle_duration
            },
            idle_before_rest: self.tuning.idle_before_rest,
            is_roaming_enabled: self.is_roaming_enabled,
            is_stroll_due,
            stroll_candidates: candidates,
        }
    }

    /// Wake and stretch: the pet is up but not yet available.
    fn is_waking(&self) -> bool {
        matches!(self.behavior.state(), BehaviorState::Wake | BehaviorState::Stretch)
    }

    /// What the activity director is told in place of "is resting". A pet
    /// getting up is treated as one still asleep: an event that would wake it
    /// waits for `Idle`, and routine progress is put back on by the seat.
    fn cannot_react(&self) -> bool {
        self.behavior.state().is_resting() || self.is_waking()
    }

    /// What a work app is told when it asks for the pet. `Celebrate`, `Sad` and
    /// `Greet` are the three that say something ended, and nothing re-sends
    /// them: covered once, they are gone. A pet that was thrown has to come
    /// round first, and is asked again when it has.
    fn desk_access(&self) -> DeskAccess {
        if self.cannot_react() {
            DeskAccess::Resting
        } else if matches!(
            self.behavior.state(),
            BehaviorState::Celebrate
                | BehaviorState::Sad
                | BehaviorState::Greet
                | BehaviorState::Thrown
                | BehaviorState::Dizzy
        ) {
            DeskAccess::Telling
        } else {
            DeskAccess::Free
        }
    }

    /// Computed before `decide`, so the answer to a sit that ends this tick is
    /// acted on this tick.
    fn rest_phase(&self, now: f64) -> RestPhase {
        match self.behavior.state() {
            BehaviorState::Sit => {
                if now - self.behavior.entered_at() >= SITTING_DURATION {
                    RestPhase::Seeking
                } else {
                    RestPhase::Settling
                }
            }
            BehaviorState::FindSleepSpot => {
                if self.movement.has_route() {
                    RestPhase::Walking
                } else {
                    RestPhase::Seeking
                }
            }
            BehaviorState::Sleep => RestPhase::Asleep,
            _ => RestPhase::Awake,
        }
    }

    fn request_luminance_for_roaming(&mut self) {
        let position = self.movement.position();
        let frame = self
            .world
            .display_containing(position)
            .or_else(|| self.world.nearest_display(position))
            .map(|display| display.visible_frame);
        if let Some(frame) = frame {
            self.request_luminance(frame, ROAMING_LUMINANCE_REFRESH_INTERVAL);
        }
    }

    /// Carries out the director's decision. Nothing here re-decides.
    ///
    /// Returns whether it spent the arrival reaction, because the caller has a
    /// second chance to deliver one and delivering twice is how a greeting hop
    /// gets replaced by the `observe` fallback on the tick it was played.
    fn apply_intent(&mut self, intent: &PlacementIntent, now: f64, delta_time: f64) -> bool {
        match intent {
            // A tool failed on the way over. Where the pet stopped is rarely
            // beside the window, so the next review sends it on; it finishes
            // the slump first. The director repeats a travel until it is
            // taken. Standing on the user's work does not wait.
            PlacementIntent::Travel(..)
                if self.behavior.state() == BehaviorState::Sad && !intent.outranks_glance() =>
            {
                self.movement.cancel_route(false);
                self.movement.update_route(delta_time);
                false
            }
            PlacementIntent::Travel(destination, _) => {
                let point = destination.point;
                self.travel_to_seat(point, now, delta_time)
            }
            PlacementIntent::Stroll(point) => {
                self.begin_stroll(*point, now, delta_time);
                false
            }
            PlacementIntent::Escape(point) => {
                let is_on_video = self.is_on_video();
                self.begin_stroll(*point, now, delta_time);
                self.escape_route_active = self.movement.has_route();
                self.is_leaving_video = is_on_video && self.escape_route_active;
                false
            }
            // `SleepInPlace` lands here when rest declined to start -- the
            // pointer came close, or the state machine was mid-transition. The
            // seat is kept either way.
            //
            // The two rest answers belong to the rest lifecycle, which has
            // already declined this tick if control is here.
            PlacementIntent::Hold
            | PlacementIntent::SleepInPlace
            | PlacementIntent::RestAt(_)
            | PlacementIntent::NoRestSpot
            | PlacementIntent::None => {
                if self.activity.is_watching_window()
                    || self.activity.sustained_reaction() == Some(CompanionReaction::Work)
                {
                    self.hold_seat(now, delta_time)
                } else {
                    self.update_roaming(now, delta_time);
                    false
                }
            }
        }
    }

    fn travel_to_seat(&mut self, destination: WorldPoint, now: f64, delta_time: f64) -> bool {
        if !self.movement.has_route() || self.movement.destination() != Some(destination) {
            let route = DisplayTopology::new(self.displays.clone())
                .route(self.movement.position(), destination);
            if route.waypoints.is_empty() {
                // Nowhere to walk is not a reason to keep trying. The pet
                // watches from where it stands and the seat is judged there.
                let owner = self.activity.active_source_id().map(str::to_owned);
                self.placement.settle_in_place(owner.as_deref(), now);
                return self.hold_seat(now, delta_time);
            }
            self.movement.set_route(route.waypoints);
        }
        self.is_evade_transitioning = false;
        self.behavior
            .handle(BehaviorInput::BeginInterestTravel, now);
        self.movement.set_maximum_speed(self.pace());
        self.next_wander_at = f64::INFINITY;
        self.movement.update_route(delta_time);
        false
    }

    /// A parked pet keeps its seat. All that is left is wearing the reaction
    /// the current event asked for. Returns whether it wore one.
    fn hold_seat(&mut self, now: f64, delta_time: f64) -> bool {
        self.movement.cancel_route(false);
        self.movement.set_maximum_speed(self.walking_speed());
        self.movement.update_route(delta_time);
        if self.activity.has_arrival_reaction() {
            let effects = self
                .activity
                .deliver_arrival_reaction(self.behavior.state().is_resting(), now);
            self.apply_activity(effects, now);
            return true;
        }
        match self.behavior.state() {
            BehaviorState::Observe
            | BehaviorState::Work
            | BehaviorState::WaitingForUser
            | BehaviorState::Celebrate
            | BehaviorState::Greet
            | BehaviorState::Sad
            | BehaviorState::Spark
            | BehaviorState::Wake
            | BehaviorState::Stretch
            | BehaviorState::Caught
            | BehaviorState::Dragged
            | BehaviorState::Thrown
            | BehaviorState::Dizzy => {}
            _ => {
                // Only a lasting condition is worn continuously. A moment is
                // delivered once and then the pet is simply present.
                let effects = self
                    .activity
                    .sustain_on_seat(self.behavior.state().is_resting(), now);
                self.apply_activity(effects, now);
            }
        }
        false
    }
}

/// How long the state behind a gesture lasts, given the track that plays it.
fn gesture_duration(name: &str, seconds: f64) -> f64 {
    use crate::behavior::timing::{CELEBRATE, FULL_CELEBRATE};
    let borrowed = crate::animation::PetdexState::Waving.track_names().contains(&name);
    if borrowed || !seconds.is_finite() {
        CELEBRATE
    } else {
        seconds.clamp(CELEBRATE, FULL_CELEBRATE)
    }
}

/// `LocationHint` is carried by value into the situation, so this is only here
/// to keep the import honest when the hint is absent.
#[allow(dead_code)]
fn empty_hint() -> LocationHint {
    LocationHint::new(None, 0.0)
}
