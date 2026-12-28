// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! Ported from `Sources/RoamlingCore/PlacementDirector.swift`.
//!
//! The one place that answers where the pet should be. Placement used to be
//! decided in four unrelated code paths that shared mutable runtime state, so a
//! rule added to one of them silently did not apply to the other three.
//! `docs/placement.md` records the decision table this implements and why the
//! thresholds are asymmetric.
//!
//! It holds a seat, a trip and the time of the last review across ticks, so
//! Swift keeps a handle rather than shipping the state in and out every frame.

use crate::emptiness::{ComfortPick, VisualEmptiness};
use crate::geometry::{clamped, swift_max, swift_min, WorldPoint, WorldRect, WorldSize};
use crate::interest::{BasicInterestPositionPlanner, InterestDestination, SeatEvaluation};
use crate::safe_zone::BasicSafeZonePlanner;
use crate::topology::DisplayTopology;
use crate::video::VideoArea;
use crate::world::{first_minimum, DesktopWorldSnapshot, LocationHint};

/// Why the director is sending the pet somewhere.
///
/// The reason is not decoration. A caller has to know whether it may interrupt
/// a nap to obey the move, and every placement bug so far was easier to read as
/// "it travelled for the wrong reason" than as a wrong coordinate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementTravelReason {
    /// A source the pet was not already watching started working.
    NewActivity,
    CoveringCaret,
    /// The cursor has settled on the seat the pet is walking to. The glance
    /// band stops the pet short of it every time, so the walk is one it
    /// cannot finish. Only ever raised for a walk in progress: a cursor
    /// passing a seated pet is a glance, not a reason to get up.
    SeatUnderPointer,
    CoveringWork,
    /// The seat was chosen before any capture existed and one has since
    /// arrived, so the decision gets re-made rather than defended.
    PlannedBlind,
    /// The seat no longer belongs to the window being watched.
    FollowedFocus,
}

impl PlacementTravelReason {
    /// Whether a walk for this reason keeps going when the cursor is merely
    /// being looked at. Two of these walks exist because the pet is standing on
    /// the user's work, and a glance must not cancel the remedy for that. The
    /// third exists because the cursor sat on the seat: a walk the cursor
    /// started, stopping to look at the cursor, would be a contradiction. The
    /// remaining reasons are about a better seat, not a bad one, so they wait.
    pub fn keeps_walking_past_glance(self) -> bool {
        match self {
            Self::CoveringCaret | Self::CoveringWork | Self::SeatUnderPointer => true,
            Self::NewActivity | Self::PlannedBlind | Self::FollowedFocus => false,
        }
    }
}

/// The single answer to "where should the pet be right now".
#[derive(Debug, Clone, PartialEq)]
pub enum PlacementIntent {
    /// Something else owns the pet -- a catch, a drag, a pointer reaction, or an
    /// evade. The seat verdict behind this was still computed; only the move
    /// waits, so the tick the pointer lets go acts on a current answer.
    None,
    Hold,
    Travel(InterestDestination, PlacementTravelReason),
    SleepInPlace,
    Stroll(WorldPoint),
    /// The spot the pet is standing on turned out to be covered, so this is a
    /// walk it owes the user rather than one it fancied. Kept apart from
    /// `Stroll` because callers rank it differently: an aimless walk yields to
    /// the cursor, and getting off someone's paragraph does not. A stroll the
    /// glance has held up past `GLANCE_PATIENCE` is issued as this too, for
    /// the same reason: it is a walk the glance may not stop.
    Escape(WorldPoint),
    /// Where to walk to sleep. Deliberately not a `Travel`: a travel wakes a
    /// resting pet, and this is the walk a resting pet takes.
    RestAt(WorldPoint),
    /// Rest asked where to sleep and nowhere will do -- every spot on offer is
    /// on content, or the one the pet is asleep on has just become so.
    NoRestSpot,
}

/// How far into resting the pet is, which is what the director needs to know
/// to answer where it sleeps. Rest keeps the clock; the director keeps the map.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestPhase {
    Awake,
    /// Sitting down, not yet asking for a spot.
    Settling,
    /// The sit is over, or the walk to a spot is: an answer is wanted now.
    Seeking,
    Walking,
    Asleep,
}

impl RestPhase {
    /// For callers that only know whether the pet rests at all, which is every
    /// caller of the ported contract. `Settling` is the phase that asks for
    /// nothing, so it reads exactly as `is_resting` always did.
    pub fn from_resting(is_resting: bool) -> Self {
        if is_resting { Self::Settling } else { Self::Awake }
    }
}

impl PlacementIntent {
    pub fn travel_reason(&self) -> Option<PlacementTravelReason> {
        match self {
            Self::Travel(_, reason) => Some(*reason),
            _ => Option::None,
        }
    }

    /// The walks the glance may not stop. Stopping to look at the cursor is a
    /// moment; standing on someone's paragraph is a condition, and a moment
    /// must not cancel the remedy for a condition. Roaming's `Escape` and the
    /// seat-watch's covering travels are the same remedy under two names, and
    /// the walk away from a cursor-blocked seat is one the cursor itself
    /// started. Everything else waits for the glance to pass.
    pub fn outranks_glance(&self) -> bool {
        match self {
            Self::Escape(_) => true,
            Self::Travel(_, reason) => reason.keeps_walking_past_glance(),
            Self::None | Self::Hold | Self::SleepInPlace | Self::Stroll(_)
            | Self::RestAt(_) | Self::NoRestSpot => false,
        }
    }
}

/// Everything the placement decision is allowed to look at, gathered once per
/// tick by the platform adapter.
///
/// A value on purpose. The decision used to read seventeen mutable fields on
/// the runtime that four separate code paths wrote to, and every placement
/// defect in MVP 4 was one path failing to set what another read.
#[derive(Debug, Clone)]
pub struct PetSituation {
    pub timestamp: f64,
    /// Displays, plus focus and luminance when the user granted them.
    pub world: DesktopWorldSnapshot,
    /// Where a video is playing, if one is. The luminance says content there
    /// too; this is what tells the video from the rest of the content.
    pub video: Option<std::sync::Arc<VideoArea>>,
    pub position: WorldPoint,
    pub object_size: WorldSize,
    pub pointer_position: Option<WorldPoint>,
    /// No seat within this distance of the cursor can be reached: the glance
    /// band stops the pet where it stands. The notice distance while pointer
    /// avoidance is on, zero when it is off -- and at zero nothing is blocked.
    pub pointer_clearance: f64,
    /// A resting pet wakes when the cursor is this close, avoidance or not
    /// (`rest.rs`), so the walk to bed has to stay outside it. Zero blocks
    /// nothing, which is what the ported contract gets: it never picks a bed.
    pub pointer_wake_distance: f64,
    /// A walking pet backs off from a cursor this close, so a walk to a seat
    /// has to pass outside it. Smaller than the clearance: beyond it a passing
    /// pet only walks by. Zero blocks nothing -- avoidance off, and what the
    /// ported contract gets, which never looks at the way to a seat.
    pub pointer_evade_distance: f64,
    pub walking_speed: f64,
    /// The pointer owns the pet outright: caught, dragged, evading, or close
    /// enough to be reaching for it. Nothing placement decides survives this.
    pub is_pointer_owned: bool,
    /// The weaker claim: the cursor is in the outer band and the pet has
    /// stopped to look at it. It is a moment, and it stops the pet exactly
    /// where it stands -- which may be the paragraph the user is reading.
    pub is_pointer_watching: bool,
    pub is_evading: bool,
    /// A walk is already under way, so nothing here should start another one.
    pub is_walking: bool,
    /// The pet is sitting, seeking a sleep spot, or asleep. Rest owns movement
    /// while that lasts, so planning a stroll it cannot take is wasted work.
    pub is_resting: bool,
    /// The same fact in the detail the shipping director needs to choose the
    /// sleep spot. The ported contract reads `is_resting` and ignores this.
    pub rest_phase: RestPhase,
    pub activity_source_id: Option<String>,
    pub activity_hint: Option<LocationHint>,
    pub user_idle_duration: f64,
    pub idle_before_rest: f64,
    pub is_roaming_enabled: bool,
    /// The roaming pause has run out. Pacing belongs to the caller because a
    /// catch, a drop and a display change all extend it for reasons that have
    /// nothing to do with placement.
    pub is_stroll_due: bool,
    /// Aimless destinations for the director to filter. Keeping the sampling
    /// outside means roaming stays random without the decision being random.
    pub stroll_candidates: Vec<WorldPoint>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacementConfiguration {
    /// A seat has to look at least this empty to be worth taking or keeping.
    pub hold_emptiness: f64,
    /// The bar for walking away from a seat, deliberately the same as the bar
    /// for taking one. A lower bar was tried and measured: on a real desktop it
    /// turned 15% of the screen into seats that are on text and yet not bad
    /// enough to leave.
    pub abandon_emptiness: f64,
    /// How long a fresh seat is defended against `CoveringWork` alone, so that
    /// a screen changing under the pet cannot move it at frame rate.
    pub seat_dwell: f64,
    /// Scoring a seat is cheap, planning a new one is not, and neither is worth
    /// doing at frame rate.
    pub review_interval: f64,
    /// How much better a replacement has to be when it is not itself clear.
    /// This is the actual fix for the seat that would not settle.
    pub replacement_margin: f64,
    /// Below this a "new" seat is the seat the pet already has.
    pub reseat_distance: f64,
    /// Shorter than this is not a walk worth watching.
    pub minimum_travel_distance: f64,
    pub arrival_tolerance: f64,
}

impl PlacementConfiguration {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        hold_emptiness: f64,
        abandon_emptiness: f64,
        seat_dwell: f64,
        review_interval: f64,
        replacement_margin: f64,
        reseat_distance: f64,
        minimum_travel_distance: f64,
        arrival_tolerance: f64,
    ) -> Self {
        // `abandon` is clamped against the *assigned* hold, not the argument --
        // Swift writes `self.holdEmptiness` there explicitly, and the two differ
        // whenever the hold argument was out of range.
        let hold_emptiness = clamped(hold_emptiness, 0.0, 1.0);
        Self {
            hold_emptiness,
            abandon_emptiness: swift_min(clamped(abandon_emptiness, 0.0, 1.0), hold_emptiness),
            seat_dwell: swift_max(0.0, seat_dwell),
            review_interval: swift_max(0.0, review_interval),
            replacement_margin: swift_max(0.0, replacement_margin),
            reseat_distance: swift_max(0.0, reseat_distance),
            minimum_travel_distance: swift_max(0.0, minimum_travel_distance),
            arrival_tolerance: swift_max(0.5, arrival_tolerance),
        }
    }
}

impl Default for PlacementConfiguration {
    fn default() -> Self {
        Self::new(
            BasicInterestPositionPlanner::HOLD_EMPTINESS,
            BasicInterestPositionPlanner::HOLD_EMPTINESS,
            2.5,
            0.5,
            15.0,
            24.0,
            18.0,
            4.0,
        )
    }
}

/// A seat the pet is standing on. Its coordinate is deliberately absent: the
/// pet is the seat, so a drag or a display change cannot leave the director
/// judging a spot the pet no longer occupies.
#[derive(Debug, Clone)]
struct Seat {
    source_id: String,
    taken_at: f64,
    /// Whether a capture existed when this seat was chosen. Without one the
    /// planner never sweeps the window and only the seats beside it remain,
    /// which is how a pet ends up in a corner for a whole session.
    saw_capture: bool,
}

#[derive(Debug, Clone)]
struct Travel {
    destination: InterestDestination,
    reason: PlacementTravelReason,
    source_id: String,
    started_at: f64,
    saw_capture: bool,
    /// The way off a video. It is walked to its end: from the middle of the
    /// video every other seat looks like a better reason to turn round.
    leaves_video: bool,
}

/// Which set of seat rules a director follows. There is no default: a
/// director built without saying which would quietly be the wrong one for
/// half its callers, and nothing downstream can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementPolicy {
    /// The rules ported from Swift. `tests/placement_differential.rs` holds
    /// them bit for bit against `fixtures/placement.txt`, and the FFI
    /// `Placement` object is this director, for the Swift side's comparison.
    PortedContract,
    /// What the shipping pet follows: the ported rules, plus keeping clear of
    /// whatever is drawn on screen -- seats, strolls and rest spots are ranked
    /// by their distance from content, and a seat is re-examined on arrival.
    ClearOfContent,
}

#[derive(Debug, Clone)]
pub struct PlacementDirector {
    policy: PlacementPolicy,
    configuration: PlacementConfiguration,
    seat: Option<Seat>,
    travel: Option<Travel>,
    parked_since: Option<f64>,
    last_review_at: f64,
    /// The verdict from the last review, repeated between beats so a walk in
    /// progress keeps its destination instead of restarting every frame.
    carried: PlacementIntent,
    /// When the current glance began, so a stroll can outlast it.
    watching_since: Option<f64>,
    /// The spot a resting pet is walking to. Chosen once: re-choosing on the
    /// way is how a walk to bed turns into pacing.
    rest_walk: Option<WorldPoint>,
    /// Whether content lies under a body of this size at this point, kept
    /// until the capture changes. A sleeping pet asks every tick, and macOS
    /// hands the same field over every tick.
    rest_check: Option<(WorldPoint, WorldSize, bool)>,
    /// Where a pet on a video stood when there was nowhere better, kept until
    /// the next look at the screen. It would ask that every tick too.
    best_on_video: Option<(std::sync::Arc<VideoArea>, WorldPoint)>,
    /// When a video last left a stroll nowhere to go.
    stroll_refused_at: f64,
}

/// How long the pet looks at a cursor that just sits there before a stroll is
/// allowed to walk it away. A glance is a moment; one that has lasted this
/// long is a cursor parked beside the pet, and a pet that never moves while
/// the cursor rests nearby reads as stuck rather than attentive.
const GLANCE_PATIENCE: f64 = 7.0;

/// How far, in pointer clearances, the walk that ends a tired glance has to
/// end from the cursor. Twice the clearance is out of the glance band with
/// the same margin again beyond it.
const BORED_DISTANCE_SCALE: f64 = 2.0;

/// What getting off a video onto something else than clear desktop costs, as
/// the further walk it is worth to a clear spot: about two seconds.
const ON_CONTENT_DISTANCE: f64 = 240.0;

/// A stroll that found nothing clear is asked for again on the next tick, with
/// fresh draws. Beside a video that can last as long as the video does, so
/// there it is asked again this much later.
const STROLL_RETRY: f64 = 2.0;

impl PlacementDirector {
    pub fn new(policy: PlacementPolicy, configuration: PlacementConfiguration) -> Self {
        Self {
            policy,
            configuration,
            seat: Option::None,
            travel: Option::None,
            parked_since: Option::None,
            last_review_at: f64::NEG_INFINITY,
            carried: PlacementIntent::Hold,
            watching_since: Option::None,
            rest_walk: Option::None,
            best_on_video: Option::None,
            stroll_refused_at: f64::NEG_INFINITY,
            rest_check: Option::None,
        }
    }

    pub fn policy(&self) -> PlacementPolicy {
        self.policy
    }

    /// Every place the two policies part company reads this.
    fn keeps_clear(&self) -> bool {
        self.policy == PlacementPolicy::ClearOfContent
    }

    fn destination(&self, hint: &LocationHint, situation: &PetSituation) -> Option<InterestDestination> {
        if self.keeps_clear() {
            BasicInterestPositionPlanner::clear_destination(hint, &situation.world, situation.position,
                situation.pointer_position, situation.pointer_clearance, situation.object_size,
                &|seat| walk_passes_pointer(seat, situation) && !walk_crosses_video(seat, situation))
        } else {
            BasicInterestPositionPlanner::destination(hint, &situation.world, situation.position,
                situation.pointer_position, situation.pointer_clearance, situation.object_size)
        }
    }

    /// The cursor has come to lie on what is left of the walk, close enough
    /// that the pet is about to run into it. Further off it is left alone: a
    /// hand at work crosses the way all the time, and is gone before the pet
    /// gets there.
    fn walk_is_blocked(&self, situation: &PetSituation) -> bool {
        let (Some(travel), Some(pointer)) = (&self.travel, situation.pointer_position) else {
            return false;
        };
        self.keeps_clear()
            && pointer.distance(situation.position) < situation.pointer_clearance
            && !walk_passes_pointer(travel.destination.point, situation)
    }

    pub fn configuration(&self) -> PlacementConfiguration {
        self.configuration
    }

    /// True while the pet is parked on a seat it picked for the current source.
    pub fn is_seated(&self) -> bool {
        self.seat.is_some() && self.travel.is_none()
    }

    pub fn is_travelling(&self) -> bool {
        self.travel.is_some()
    }

    pub fn decide(&mut self, situation: &PetSituation) -> PlacementIntent {
        if situation.is_pointer_watching {
            if self.watching_since.is_none() {
                self.watching_since = Some(situation.timestamp);
            }
        } else {
            self.watching_since = Option::None;
        }
        let verdict = self.verdict(situation);
        // Priorities 1 and 2. The table above them was still read, so the
        // verdict is current when the pointer lets go. Gating the reading as
        // well as the moving is what froze the seat watch next to the cursor.
        if situation.is_pointer_owned || situation.is_evading {
            return PlacementIntent::None;
        }
        // The glance is the one pointer claim that loses, and only to the
        // answers that remedy a condition. Standing on the user's work is a
        // condition; looking up at the cursor is a moment, and the moment
        // happens to stop the pet right where the condition is -- whether the
        // walk off it is roaming's escape or the seat watch's covering travel.
        // Everything else still waits.
        if situation.is_pointer_watching && !verdict.outranks_glance() {
            // A stroll the glance has held up for long enough goes anyway,
            // as an escape so the walk survives the glance. The path filter
            // has already kept it to walks that lead away from the cursor.
            if let PlacementIntent::Stroll(point) = verdict {
                if self.is_bored(situation) {
                    return PlacementIntent::Escape(point);
                }
            }
            return PlacementIntent::None;
        }
        verdict
    }

    /// Drops the trip in progress and treats where the pet stands as its seat.
    /// A setback ends the walk without ending the watch, so the caller names the
    /// source the seat now belongs to rather than letting it keep the one the
    /// abandoned trip was for.
    pub fn settle_in_place(&mut self, owner: Option<&str>, timestamp: f64) {
        let source_id = owner
            .map(str::to_owned)
            .or_else(|| self.travel.as_ref().map(|travel| travel.source_id.clone()))
            .or_else(|| self.seat.as_ref().map(|seat| seat.source_id.clone()));
        let Some(source_id) = source_id else { return };
        // Read before the seat is replaced, which is what Swift's evaluation
        // order does: the old seat is still there while the new one is built.
        let saw_capture = self
            .travel
            .as_ref()
            .map(|travel| travel.saw_capture)
            .or_else(|| self.seat.as_ref().map(|seat| seat.saw_capture))
            .unwrap_or(false);
        self.seat = Some(Seat { source_id, taken_at: timestamp, saw_capture });
        self.travel = Option::None;
        self.carried = PlacementIntent::Hold;
    }

    /// Gives up the seat and whatever was in progress. The pet is leaving the
    /// screen, and where it stands is decided from the start when it is back.
    pub fn let_go(&mut self) {
        self.seat = Option::None;
        self.travel = Option::None;
        self.parked_since = Option::None;
        self.watching_since = Option::None;
        self.rest_walk = Option::None;
        self.carried = PlacementIntent::Hold;
    }

    /// Lets go of a trip whose seat is not on the desk any more, so the next
    /// `decide` plans again over the displays that are left. The review does
    /// not catch this one: the window's region dates from the same desk as the
    /// seat, so off the desk the two still look right for each other. A seat
    /// that still fits is kept, because Windows also reports a change when the
    /// pet walks onto a display with another scale.
    pub fn forget_travel_off(&mut self, world: &DesktopWorldSnapshot, object_size: WorldSize) {
        let is_gone = self.travel.as_ref().is_some_and(|travel| {
            let seat = travel.destination.point;
            world.clamp(seat, object_size) != seat
        });
        if is_gone {
            self.travel = Option::None;
            self.carried = PlacementIntent::Hold;
        }
    }

    fn verdict(&mut self, situation: &PetSituation) -> PlacementIntent {
        let (Some(source_id), Some(hint)) = (
            situation.activity_source_id.as_ref(),
            situation.activity_hint.as_ref(),
        ) else {
            self.seat = Option::None;
            self.travel = Option::None;
            if self.keeps_clear() && situation.rest_phase != RestPhase::Awake {
                return self.rest_verdict(situation);
            }
            self.rest_walk = Option::None;
            return self.stroll_verdict(situation);
        };
        self.parked_since = Option::None;
        // Beside an agent the seat is the bed, so there is never a walk to one.
        self.rest_walk = Option::None;

        // A different agent is a different window. The pet walks over to it
        // rather than claiming wherever it happens to be standing.
        if self.seat.as_ref().map(|seat| seat.source_id.as_str()) != Some(source_id.as_str()) {
            self.seat = Option::None;
        }
        if self.travel.as_ref().map(|travel| travel.source_id.as_str()) != Some(source_id.as_str())
        {
            self.travel = Option::None;
        }

        // Arrival runs every tick, not on the review beat: a pet that reached
        // its seat has to react now, not up to half a second later.
        //
        // Whether the seat was chosen blind is a fact about the moment it was
        // chosen, and the walk to it is exactly when the capture tends to land.
        // Folding the arrival's capture in here marked every blind seat as
        // informed and switched `PlannedBlind` off in practice.
        if let Some(travel) = &self.travel {
            let arrived = situation.position.distance(travel.destination.point)
                <= self.configuration.arrival_tolerance;
            // A walk that cannot finish must not own the pet for the rest of
            // the session, however it got stuck.
            let expired = situation.timestamp - travel.started_at > self.timeout(travel, situation);
            if arrived || expired {
                let saw_capture = travel.saw_capture;
                return self.settle(source_id.clone(), saw_capture, situation.timestamp);
            }
        }

        if let Some(intent) = self.keep_off_video(source_id, situation) {
            return intent;
        }

        // Off the beat for the same reason: between two reviews the pet walks
        // from where it notices the cursor to where it backs off from it.
        let is_new = self.seat.is_none() && self.travel.is_none();
        if !(is_new
            || self.walk_is_blocked(situation)
            || situation.timestamp - self.last_review_at >= self.configuration.review_interval)
        {
            return self.carried.clone();
        }
        self.last_review_at = situation.timestamp;

        let judged = self
            .travel
            .as_ref()
            .map(|travel| travel.destination.point)
            .unwrap_or(situation.position);
        let evaluation = BasicInterestPositionPlanner::evaluate_seat(
            judged,
            hint,
            &situation.world,
            situation.position,
            situation.pointer_position,
            situation.pointer_clearance,
            situation.object_size,
        );
        let saw_capture = self
            .travel
            .as_ref()
            .map(|travel| travel.saw_capture)
            .or_else(|| self.seat.as_ref().map(|seat| seat.saw_capture))
            .unwrap_or(false);

        if let Some(reason) =
            self.departure_reason(evaluation.as_ref(), saw_capture, is_new, situation)
        {
            if let Some(destination) = self.destination(hint, situation) {
                if self.accepts(
                    &destination,
                    evaluation.as_ref(),
                    judged,
                    reason,
                    hint,
                    situation,
                ) {
                    return self.depart(destination, reason, source_id.clone(), situation);
                }
            }
            if let Some(intent) = self.fallback(
                reason,
                evaluation.as_ref(),
                judged,
                saw_capture,
                hint,
                source_id,
                situation,
            ) {
                return intent;
            }
        }

        // Nothing better exists, so the walk already under way continues rather
        // than being restarted from here.
        if let Some(carried) = self
            .travel
            .as_ref()
            .map(|travel| PlacementIntent::Travel(travel.destination.clone(), travel.reason))
        {
            self.carried = carried;
            return self.carried.clone();
        }

        if self.seat.is_none() {
            // No seat was worth walking to, which still means this window is
            // the one being watched. Leaving that unrecorded is what stranded
            // the old seat watch for a whole session.
            self.seat = Some(Seat {
                source_id: source_id.clone(),
                taken_at: situation.timestamp,
                saw_capture: situation.world.luminance.is_some(),
            });
        }

        // Priority 7. A pet dozing beside a working agent keeps the seat it
        // already vetted instead of walking to a display corner to sleep.
        // "Cannot tell" reads as fine here, the same way a missing capture does.
        //
        // This is an instruction, not a permission: rest sleeps here and looks
        // nowhere else. When it looked for itself it walked off to a clearer
        // corner, this table walked it back for `CoveringWork`, and the two
        // kept that up every six seconds until the user came back. So what
        // rest used to check is checked here -- no content under the body, and
        // not on the margin of a shared display edge.
        if evaluation
            .as_ref()
            .map(SeatEvaluation::is_holdable)
            .unwrap_or(true)
            && situation.user_idle_duration >= situation.idle_before_rest
            && (!self.keeps_clear()
                || (Self::away_from_seam(situation, situation.position)
                    && !self.rest_spot_is_busy(situation, situation.position)))
        {
            self.carried = PlacementIntent::SleepInPlace;
            return self.carried.clone();
        }
        self.carried = PlacementIntent::Hold;
        self.carried.clone()
    }

    fn depart(
        &mut self,
        destination: InterestDestination,
        reason: PlacementTravelReason,
        source_id: String,
        situation: &PetSituation,
    ) -> PlacementIntent {
        self.travel = Some(Travel {
            destination: destination.clone(),
            reason,
            source_id,
            started_at: situation.timestamp,
            saw_capture: situation.world.luminance.is_some(),
            leaves_video: false,
        });
        self.seat = Option::None;
        self.carried = PlacementIntent::Travel(destination, reason);
        self.carried.clone()
    }

    /// Beside an agent: a pet on a video gets off it before anything else is
    /// weighed, and one that is off it does not set out across it. No seat by
    /// the window is worth either. `docs/protected-video.md` 3.4.
    fn keep_off_video(&mut self, source_id: &str, situation: &PetSituation) -> Option<PlacementIntent> {
        if !is_on_video(situation) {
            let travel = self.travel.as_ref()?;
            if !walk_crosses_video(travel.destination.point, situation) {
                return Option::None;
            }
            // It started before the video did. Here is as good as anywhere.
            let saw_capture = travel.saw_capture;
            return Some(self.settle(source_id.to_owned(), saw_capture, situation.timestamp));
        }
        if self.travel.as_ref().is_some_and(|travel| travel.leaves_video) {
            return Option::None;
        }
        let point = self.way_off_video(situation)?;
        let display_id = situation
            .world
            .display_containing(point)
            .map_or_else(String::new, |display| display.id.clone());
        let destination = InterestDestination { point, display_id, score: 0.0 };
        let reason = PlacementTravelReason::CoveringWork;
        let intent = self.depart(destination, reason, source_id.to_owned(), situation);
        if let Some(travel) = &mut self.travel {
            travel.leaves_video = true;
        }
        Some(intent)
    }

    /// For a pet on a video, the nearest place off it, or else a corner. One
    /// that is on something else than the video counts as further than it is:
    /// from there the ordinary rules take the pet on. None for a pet that is
    /// not on a video, and for one already where it would be sent.
    fn way_off_video(&mut self, situation: &PetSituation) -> Option<WorldPoint> {
        let video = situation.video.as_ref()?;
        let (position, body) = (situation.position, situation.object_size);
        if !is_on_video(situation) {
            return Option::None;
        }
        if self.best_on_video.as_ref().is_some_and(|(known, at)| {
            std::sync::Arc::ptr_eq(known, video) && *at == position
        }) {
            return Option::None;
        }
        let within = situation.world.display_containing(position)?.visible_frame;
        // A walk is over a little short of its end, and has to be off by then.
        let slack = self.configuration.arrival_tolerance * 2.0;
        let roomy = WorldSize::new(body.width + slack, body.height + slack);
        // The cursor is often where the video is. A place it leaves free comes
        // first, but it does not get to keep the pet on the picture.
        let nearest = |places: &[(WorldPoint, f64)]| {
            let free: Vec<(WorldPoint, f64)> = places
                .iter()
                .copied()
                .filter(|(place, _)| {
                    walk_passes_pointer(*place, situation)
                        && situation.pointer_position.map_or(true, |pointer| {
                            pointer.distance(*place) >= situation.pointer_clearance
                        })
                })
                .collect();
            first_minimum(if free.is_empty() { places } else { &free }, |(place, further)| {
                place.distance(position) + further
            })
            .map(|(place, _)| *place)
        };
        let mut places: Vec<(WorldPoint, f64)> =
            video.rooms_off(within, roomy).map(|room| (room, ON_CONTENT_DISTANCE)).collect();
        if let Some(field) = &situation.world.luminance {
            places.extend(
                crate::clearance::ClearanceMap::new(field)
                    .rooms(within, body)
                    .filter(|room| !video.is_under(*room, roomy))
                    .map(|room| (room, 0.0)),
            );
        }
        if places.is_empty() {
            let safe = within.inset_by(body.width / 2.0, body.height / 2.0);
            let corners = [
                (WorldPoint::new(safe.min_x(), safe.max_y()), 0.0),
                (WorldPoint::new(safe.max_x(), safe.max_y()), 0.0),
                (WorldPoint::new(safe.min_x(), safe.min_y()), 0.0),
                (WorldPoint::new(safe.max_x(), safe.min_y()), 0.0),
            ];
            // In one already, it stays: the cursor does not chase it round.
            let is_here = |(corner, _): &(WorldPoint, f64)| {
                corner.distance(position) <= self.configuration.minimum_travel_distance
            };
            if corners.iter().any(is_here) {
                self.best_on_video = Some((video.clone(), position));
                return Option::None;
            }
            return nearest(&corners);
        }
        nearest(&places)
    }

    /// What to do when a reason to leave found no seat to leave for, which
    /// happens once seats under the cursor stop counting. A reason that says
    /// the spot is bad -- the caret, the user's text -- still has to be acted
    /// on, so the pet steps aside from the cursor instead. A walk the cursor
    /// blocked ends where the pet stands if that spot is fine, and steps aside
    /// if it is not. Anything else falls through to holding, as before.
    fn fallback(
        &mut self,
        reason: PlacementTravelReason,
        evaluation: Option<&SeatEvaluation>,
        judged: WorldPoint,
        saw_capture: bool,
        hint: &LocationHint,
        source_id: &str,
        situation: &PetSituation,
    ) -> Option<PlacementIntent> {
        let spot_is_bad = match reason {
            PlacementTravelReason::CoveringCaret | PlacementTravelReason::CoveringWork => true,
            PlacementTravelReason::SeatUnderPointer => {
                // The evaluation judged the seat being walked to. Whether the
                // walk may end here is a question about where the pet stands.
                // Watching the region is not asked: watching from a distance
                // until the cursor moves on is still watching.
                BasicInterestPositionPlanner::evaluate_seat(
                    situation.position,
                    hint,
                    &situation.world,
                    situation.position,
                    situation.pointer_position,
                    situation.pointer_clearance,
                    situation.object_size,
                )
                .map_or(false, |standing| {
                    standing.covers_caret
                        || standing.emptiness.unwrap_or(1.0) < self.configuration.hold_emptiness
                })
            }
            PlacementTravelReason::NewActivity
            | PlacementTravelReason::PlannedBlind
            | PlacementTravelReason::FollowedFocus => return Option::None,
        };
        if spot_is_bad {
            if let Some(destination) = BasicInterestPositionPlanner::step_aside(
                hint,
                &situation.world,
                situation.position,
                situation.pointer_position,
                situation.pointer_clearance,
                situation.object_size,
            ) {
                if self.accepts(&destination, evaluation, judged, reason, hint, situation) {
                    return Some(self.depart(destination, reason, source_id.to_owned(), situation));
                }
            }
        }
        if reason == PlacementTravelReason::SeatUnderPointer {
            // The walk cannot finish and there is nowhere better: it ends here.
            return Some(self.settle(source_id.to_owned(), saw_capture, situation.timestamp));
        }
        Option::None
    }

    /// Priorities 3 through 7, in order. Above them is only ownership, below
    /// them only staying put.
    fn departure_reason(
        &self,
        evaluation: Option<&SeatEvaluation>,
        saw_capture: bool,
        is_new: bool,
        situation: &PetSituation,
    ) -> Option<PlacementTravelReason> {
        if is_new {
            return Some(PlacementTravelReason::NewActivity);
        }
        // No answer is not a bad answer. Moving because the seat could not be
        // scored would walk the pet on exactly the screens it understands least.
        let evaluation = evaluation?;
        if evaluation.covers_caret {
            return Some(PlacementTravelReason::CoveringCaret);
        }
        if self.travel.is_some() && (evaluation.pointer_blocked || self.walk_is_blocked(situation)) {
            return Some(PlacementTravelReason::SeatUnderPointer);
        }
        if let Some(emptiness) = evaluation.emptiness {
            if emptiness < self.configuration.abandon_emptiness && self.dwell_elapsed(situation) {
                return Some(PlacementTravelReason::CoveringWork);
            }
        }
        if !saw_capture && situation.world.luminance.is_some() {
            return Some(PlacementTravelReason::PlannedBlind);
        }
        if !evaluation.watches_region {
            return Some(PlacementTravelReason::FollowedFocus);
        }
        if self.keeps_clear() && self.dwell_elapsed(situation) {
            if let (Some(field), Some(hint)) =
                (situation.world.luminance.as_ref(), situation.activity_hint.as_ref())
            {
                if let Some(destination) = self.destination(hint, situation) {
                    if crate::clearance::ClearanceMap::new(field).improves(
                        evaluation.point, destination.point, situation.object_size,
                    ) {
                        return Some(PlacementTravelReason::CoveringWork);
                    }
                }
            }
        }
        Option::None
    }

    fn dwell_elapsed(&self, situation: &PetSituation) -> bool {
        match &self.seat {
            Option::None => true,
            Some(seat) => situation.timestamp - seat.taken_at >= self.configuration.seat_dwell,
        }
    }

    fn accepts(
        &self,
        destination: &InterestDestination,
        evaluation: Option<&SeatEvaluation>,
        judged: WorldPoint,
        reason: PlacementTravelReason,
        hint: &LocationHint,
        situation: &PetSituation,
    ) -> bool {
        if self.keeps_clear() && situation.world.luminance.as_ref().is_some_and(|field| {
            crate::clearance::ClearanceMap::new(field).distance(destination.point, situation.object_size)
                .is_some_and(|distance| distance < 0.0)
        }) { return false; }
        if walk_crosses_video(destination.point, situation) {
            return false;
        }
        if !(situation.position.distance(destination.point)
            > self.configuration.minimum_travel_distance
            && destination.point.distance(judged) > self.configuration.reseat_distance)
        {
            return false;
        }

        match reason {
            PlacementTravelReason::CoveringWork => {
                // A seat that is genuinely empty ends this in one move: measured
                // on a real desktop a clear seat scores around 0.97, nowhere near
                // the bar it would have to fall back under to move the pet again.
                let replacement = BasicInterestPositionPlanner::evaluate_seat(
                    destination.point,
                    hint,
                    &situation.world,
                    situation.position,
                    situation.pointer_position,
                    situation.pointer_clearance,
                    situation.object_size,
                );
                if replacement
                    .as_ref()
                    .map(SeatEvaluation::is_holdable)
                    .unwrap_or(false)
                {
                    return true;
                }
                // Otherwise the pet would be trading one marginal seat for
                // another, and that trade has to be worth watching.
                let Some(evaluation) = evaluation else { return true };
                destination.score > evaluation.score + self.configuration.replacement_margin
            }
            PlacementTravelReason::NewActivity => {
                // Walking over is the point of this priority, but only when
                // there is somewhere better to be. Being on another display is a
                // reason and the score does not say so -- measured across two
                // displays the corner seat beat a clear one on the wrong screen
                // by 6.9, well under the margin -- so it is asked directly.
                let Some(evaluation) = evaluation else { return true };
                if !evaluation.watches_region {
                    return true;
                }
                if self.keeps_clear() && situation.world.luminance.as_ref().is_some_and(|field| {
                    crate::clearance::ClearanceMap::new(field).improves(
                        evaluation.point, destination.point, situation.object_size)
                }) { return true; }
                destination.score > evaluation.score + self.configuration.replacement_margin
            }
            PlacementTravelReason::CoveringCaret
            | PlacementTravelReason::SeatUnderPointer
            | PlacementTravelReason::PlannedBlind
            | PlacementTravelReason::FollowedFocus => true,
        }
    }

    fn settle(
        &mut self,
        source_id: String,
        saw_capture: bool,
        timestamp: f64,
    ) -> PlacementIntent {
        self.seat = Some(Seat { source_id, taken_at: timestamp, saw_capture });
        self.travel = Option::None;
        self.last_review_at = timestamp;
        self.carried = PlacementIntent::Hold;
        self.carried.clone()
    }

    /// Long enough for the walk plus the slowdown at every waypoint, and never
    /// so short that a legitimate cross-display trip counts as stuck.
    fn timeout(&self, travel: &Travel, situation: &PetSituation) -> f64 {
        let distance = situation.position.distance(travel.destination.point);
        8.0 + distance / swift_max(20.0, situation.walking_speed) * 2.0
    }

    /// Where a pet with no agent to sit beside sleeps. Rest decides when; this
    /// is the where, moved here from the rest lifecycle so that one place
    /// answers it and the walk to bed is a walk this table knows about.
    fn rest_verdict(&mut self, situation: &PetSituation) -> PlacementIntent {
        self.carried = PlacementIntent::Hold;
        self.parked_since = Option::None;
        match situation.rest_phase {
            RestPhase::Awake | RestPhase::Settling => PlacementIntent::Hold,
            RestPhase::Walking => self
                .rest_walk
                .map_or(PlacementIntent::Hold, PlacementIntent::RestAt),
            RestPhase::Seeking => {
                if self.rest_walk.is_some() {
                    return self.rest_arrival(situation, situation.position);
                }
                self.choose_rest_spot(situation)
            }
            RestPhase::Asleep => self.sleep_here(situation, situation.position),
        }
    }

    fn choose_rest_spot(&mut self, situation: &PetSituation) -> PlacementIntent {
        let position = situation.position;
        let away_from_seam = Self::away_from_seam(situation, position);
        let mut rest_world = situation.world.clone();
        rest_world.safe_zones = BasicSafeZonePlanner::safe_zones(&rest_world);
        // A bed whose walk passes the cursor is never reached: the pet wakes on
        // the way, sits down again just outside the cursor's reach, and this
        // picked the same bed again (`docs/requests.md` B10). Strolls and seats
        // have kept clear of the cursor all along; the bed was the one walk
        // that did not.
        let reachable = |point: WorldPoint| {
            !walk_crosses_video(point, situation)
                && match situation.pointer_position {
                    Some(pointer) if situation.pointer_wake_distance > 0.0 => {
                        walk_keeps_clear(position, point, pointer, situation.pointer_wake_distance)
                    }
                    _ => true,
                }
        };
        if situation.is_roaming_enabled {
            if let Some(point) = self.way_off_video(situation) {
                self.rest_walk = Some(point);
                return PlacementIntent::RestAt(point);
            }
        }
        let destination = BasicSafeZonePlanner::clear_destination(
            &rest_world,
            position,
            situation.pointer_position,
            situation.object_size,
            &reachable,
        );

        if away_from_seam {
            if let Some(field) = situation.world.luminance.as_ref() {
                let map = crate::clearance::ClearanceMap::new(field);
                if map.distance(position, situation.object_size).is_some_and(|distance| distance >= 0.0)
                    && !destination.as_ref().is_some_and(|destination| {
                        map.improves(position, destination.point, situation.object_size)
                    })
                {
                    return self.sleep_here(situation, position);
                }
            }
        }

        let Some(destination) = destination else {
            return PlacementIntent::NoRestSpot;
        };
        if !situation.is_roaming_enabled {
            return self.sleep_here(situation, position);
        }
        self.rest_walk = Some(destination.point);
        PlacementIntent::RestAt(destination.point)
    }

    /// The walk to bed is over, wherever it ended. Called by the rest
    /// lifecycle on the tick the route runs out, because that happens after
    /// `decide` and a pet that has arrived lies down now, not a tick later.
    pub fn rest_arrival(&mut self, situation: &PetSituation, position: WorldPoint) -> PlacementIntent {
        self.rest_walk = Option::None;
        self.sleep_here(situation, position)
    }

    fn sleep_here(&mut self, situation: &PetSituation, position: WorldPoint) -> PlacementIntent {
        if self.rest_spot_is_busy(situation, position) {
            PlacementIntent::NoRestSpot
        } else {
            PlacementIntent::SleepInPlace
        }
    }

    /// Whether content lies under the body at `position`. Cannot-tell reads as
    /// clear: no capture is not evidence of text.
    fn rest_spot_is_busy(&mut self, situation: &PetSituation, position: WorldPoint) -> bool {
        if let Some((point, size, busy)) = self.rest_check {
            if point == position && size == situation.object_size {
                return busy;
            }
        }
        let busy = situation.world.luminance.as_ref().is_some_and(|field| {
            crate::clearance::ClearanceMap::new(field)
                .distance(position, situation.object_size)
                .is_some_and(|distance| distance < 0.0)
        });
        self.rest_check = Some((position, situation.object_size, busy));
        busy
    }

    /// The capture changed, so what was under the pet may have too. The caller
    /// says so because it already compares the fields; macOS hands over the
    /// same one every tick and rebuilding the map for it was measurable.
    pub fn forget_rest_check(&mut self) {
        self.rest_check = Option::None;
    }

    #[cfg(test)]
    pub(crate) fn has_rest_check(&self) -> bool {
        self.rest_check.is_some()
    }

    #[cfg(test)]
    pub(crate) fn rest_walk(&self) -> Option<WorldPoint> {
        self.rest_walk
    }

    /// Off the margin kept clear along an edge two displays share. The
    /// situation's world already carries the placement frames.
    fn away_from_seam(situation: &PetSituation, position: WorldPoint) -> bool {
        situation.world.display_containing(position).is_some_and(|display| {
            display
                .visible_frame
                .inset_by(situation.object_size.width / 2.0, situation.object_size.height / 2.0)
                .contains(position)
        })
    }

    /// Priorities 10 and 11. Wandering is where the pet spends most of its life,
    /// so it passes the same emptiness bar as an interest seat -- a rule that
    /// only applied to agent seats left most of the day unruled.
    fn stroll_verdict(&mut self, situation: &PetSituation) -> PlacementIntent {
        self.carried = PlacementIntent::Hold;
        // Neither the roaming pause nor the dwell is waited for: a paragraph
        // under the pet can be read round it, and a video cannot.
        if situation.is_roaming_enabled && !situation.is_walking && !situation.is_resting {
            if let Some(point) = self.way_off_video(situation) {
                return PlacementIntent::Escape(point);
            }
        }
        let (true, Some(_)) = (situation.is_roaming_enabled, situation.stroll_candidates.first()) else {
            self.parked_since = Option::None;
            return self.carried.clone();
        };
        if situation.is_walking || situation.is_resting {
            self.parked_since = Option::None;
            return self.carried.clone();
        }
        if self.parked_since.is_none() {
            self.parked_since = Some(situation.timestamp);
        }

        // A glance that has lasted is reason enough to go, without waiting for
        // the roaming pause: the runtime pushes the stroll clock on through
        // every glancing tick, so the due stroll `decide` turns into a walk
        // away never came, and a cursor left beside the pet was stared at for
        // as long as it stayed (`docs/requests.md` B11, `docs/placement.md` 3.8).
        let bored = self.keeps_clear() && self.is_bored(situation);
        if situation.is_stroll_due || bored {
            if situation.timestamp - self.stroll_refused_at < STROLL_RETRY {
                return self.carried.clone();
            }
            let intent = match self.comfortable(situation) {
                // No capture: the caller's first draw, unjudged, as it always
                // was -- unless the cursor is in the way of every one of them.
                Option::None | Some(ComfortPick::Unjudged) => {
                    let Some(first) = self.reachable(situation).into_iter().next() else {
                        return self.carried.clone();
                    };
                    PlacementIntent::Stroll(first)
                }
                Some(ComfortPick::Clear(point)) => PlacementIntent::Stroll(point),
                Some(ComfortPick::Marginal(point)) => {
                    if self.keeps_clear() {
                        if situation.video.is_some() {
                            self.stroll_refused_at = situation.timestamp;
                        }
                        return self.carried.clone();
                    }
                    // Nothing on offer is off content. Walking from a clean
                    // spot onto someone's paragraph is worse than not walking,
                    // so the stroll is declined and asked again next tick with
                    // fresh draws. From a covered spot the least bad one still
                    // wins, because refusing to move is not an answer there.
                    if self.standing_clear(situation) {
                        return self.carried.clone();
                    }
                    PlacementIntent::Stroll(point)
                }
            };
            self.parked_since = Option::None;
            // Deliberately not stored in `carried`: a stroll is acted on once,
            // and repeating it between review beats would relay the same walk.
            return intent;
        }

        // The pause between walks is the whole point of roaming, and it is also
        // long enough for the user to scroll a paragraph under a pet that is
        // just sitting there. Nothing else is watching during it, so this is.
        let Some(field) = situation.world.luminance.as_ref() else {
            return self.carried.clone();
        };
        let Some(parked_since) = self.parked_since else {
            return self.carried.clone();
        };
        if !(situation.timestamp - parked_since >= self.configuration.seat_dwell) {
            return self.carried.clone();
        }
        let Some(score) = VisualEmptiness::score(
            frame(situation.position, situation.object_size),
            field,
        ) else {
            return self.carried.clone();
        };
        if !(score < self.configuration.hold_emptiness) {
            return self.carried.clone();
        }
        // Only somewhere genuinely clear, for the same reason a seat is:
        // trading one covered spot for another just paces the pet.
        let Some(ComfortPick::Clear(escape)) = self.comfortable(situation) else {
            return self.carried.clone();
        };
        if !(situation.position.distance(escape) > self.configuration.minimum_travel_distance) {
            return self.carried.clone();
        }

        // `parked_since` deliberately survives this. The decision is only worth
        // making if it is still here when it can be acted on, and `decide`
        // throws away every answer while the pointer owns the pet -- so
        // clearing the dwell here meant a cursor drifting past at the wrong
        // moment restarted the wait, over and over, and the pet kept the
        // paragraph it was supposed to be leaving. Walking clears it instead,
        // at the top of this function, which is the point at which the answer
        // has actually been used.
        PlacementIntent::Escape(escape)
    }

    /// Whether the spot the pet stands on is one it may keep. Cannot-tell
    /// reads as no here: a stroll declined from an unjudged spot would be
    /// declined forever, since the same field judges the candidates.
    fn standing_clear(&self, situation: &PetSituation) -> bool {
        situation
            .world
            .luminance
            .as_ref()
            .and_then(|field| {
                VisualEmptiness::score(frame(situation.position, situation.object_size), field)
            })
            .map_or(false, |score| score >= self.configuration.hold_emptiness)
    }

    /// The roaming pick: the caller's random draws first, then a fixed sweep
    /// of the display the pet is on. Six draws biased to the bottom of the
    /// screen rarely land in the middle of the desktop's one clear patch, and
    /// the sweep is what finds it. It comes second so a draw that is just as
    /// clear keeps the walk aimless, and it draws nothing from the caller's
    /// random stream, so what roaming does without a capture is unchanged.
    fn comfortable(&self, situation: &PetSituation) -> Option<ComfortPick> {
        situation.world.luminance.as_ref().map(|field| {
            let mut points = self.reachable(situation);
            points.extend(
                Self::sweep(situation)
                    .into_iter()
                    .filter(|point| self.path_avoids_pointer(*point, situation)),
            );
            if self.keeps_clear() {
                // Where the pet stands is not somewhere to walk to. The runtime
                // drops such draws from its own candidates, which never covered
                // the sweep added here: a pet parked on a grid point was handed
                // that point back every two seconds for as long as it ranked
                // clearest.
                points.retain(|point| {
                    situation.position.distance(*point) >= self.configuration.minimum_travel_distance
                        && !walk_crosses_video(*point, situation)
                });
                let best = crate::clearance::ClearanceMap::new(field).best(&points, situation.object_size);
                return best.first().map_or(ComfortPick::Marginal(situation.position), |index| {
                    ComfortPick::Clear(points[*index])
                });
            }
            VisualEmptiness::most_comfortable(
                &points,
                situation.object_size,
                field,
                self.configuration.hold_emptiness,
            )
        })
    }

    /// Whether the glance has gone on long enough for a stroll to end it.
    fn is_bored(&self, situation: &PetSituation) -> bool {
        self.watching_since
            .map_or(false, |since| situation.timestamp - since >= GLANCE_PATIENCE)
    }

    /// The caller's draws whose walk does not run into the cursor.
    fn reachable(&self, situation: &PetSituation) -> Vec<WorldPoint> {
        situation
            .stroll_candidates
            .iter()
            .copied()
            .filter(|point| self.path_avoids_pointer(*point, situation))
            .collect()
    }

    /// Whether the straight walk to `point` stays outside the pointer
    /// clearance. A seat past the cursor is as unreachable as a seat under it:
    /// the glance band stops the pet on the way, the cursor then owns it, and
    /// once released it picks the same seat and walks into the cursor again.
    /// A pet already inside the band is only refused walks that bring it
    /// closer, so it can always leave. A walk that ends a glance the pet has
    /// tired of has to end well clear of the cursor -- `BORED_DISTANCE_SCALE`
    /// clearances away -- or it is a shuffle, not a leaving.
    fn path_avoids_pointer(&self, point: WorldPoint, situation: &PetSituation) -> bool {
        let Some(pointer) = situation.pointer_position else { return true };
        if !(situation.pointer_clearance > 0.0) {
            return true;
        }
        if self.is_bored(situation)
            && pointer.distance(point) < situation.pointer_clearance * BORED_DISTANCE_SCALE
        {
            return false;
        }
        walk_keeps_clear(situation.position, point, pointer, situation.pointer_clearance)
    }

    /// Bottom row first, matching the bias of the random draws.
    fn sweep(situation: &PetSituation) -> Vec<WorldPoint> {
        const COLUMNS: usize = 7;
        const ROWS: usize = 5;
        let position = situation.position;
        let Some(display) = situation
            .world
            .display_containing(position)
            .or_else(|| situation.world.nearest_display(position))
        else {
            return Vec::new();
        };
        let safe = display.visible_frame.inset_by(
            situation.object_size.width / 2.0 + 18.0,
            situation.object_size.height / 2.0 + 12.0,
        );
        if safe.is_empty() {
            return Vec::new();
        }
        let mut points = Vec::with_capacity(COLUMNS * ROWS);
        for row in (0..ROWS).rev() {
            let y = safe.min_y() + safe.size.height * (row as f64 + 0.5) / ROWS as f64;
            for column in 0..COLUMNS {
                let x = safe.min_x() + safe.size.width * (column as f64 + 0.5) / COLUMNS as f64;
                points.push(WorldPoint::new(x, y));
            }
        }
        points
    }
}

/// How far outside the evade distance the way to a seat has to stay. A walk
/// that grazes the line would cross it as often as not.
const WALK_PAST_SCALE: f64 = 1.1;

fn is_on_video(situation: &PetSituation) -> bool {
    situation
        .video
        .as_ref()
        .is_some_and(|video| video.is_under(situation.position, situation.object_size))
}

/// Whether the walk to `point` goes over a video, or ends on it. The way out
/// of one is no such walk: `way_off_video` is asked for that.
fn walk_crosses_video(point: WorldPoint, situation: &PetSituation) -> bool {
    let Some(video) = &situation.video else { return false };
    let mut from = situation.position;
    DisplayTopology::new(situation.world.displays.clone())
        .route(from, point)
        .waypoints
        .into_iter()
        .any(|next| video.is_crossed(std::mem::replace(&mut from, next), next, situation.object_size))
}

/// Whether the walk to a seat gets past the cursor without the pet backing off
/// from it. Follows the route the runtime will take, because a seat on another
/// display is reached through the seam and not in a straight line.
fn walk_passes_pointer(seat: WorldPoint, situation: &PetSituation) -> bool {
    let Some(pointer) = situation.pointer_position else { return true };
    if !(situation.pointer_evade_distance > 0.0) {
        return true;
    }
    let clearance = situation.pointer_evade_distance * WALK_PAST_SCALE;
    let mut from = situation.position;
    DisplayTopology::new(situation.world.displays.clone())
        .route(from, seat)
        .waypoints
        .into_iter()
        .all(|next| walk_keeps_clear(std::mem::replace(&mut from, next), next, pointer, clearance))
}

/// Whether the straight walk from `from` to `to` stays `clearance` away from
/// the cursor. A pet already inside that radius is only refused walks that
/// bring it closer, so it can always leave. Straight, although a route across
/// displays bends: on one display the two are the same walk (3.2.4).
fn walk_keeps_clear(from: WorldPoint, to: WorldPoint, pointer: WorldPoint, clearance: f64) -> bool {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let length_squared = dx * dx + dy * dy;
    let t = if length_squared > 0.0 {
        clamped(((pointer.x - from.x) * dx + (pointer.y - from.y) * dy) / length_squared, 0.0, 1.0)
    } else {
        0.0
    };
    let closest_x = from.x + dx * t;
    let closest_y = from.y + dy * t;
    let closest = ((pointer.x - closest_x) * (pointer.x - closest_x)
        + (pointer.y - closest_y) * (pointer.y - closest_y))
        .sqrt();
    !(closest < swift_min(clearance, pointer.distance(from)))
}

fn frame(point: WorldPoint, size: WorldSize) -> WorldRect {
    WorldRect::new(
        point.x - size.width / 2.0,
        point.y - size.height / 2.0,
        size.width,
        size.height,
    )
}
