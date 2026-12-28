// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! The activity half of `RoamlingRuntime`, ported from
//! `Sources/RoamlingEngine/RoamlingRuntime.swift`.
//!
//! Which agent the pet is watching, what it has been told to wear, and what it
//! still owes the user when it arrives. All of that survived between ticks as
//! seven fields on the runtime, and every one of them was written by more than
//! one code path.
//!
//! What it cannot do is move the pet: the movement, behaviour and placement
//! handles belong to the caller for now. So it answers in effects, in the order
//! the Swift original performed them. When the rest of the runtime comes over,
//! these become direct calls and the list goes away.

use std::collections::BTreeMap;

use crate::activity::{
    ActivityLifetime, ActivitySourceType, CompanionEvent, CompanionEventKind, CompanionReaction,
    ReactingBehavior, UserContext,
};
use crate::attention::{AttentionModel, ReactionPolicy};
use crate::geometry::WorldRect;
use crate::source_state::{
    reaction_for, sustained_reaction, SourceLevel, SourceStates, StateDeclaration, Transition,
};
use crate::world::LocationHint;

/// One thing the caller must do, in the order the Swift original did it.
#[derive(Debug, Clone, PartialEq)]
pub enum ActivityEffect {
    /// Wake the pet, because what arrived is worth getting up for.
    CancelRest,
    /// The trip is off but the window is still the one being watched.
    SettleInPlace {
        source_id: String,
    },
    /// `movement.cancelRoute(stop: false)`.
    CancelRoute,
    SetNextWanderAt {
        timestamp: f64,
    },
    /// `behavior.handle(.reaction(_))`.
    ApplyReaction {
        reaction: CompanionReaction,
    },
    /// Ask the platform for a fresh capture near the window being watched.
    RequestLuminance {
        region: WorldRect,
    },
}

/// Whether a state-shaped source may have the pet right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeskAccess {
    Free,
    /// Asleep, or still getting up.
    Resting,
    /// In the middle of telling the user that something ended: a finished
    /// turn, a failed one, a goodbye. An agent next in line waits for `Idle`;
    /// this is the same wait for the desk, which is declared twice a second
    /// and used to take the seat on the very tick the turn finished.
    Telling,
}

/// Routine tool completions are useful as adapter-level evidence but do not
/// deserve attention changes or visible reactions on their own.
const ROUTINE_POSITIVE_INTENSITY: f64 = 0.15;

/// Whether an event without a window of its own is worth asking the platform
/// where its window is. The query costs a synchronous round trip, so the rule
/// lives here and the call stays with the caller.
pub fn wants_window_hint(kind: CompanionEventKind) -> bool {
    matches!(
        kind,
        CompanionEventKind::ActivityStarted
            | CompanionEventKind::HighIntensity
            | CompanionEventKind::AttentionRequired
            | CompanionEventKind::Present
    )
}

#[derive(Debug, Default)]
pub struct ActivityDirector {
    attention: AttentionModel,
    reactions: ReactionPolicy,
    states: SourceStates,
    /// The latest state change for each source that has not reached the pet.
    /// Unlike event `pending`, these do not compete in attention.
    state_transitions: BTreeMap<String, Transition>,
    /// Keyed by source and iterated in key order. It was a dictionary, and
    /// Swift randomizes dictionary order per process, so on a tie between two
    /// agents the pet watched whichever one the launch happened to pick.
    recent: BTreeMap<String, CompanionEvent>,
    pending: Option<CompanionEvent>,
    last_dispatched_id: Option<String>,
    active_source_id: Option<String>,
    /// What kind of source `active_source_id` is. Set and cleared with it.
    active_source_type: Option<ActivitySourceType>,
    hint: Option<LocationHint>,
    heard_at: f64,
    active_reaction: Option<CompanionReaction>,
    arrival_reaction: Option<CompanionReaction>,
    /// Off in the ported contract, which the Swift original is compared
    /// against; on in the shipping runtime. See `keeping_pending_current`.
    keeps_pending_current: bool,
    /// Off in the ported contract, on in the shipping runtime. See
    /// `resuming_after_approval`.
    resumes_after_approval: bool,
    /// Off in the ported contract, on in the shipping runtime. See
    /// `dropping_arrival_on_setback`.
    drops_arrival_on_setback: bool,
}

impl ActivityDirector {
    /// A waiting event is replaced by a later one from the same source, even
    /// one that would not have woken the pet. The runtime holds events back
    /// for the whole of getting up, and an agent does not stand still for
    /// that long: asked for approval, answered, and working again inside the
    /// stretch, it left the pet asking for an approval already given until
    /// its next event, which can be minutes.
    /// Routine progress from the agent the pet is asking on behalf of ends the
    /// asking. No hook says an approval was granted; the only thing heard
    /// afterwards is the approved tool finishing, a `Positive` too small to
    /// be an event. Dropped like any other, it left the pet asking until the
    /// agent's *next* tool -- through the whole run of the one it had asked
    /// about, which under Codex's auto-review was every run, and which kept
    /// the pet from ever sleeping beside one.
    pub fn resuming_after_approval(mut self) -> Self {
        self.resumes_after_approval = true;
        self
    }

    pub fn keeping_pending_current(mut self) -> Self {
        self.keeps_pending_current = true;
        self
    }

    /// A tool that fails while the pet is walking over ends what the walk was
    /// going to finish with. Owed any longer, the hop or the work goes on over
    /// the slump one tick in, and nobody sees the pet notice the failure.
    pub fn dropping_arrival_on_setback(mut self) -> Self {
        self.drops_arrival_on_setback = true;
        self
    }

    pub fn is_watching_window(&self) -> bool {
        self.active_source_id.is_some() && self.hint.is_some()
    }

    pub fn active_source_id(&self) -> Option<&str> {
        self.active_source_id.as_deref()
    }

    pub fn hint(&self) -> Option<&LocationHint> {
        self.hint.as_ref()
    }

    pub fn has_arrival_reaction(&self) -> bool {
        self.arrival_reaction.is_some()
    }

    /// The event the director last acted on. The working-app source reads it
    /// to tell whether its greeting has reached the pet at all: an event that
    /// is queued for a pet in the user's hand, passed over for a sleeping one,
    /// or outranked by an agent has not been dispatched, and nothing about the
    /// seat says so -- the seat is often that source's already.
    pub fn last_dispatched_id(&self) -> Option<&str> {
        self.last_dispatched_id.as_deref()
    }

    /// The event queued for the pet once it is free, if any. Read only by the
    /// switch-over test, which counts the queued desk words it sees dropped
    /// for an agent on duty rather than trusting a random script to reach
    /// them.
    pub fn pending_event_id(&self) -> Option<&str> {
        self.pending.as_ref().map(|event| event.id.as_str())
    }

    /// What the pet wears while it simply sits beside a working agent. Only a
    /// lasting condition qualifies; the caller checks `is_ongoing`.
    pub fn sustained_reaction(&self) -> Option<CompanionReaction> {
        self.active_reaction
    }

    /// An agent has asked the user something and is stopped until it is
    /// answered. A desk that went quiet wears the same tilt and is not this.
    pub fn is_agent_waiting(&self) -> bool {
        self.active_source_type == Some(ActivitySourceType::Agent)
            && self.active_reaction == Some(CompanionReaction::Paw)
    }

    /// Declares what a state-shaped source is doing now. Repeated declarations
    /// refresh the source without replaying its transition reaction.
    pub fn declare_state(
        &mut self,
        declaration: StateDeclaration,
        access: DeskAccess,
        now: f64,
    ) -> Vec<ActivityEffect> {
        if let Some(mut transition) = self.states.declare(declaration, now) {
            // A first-typing greeting stays owed while an agent or rest keeps
            // it from the pet, even if the source moves on to Paused before
            // the seat is available. Away deliberately replaces it: there is
            // no late greeting after the sitting itself has ended.
            if transition.to != SourceLevel::Away
                && transition.milestone.is_none()
                && self
                    .state_transitions
                    .get(&transition.source_id)
                    .is_some_and(|pending| {
                        pending.milestone == Some(crate::source_state::Milestone::SittingStarted)
                    })
            {
                transition.milestone = Some(crate::source_state::Milestone::SittingStarted);
            }
            self.state_transitions
                .insert(transition.source_id.clone(), transition);
        }
        self.apply_state_transitions(access, now)
    }

    /// Expires state-shaped sources whose declarations stopped arriving.
    pub fn expire_states(&mut self, access: DeskAccess, now: f64) -> Vec<ActivityEffect> {
        for transition in self.states.expire(now) {
            self.state_transitions
                .insert(transition.source_id.clone(), transition);
        }
        self.apply_state_transitions(access, now)
    }

    /// The event this arrived as, already located: the caller resolves the
    /// window, because that is a platform query.
    pub fn handle_event(
        &mut self,
        event: CompanionEvent,
        is_held_by_pointer: bool,
        is_resting: bool,
        random_unit: f64,
        now: f64,
    ) -> Vec<ActivityEffect> {
        let mut effects = Vec::new();
        if event.kind == CompanionEventKind::Positive
            && event.intensity < ROUTINE_POSITIVE_INTENSITY
        {
            if self.resumes_after_approval
                && self.active_source_id.as_deref() == Some(event.source_id.as_str())
                && self.active_reaction == Some(CompanionReaction::Paw)
            {
                self.resume_after_approval(&event, is_resting, now, &mut effects);
            }
            return effects;
        }

        if matches!(
            event.kind,
            CompanionEventKind::ActivityEnded | CompanionEventKind::Idle
        ) {
            self.recent.remove(&event.source_id);
            if self.attention.current_source_id() == Some(event.source_id.as_str()) {
                self.attention.clear(now);
                self.last_dispatched_id = None;
            }
            if self.active_source_id.as_deref() == Some(event.source_id.as_str()) {
                self.clear_active(now, &mut effects);
                self.apply_reaction(CompanionReaction::Calm, is_resting, now, &mut effects);
            }
            self.queue_next_candidate(now);
            return effects;
        }

        self.recent.insert(event.source_id.clone(), event);
        let live = self.candidates(now);
        let Some(selected_id) = self.attention.select(&live, now).map(|event| event.id) else {
            return effects;
        };
        let Some(selected) = live.iter().find(|event| event.id == selected_id).cloned() else {
            return effects;
        };
        if Some(selected.id.as_str()) == self.last_dispatched_id.as_deref() {
            return effects;
        }

        if is_held_by_pointer {
            self.pending = Some(selected);
            return effects;
        }
        if is_resting {
            if !selected.kind.wakes_resting_pet() {
                if self.keeps_pending_current
                    && self
                        .pending
                        .as_ref()
                        .is_some_and(|waiting| waiting.source_id == selected.source_id)
                {
                    self.pending = Some(selected);
                }
                return effects;
            }
            effects.push(ActivityEffect::CancelRest);
            self.pending = Some(selected);
            return effects;
        }
        self.dispatch(
            selected,
            is_held_by_pointer,
            is_resting,
            random_unit,
            now,
            &mut effects,
        );
        effects
    }

    /// A Stop hook cannot run for a session that was interrupted or killed, and
    /// driving agents from a GUI is exactly how that happens. Without this the
    /// pet stays on duty forever: never roaming, and able to sleep only while
    /// its seat keeps scoring clear.
    pub fn expire_silent(&mut self, is_resting: bool, now: f64) -> Vec<ActivityEffect> {
        let mut effects = Vec::new();
        if self.active_source_id.is_none()
            || !ActivityLifetime::has_fallen_silent(self.heard_at, now)
        {
            return effects;
        }
        self.clear_active(now, &mut effects);
        self.apply_reaction(CompanionReaction::Calm, is_resting, now, &mut effects);
        effects
    }

    pub fn resume_pending_if_ready(
        &mut self,
        is_idle: bool,
        is_held_by_pointer: bool,
        is_resting: bool,
        random_unit: f64,
        now: f64,
    ) -> Vec<ActivityEffect> {
        let mut effects = Vec::new();
        if !is_idle {
            return effects;
        }
        let Some(event) = self.pending.take() else {
            return effects;
        };
        // Queued before an agent came back on duty: the agent finished, the
        // desk's word was next, and the agent started again while the pet was
        // still busy. Nothing re-reads the queue against `candidates`, so the
        // word took the agent's seat the moment the pet was free. Dropped, not
        // kept: it is still in `recent` for when the agent lets go, and the
        // desk says it again meanwhile (plan §9.6b).
        if event.source_type == ActivitySourceType::System && self.agent_on_duty(now) {
            return effects;
        }
        self.dispatch(
            event,
            is_held_by_pointer,
            is_resting,
            random_unit,
            now,
            &mut effects,
        );
        effects
    }

    /// The reaction an event asked for is owed to the user until the pet
    /// settles, whether it walked to a new seat or kept the one it had.
    pub fn deliver_arrival_reaction(&mut self, is_resting: bool, now: f64) -> Vec<ActivityEffect> {
        let mut effects = Vec::new();
        let reaction = self
            .arrival_reaction
            .or(self.active_reaction)
            .unwrap_or(CompanionReaction::Observe);
        self.arrival_reaction = None;
        self.apply_reaction(reaction, is_resting, now, &mut effects);
        effects
    }

    /// Re-applies the lasting condition the pet is wearing while it holds a
    /// seat. A moment is delivered once; only `is_ongoing` reactions repeat.
    pub fn sustain_on_seat(&mut self, is_resting: bool, now: f64) -> Vec<ActivityEffect> {
        let mut effects = Vec::new();
        let Some(sustained) = self.active_reaction else {
            return effects;
        };
        if !sustained.is_ongoing() {
            return effects;
        }
        self.apply_reaction(sustained, is_resting, now, &mut effects);
        effects
    }

    fn apply_state_transitions(&mut self, access: DeskAccess, now: f64) -> Vec<ActivityEffect> {
        let mut effects = Vec::new();

        if self.agent_on_duty(now) {
            // A sitting that ended beside an agent was never the pet's. Do not
            // leave its goodbye waiting to appear after the agent finishes.
            self.state_transitions
                .retain(|_, transition| transition.to != SourceLevel::Away);
            return effects;
        }

        if access == DeskAccess::Telling {
            // Same rule for a sitting that ends inside the agent's last word:
            // its goodbye would follow the cheer. Only the wave goes; the
            // departure itself still has a seat to give back.
            for transition in self.state_transitions.values_mut() {
                if transition.to == SourceLevel::Away {
                    transition.milestone = None;
                }
            }
            return effects;
        }

        if access == DeskAccess::Resting {
            let goodbye_is_waiting = self.state_transitions.values().any(|transition| {
                reaction_for(transition.source_type, transition)
                    == Some(CompanionReaction::Greet)
            });
            if goodbye_is_waiting {
                effects.push(ActivityEffect::CancelRest);
            }
            return effects;
        }

        let ended: Vec<String> = self
            .state_transitions
            .iter()
            .filter(|(_, transition)| transition.to == SourceLevel::Away)
            .map(|(source_id, _)| source_id.clone())
            .collect();
        let mut said_goodbye = false;
        for source_id in ended {
            let transition = self
                .state_transitions
                .remove(&source_id)
                .expect("the transition key came from this table");
            let reaction = reaction_for(transition.source_type, &transition);
            let owned_seat = self.active_source_id.as_deref() == Some(source_id.as_str());
            if let Some(reaction) = reaction {
                // The goodbye is worn where the pet is, before the source lets
                // go of its seat. It also applies after a prior quiet release.
                self.apply_reaction(reaction, false, now, &mut effects);
                said_goodbye = true;
            }
            if owned_seat {
                self.clear_active(now, &mut effects);
                if reaction.is_none() {
                    // Releasing a quiet or paused seat must also leave the
                    // ongoing picture; this is seat mechanics, not a state
                    // transition reaction.
                    self.apply_reaction(CompanionReaction::Calm, false, now, &mut effects);
                }
            }
        }

        if said_goodbye {
            // Whoever is next in front gets the pet once it has been waved.
            return effects;
        }

        let Some(winner) = self.states.winner(now).cloned() else {
            return effects;
        };
        let transition = self.state_transitions.remove(&winner.source_id);
        if self.active_source_id.as_deref() != Some(winner.source_id.as_str())
            || transition.is_some()
        {
            self.begin_watching_state(&winner, transition.as_ref(), now, &mut effects);
        } else {
            // Focus and the approximate window can move without changing the
            // source level. They are current facts, not transition reactions.
            if winner.hint.is_some() {
                self.hint = winner.hint;
            }
            self.heard_at = now;
            self.active_reaction = sustained_reaction(winner.source_type, winner.level);
        }
        effects
    }

    fn begin_watching_state(
        &mut self,
        declaration: &StateDeclaration,
        transition: Option<&Transition>,
        now: f64,
        effects: &mut Vec<ActivityEffect>,
    ) {
        let sustained = sustained_reaction(declaration.source_type, declaration.level);
        let arrival = transition
            .and_then(|transition| reaction_for(declaration.source_type, transition))
            .or(sustained)
            // A quiet seat has no authored reaction. `Calm` is the existing
            // mechanical landing that ends the walk in idle.
            .or(Some(CompanionReaction::Calm));
        self.begin_watching_source(
            &declaration.source_id,
            declaration.source_type,
            declaration.hint.as_ref(),
            sustained,
            arrival,
            false,
            now,
            effects,
        );
    }

    fn dispatch(
        &mut self,
        event: CompanionEvent,
        is_held_by_pointer: bool,
        is_resting: bool,
        random_unit: f64,
        now: f64,
        effects: &mut Vec<ActivityEffect>,
    ) {
        self.last_dispatched_id = Some(event.id.clone());
        if self.active_source_id.is_none()
            || self.active_source_id.as_deref() == Some(event.source_id.as_str())
        {
            self.heard_at = now;
        }
        let behavior = if is_held_by_pointer {
            ReactingBehavior::Caught
        } else {
            ReactingBehavior::Other
        };
        let reaction = self.reactions.reaction(
            &event,
            event.context.unwrap_or(UserContext::Idle),
            behavior,
            random_unit,
            now,
        );

        match event.kind {
            // The hop is the whole reaction. What the pet wears afterwards is
            // stillness, because Petdex's `jumping` is a duration state and the
            // next hook event -- a tool starting -- is a beat away.
            CompanionEventKind::ActivityStarted => self.begin_watching(
                &event,
                CompanionReaction::Observe,
                reaction.unwrap_or(CompanionReaction::Spark),
                is_resting,
                now,
                effects,
            ),
            CompanionEventKind::Inspecting => self.begin_watching(
                &event,
                CompanionReaction::Observe,
                reaction.unwrap_or(CompanionReaction::Observe),
                is_resting,
                now,
                effects,
            ),
            CompanionEventKind::HighIntensity => self.begin_watching(
                &event,
                CompanionReaction::Work,
                reaction.unwrap_or(CompanionReaction::Work),
                is_resting,
                now,
                effects,
            ),
            // The paw is sustained too: the agent stays blocked until the user
            // answers, so the pet has to keep asking rather than drift off it.
            CompanionEventKind::AttentionRequired => self.begin_watching(
                &event,
                CompanionReaction::Paw,
                reaction.unwrap_or(CompanionReaction::Paw),
                is_resting,
                now,
                effects,
            ),
            // Walk over and sit, wearing nothing. Every dispatch re-arms the
            // arrival reaction and a seated pet puts it on, so a kind that is
            // re-sent each minute can only wear what replays invisibly: `Calm`,
            // which is plain `idle`.
            CompanionEventKind::Present => self.begin_watching(
                &event,
                CompanionReaction::Calm,
                reaction.unwrap_or(CompanionReaction::Calm),
                is_resting,
                now,
                effects,
            ),
            CompanionEventKind::Positive => {
                if let Some(reaction) = reaction {
                    self.apply_reaction(reaction, is_resting, now, effects);
                }
            }
            CompanionEventKind::Achievement => {
                self.clear_active(now, effects);
                self.apply_reaction(
                    reaction.unwrap_or(CompanionReaction::Glance),
                    is_resting,
                    now,
                    effects,
                );
                self.finish_transient(&event, now);
            }
            CompanionEventKind::Negative => {
                self.clear_active(now, effects);
                self.apply_reaction(
                    reaction.unwrap_or(CompanionReaction::Sad),
                    is_resting,
                    now,
                    effects,
                );
                self.finish_transient(&event, now);
            }
            CompanionEventKind::Setback => {
                self.active_source_id = Some(event.source_id.clone());
                self.active_source_type = Some(event.source_type);
                self.heard_at = now;
                self.active_reaction = Some(CompanionReaction::Observe);
                // The trip is off but the window is still the one being
                // watched, so the hint stays and the seat keeps being judged
                // where the pet is.
                if self.drops_arrival_on_setback {
                    self.arrival_reaction = None;
                }
                effects.push(ActivityEffect::SettleInPlace {
                    source_id: event.source_id.clone(),
                });
                effects.push(ActivityEffect::CancelRoute);
                self.apply_reaction(
                    reaction.unwrap_or(CompanionReaction::Sad),
                    is_resting,
                    now,
                    effects,
                );
            }
            CompanionEventKind::ActivityEnded
            | CompanionEventKind::Calm
            | CompanionEventKind::Idle => {
                if event.kind == CompanionEventKind::Calm
                    && (self.active_source_id.is_none()
                        || self.active_source_id.as_deref() == Some(event.source_id.as_str()))
                {
                    self.clear_active(now, effects);
                    self.apply_reaction(
                        reaction.unwrap_or(CompanionReaction::Calm),
                        is_resting,
                        now,
                        effects,
                    );
                }
            }
        }
    }

    /// Records the window to watch and the reaction the user is owed. Where the
    /// pet stands to watch it is the director's answer, on the next tick.
    fn begin_watching(
        &mut self,
        event: &CompanionEvent,
        sustained: CompanionReaction,
        reaction: CompanionReaction,
        is_resting: bool,
        now: f64,
        effects: &mut Vec<ActivityEffect>,
    ) {
        self.begin_watching_source(
            &event.source_id,
            event.source_type,
            event.location_hint.as_ref(),
            Some(sustained),
            Some(reaction),
            is_resting,
            now,
            effects,
        );
    }

    fn begin_watching_source(
        &mut self,
        source_id: &str,
        source_type: ActivitySourceType,
        location_hint: Option<&LocationHint>,
        sustained: Option<CompanionReaction>,
        reaction: Option<CompanionReaction>,
        is_resting: bool,
        now: f64,
        effects: &mut Vec<ActivityEffect>,
    ) {
        if let Some(hint) = location_hint {
            self.hint = Some(hint.clone());
            if let Some(region) = hint.approximate_region {
                effects.push(ActivityEffect::RequestLuminance { region });
            }
        } else if self.active_source_id.as_deref() != Some(source_id) {
            // A different agent arriving without a window to point at: the last
            // one's window is not evidence about this one, and leaving it in
            // place would walk the pet to the wrong screen.
            self.hint = None;
        }
        self.active_source_id = Some(source_id.to_string());
        self.active_source_type = Some(source_type);
        self.heard_at = now;
        self.active_reaction = sustained;
        if self.hint.is_none() {
            // Nothing to walk to, so the reaction plays where the pet is.
            self.arrival_reaction = None;
            if let Some(reaction) = reaction {
                self.apply_reaction(reaction, is_resting, now, effects);
            }
            return;
        }
        self.arrival_reaction = reaction;
    }

    fn finish_transient(&mut self, event: &CompanionEvent, now: f64) {
        self.recent.remove(&event.source_id);
        self.attention.clear(now);
        self.queue_next_candidate(now);
    }

    fn queue_next_candidate(&mut self, now: f64) {
        let live = self.candidates(now);
        let Some(next_id) = self.attention.select(&live, now).map(|event| event.id) else {
            self.pending = None;
            return;
        };
        let Some(next) = live.iter().find(|event| event.id == next_id) else {
            self.pending = None;
            return;
        };
        self.pending = if Some(next.id.as_str()) == self.last_dispatched_id.as_deref() {
            None
        } else {
            Some(next.clone())
        };
    }

    /// What attention may choose from: every source heard lately, except that
    /// the desk is not a candidate at all while an agent is on duty.
    ///
    /// Not a score. The desk's first keystroke scores within the hysteresis
    /// margin of an agent's fresh turn, so as a score it lost the hop to the
    /// turn and then won the seat back twenty seconds later with `running` --
    /// and its question outranked a working agent outright. The user started
    /// the agent; typing beside it is not a reason to walk away. The desk's
    /// events stay in `recent`, so the moment the agent lets go the next
    /// candidate is already there.
    ///
    /// Attention itself -- score, margin, dwell, cooldown -- is untouched, and
    /// with no desk event in `recent` this is exactly the list it always got.
    fn candidates(&self, now: f64) -> Vec<CompanionEvent> {
        let agent_on_duty = self.agent_on_duty(now);
        self.recent
            .values()
            .filter(|event| !(agent_on_duty && event.source_type == ActivitySourceType::System))
            .cloned()
            .collect()
    }

    /// An agent has been heard within the age attention still counts, or
    /// holds the seat and has not gone silent for good. The second half is
    /// what keeps a long tool call's seat: attention stops counting the agent
    /// after thirty seconds, the watch lasts five minutes.
    ///
    /// Public for the switch-over test, which holds both directors to the rule
    /// by what they act on.
    pub fn agent_on_duty(&self, now: f64) -> bool {
        let maximum_age = self.attention.configuration.maximum_event_age;
        let heard_lately = self.recent.values().any(|event| {
            event.source_type == ActivitySourceType::Agent
                && now - event.timestamp <= maximum_age
                && now >= event.timestamp
        });
        heard_lately
            || (self.active_source_type == Some(ActivitySourceType::Agent)
                && !ActivityLifetime::has_fallen_silent(self.heard_at, now))
    }

    /// The director releases the seat on its own once there is no source to
    /// watch, so nothing here has to remember to clear a placement flag.
    fn clear_active(&mut self, now: f64, effects: &mut Vec<ActivityEffect>) {
        self.active_source_id = None;
        self.active_source_type = None;
        self.active_reaction = None;
        self.arrival_reaction = None;
        self.hint = None;
        effects.push(ActivityEffect::CancelRoute);
        effects.push(ActivityEffect::SetNextWanderAt {
            timestamp: now + 2.0,
        });
    }

    /// The tool the agent asked about has run, so the question was answered.
    /// The pet goes back to what a working agent gets, on the seat it has.
    fn resume_after_approval(
        &mut self,
        event: &CompanionEvent,
        is_resting: bool,
        now: f64,
        effects: &mut Vec<ActivityEffect>,
    ) {
        self.heard_at = now;
        self.active_reaction = Some(CompanionReaction::Work);
        if self.arrival_reaction == Some(CompanionReaction::Paw) {
            self.arrival_reaction = Some(CompanionReaction::Work);
        }
        // The question is still what `recent` and `pending` remember of this
        // agent. Left there it is asked again: by the queue when another
        // source lets go, or on `Idle` if the pet was still getting up.
        if let Some(latest) = self.recent.get_mut(&event.source_id) {
            if latest.kind == CompanionEventKind::AttentionRequired {
                latest.kind = CompanionEventKind::HighIntensity;
                latest.timestamp = event.timestamp;
            }
        }
        if self.pending.as_ref().is_some_and(|waiting| {
            waiting.source_id == event.source_id
                && waiting.kind == CompanionEventKind::AttentionRequired
        }) {
            self.pending = None;
        }
        self.apply_reaction(CompanionReaction::Work, is_resting, now, effects);
    }

    /// Reactions never wake the creature by themselves. Callers that mean to
    /// interrupt rest emit `CancelRest` first, so a session that simply ends
    /// leaves a sleeping pet asleep.
    fn apply_reaction(
        &mut self,
        reaction: CompanionReaction,
        is_resting: bool,
        now: f64,
        effects: &mut Vec<ActivityEffect>,
    ) {
        if is_resting {
            return;
        }
        effects.push(ActivityEffect::ApplyReaction { reaction });
        effects.push(ActivityEffect::CancelRoute);
        effects.push(ActivityEffect::SetNextWanderAt {
            timestamp: if self.active_source_id.is_none() {
                now + 2.0
            } else {
                f64::INFINITY
            },
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HWP: &str = "focus:Hwp.exe";
    const AGENT: &str = "claude-code:session-1";

    fn editor() -> WorldRect {
        WorldRect::new(200.0, 200.0, 700.0, 500.0)
    }

    fn terminal() -> WorldRect {
        WorldRect::new(1_000.0, 450.0, 300.0, 300.0)
    }

    fn event(
        id: &str,
        source: &str,
        kind: CompanionEventKind,
        intensity: f64,
        at: f64,
        window: WorldRect,
        confidence: f64,
    ) -> CompanionEvent {
        CompanionEvent::new(
            id,
            source,
            at,
            kind,
            intensity,
            Some(LocationHint::new(Some(window), confidence)),
        )
        .with_context(Some(UserContext::Working))
    }

    fn reactions(effects: &[ActivityEffect]) -> Vec<CompanionReaction> {
        effects
            .iter()
            .filter_map(|effect| match effect {
                ActivityEffect::ApplyReaction { reaction } => Some(*reaction),
                _ => None,
            })
            .collect()
    }

    /// The shape Codex sends under auto-review, and Claude Code whenever a
    /// tool needs a yes: the tool is announced, permission is asked half a
    /// second later, and nothing says it was granted. The next thing heard is
    /// the tool finishing -- a routine `Positive` this director otherwise drops.
    #[test]
    fn a_tool_that_ran_means_the_approval_it_asked_for_was_given() {
        let mut director = ActivityDirector::default().resuming_after_approval();
        director.handle_event(
            event("pre", AGENT, CompanionEventKind::HighIntensity, 0.72, 10.0, terminal(), 1.0),
            false, false, 0.5, 10.0,
        );
        director.deliver_arrival_reaction(false, 10.1);
        director.handle_event(
            event("ask", AGENT, CompanionEventKind::AttentionRequired, 0.95, 10.5, terminal(), 1.0),
            false, false, 0.5, 10.5,
        );
        director.deliver_arrival_reaction(false, 10.6);
        assert_eq!(director.sustained_reaction(), Some(CompanionReaction::Paw));

        let effects = director.handle_event(
            event("post", AGENT, CompanionEventKind::Positive, 0.08, 40.0, terminal(), 1.0),
            false, false, 0.5, 40.0,
        );
        assert_eq!(reactions(&effects), [CompanionReaction::Work]);
        assert_eq!(director.sustained_reaction(), Some(CompanionReaction::Work));
        // The seat is held, not re-walked, and the question is not asked again.
        assert!(director.is_watching_window());
        assert_eq!(reactions(&director.sustain_on_seat(false, 41.0)), [CompanionReaction::Work]);

        // Routine progress from an agent that is not asking is still nothing.
        let effects = director.handle_event(
            event("post-2", AGENT, CompanionEventKind::Positive, 0.08, 45.0, terminal(), 1.0),
            false, false, 0.5, 45.0,
        );
        assert!(effects.is_empty());

        // And somebody else's tool finishing answers nobody's question.
        let mut director = ActivityDirector::default().resuming_after_approval();
        director.handle_event(
            event("ask", AGENT, CompanionEventKind::AttentionRequired, 0.95, 10.0, terminal(), 1.0),
            false, false, 0.5, 10.0,
        );
        director.deliver_arrival_reaction(false, 10.1);
        let effects = director.handle_event(
            event("post", "codex:other", CompanionEventKind::Positive, 0.08, 12.0, editor(), 1.0),
            false, false, 0.5, 12.0,
        );
        assert!(effects.is_empty());
        assert_eq!(director.sustained_reaction(), Some(CompanionReaction::Paw));
    }

    #[test]
    fn present_is_worth_asking_where_the_window_is() {
        assert!(wants_window_hint(CompanionEventKind::Present));
    }

    /// Walks over, sits in `Calm`, and keeps the seat. The minute's re-send
    /// re-arms the arrival reaction, which is why that reaction is `Calm`: a
    /// seated pet puts it on again and nobody can see the difference.
    #[test]
    fn present_walks_the_pet_over_and_sits_it_down_wearing_nothing() {
        let mut director = ActivityDirector::default();
        let effects = director.handle_event(
            event(
                "f1",
                HWP,
                CompanionEventKind::Present,
                0.5,
                100.0,
                editor(),
                0.8,
            ),
            false,
            false,
            0.5,
            100.0,
        );
        assert!(
            reactions(&effects).is_empty(),
            "reacted before walking: {effects:?}"
        );
        assert!(director.is_watching_window());
        assert!(director.has_arrival_reaction());
        assert_eq!(director.last_dispatched_id(), Some("f1"));

        let arrived = director.deliver_arrival_reaction(false, 102.0);
        assert_eq!(reactions(&arrived), [CompanionReaction::Calm]);
        assert_eq!(director.sustained_reaction(), Some(CompanionReaction::Calm));
        // Not a lasting condition, so sitting there re-applies nothing.
        assert!(director.sustain_on_seat(false, 103.0).is_empty());

        let effects = director.handle_event(
            event(
                "f2",
                HWP,
                CompanionEventKind::Present,
                0.5,
                160.0,
                editor(),
                0.8,
            ),
            false,
            false,
            0.5,
            160.0,
        );
        assert!(
            reactions(&effects).is_empty(),
            "the re-send reacted: {effects:?}"
        );
        assert_eq!(director.last_dispatched_id(), Some("f2"));
        assert_eq!(director.active_source_id(), Some(HWP));
        let again = director.deliver_arrival_reaction(false, 160.1);
        assert_eq!(reactions(&again), [CompanionReaction::Calm]);
    }

    /// The user's app never draws the pet off an agent's seat. Stacked against
    /// it as far as attention allows: the quietest agent event at the edge of
    /// the age attention still counts, and the loudest `Present` there can be.
    #[test]
    fn present_never_takes_a_seat_from_an_agent() {
        for agent_kind in [
            CompanionEventKind::ActivityStarted,
            CompanionEventKind::Inspecting,
            CompanionEventKind::HighIntensity,
            CompanionEventKind::AttentionRequired,
            CompanionEventKind::Setback,
        ] {
            let mut director = ActivityDirector::default();
            director.handle_event(
                event("a1", AGENT, agent_kind, 0.0, 100.0, terminal(), 0.0),
                false,
                false,
                0.5,
                100.0,
            );
            director.deliver_arrival_reaction(false, 101.0);

            let mut now = 100.0;
            let mut sent = 0;
            while now < 130.0 {
                now += 0.5;
                sent += 1;
                let effects = director.handle_event(
                    event(
                        &format!("f{sent}"),
                        HWP,
                        CompanionEventKind::Present,
                        1.0,
                        now,
                        editor(),
                        1.0,
                    ),
                    false,
                    false,
                    0.5,
                    now,
                );
                assert!(
                    effects.is_empty(),
                    "{agent_kind:?} lost the pet at {now}: {effects:?}"
                );
                assert_eq!(
                    director.active_source_id(),
                    Some(AGENT),
                    "{agent_kind:?} at {now}"
                );
                assert_eq!(director.last_dispatched_id(), Some("a1"));
            }
        }
    }

    /// Bringing an app to the front is not a reason to get up. The first
    /// keystroke is: typing reaches the pet as user input, not as an event.
    #[test]
    fn present_lets_a_sleeping_pet_sleep() {
        let mut director = ActivityDirector::default();
        let effects = director.handle_event(
            event(
                "f1",
                HWP,
                CompanionEventKind::Present,
                0.5,
                100.0,
                editor(),
                0.8,
            ),
            false,
            true,
            0.5,
            100.0,
        );
        assert!(effects.is_empty(), "woke the pet: {effects:?}");
        assert_eq!(director.active_source_id(), None);
        assert_eq!(director.last_dispatched_id(), None);
        assert!(!CompanionEventKind::Present.wakes_resting_pet());
    }

    // ------------------------------------------- plan §9 B2: an agent comes first

    /// What the desk says, as `focus_activity.rs` says it: loud and certain,
    /// the best it can score.
    fn desk(id: &str, kind: CompanionEventKind, at: f64) -> CompanionEvent {
        event(id, HWP, kind, 1.0, at, editor(), 1.0).with_source_type(ActivitySourceType::System)
    }

    fn state(
        level: SourceLevel,
        milestone: Option<crate::source_state::Milestone>,
    ) -> StateDeclaration {
        StateDeclaration {
            source_id: HWP.into(),
            source_type: ActivitySourceType::System,
            level,
            focused: true,
            hint: Some(LocationHint::new(Some(editor()), 0.8)),
            milestone,
        }
    }

    #[test]
    fn state_transitions_separate_arrival_from_what_the_pet_keeps_wearing() {
        use crate::source_state::Milestone;

        let mut director = ActivityDirector::default();
        let beside = director.declare_state(state(SourceLevel::Beside, None), DeskAccess::Free, 100.0);
        assert!(reactions(&beside).is_empty());
        assert_eq!(director.active_source_id(), Some(HWP));
        assert!(director.has_arrival_reaction());
        assert_eq!(
            reactions(&director.deliver_arrival_reaction(false, 101.0)),
            [CompanionReaction::Calm]
        );
        assert_eq!(director.sustained_reaction(), None);

        let active = director.declare_state(
            state(SourceLevel::Active, Some(Milestone::SittingStarted)),
            DeskAccess::Free,
            102.0,
        );
        assert!(reactions(&active).is_empty());
        assert_eq!(
            reactions(&director.deliver_arrival_reaction(false, 102.1)),
            [CompanionReaction::Spark]
        );
        assert_eq!(director.sustained_reaction(), Some(CompanionReaction::Work));
        assert_eq!(
            reactions(&director.sustain_on_seat(false, 103.0)),
            [CompanionReaction::Work]
        );
    }

    #[test]
    fn a_state_transition_waits_while_the_pet_rests() {
        let mut director = ActivityDirector::default();
        assert!(director
            .declare_state(state(SourceLevel::Beside, None), DeskAccess::Resting, 100.0)
            .is_empty());
        assert_eq!(director.active_source_id(), None);

        director.declare_state(state(SourceLevel::Beside, None), DeskAccess::Free, 100.5);
        assert_eq!(director.active_source_id(), Some(HWP));
        assert!(director.has_arrival_reaction());
    }

    #[test]
    fn a_sleeping_pet_wakes_before_a_state_goodbye_is_applied() {
        use crate::source_state::Milestone;

        let mut director = ActivityDirector::default();
        director.declare_state(state(SourceLevel::Beside, None), DeskAccess::Free, 100.0);
        director.deliver_arrival_reaction(false, 100.1);

        let waiting = director.declare_state(
            state(SourceLevel::Away, Some(Milestone::SittingEnded)),
            DeskAccess::Resting,
            101.0,
        );
        assert_eq!(waiting, [ActivityEffect::CancelRest]);
        assert_eq!(director.active_source_id(), Some(HWP));

        let goodbye = director.declare_state(state(SourceLevel::Away, None), DeskAccess::Free, 101.5);
        assert_eq!(reactions(&goodbye), [CompanionReaction::Greet]);
        assert_eq!(director.active_source_id(), None);
    }

    #[test]
    fn an_agent_defers_a_state_greeting_but_discards_its_goodbye() {
        use crate::source_state::Milestone;

        let mut director = agent_at_work(100.0);
        director.declare_state(
            state(SourceLevel::Active, Some(Milestone::SittingStarted)),
            DeskAccess::Free,
            110.0,
        );
        director.declare_state(state(SourceLevel::Paused, None), DeskAccess::Free, 111.0);
        assert_eq!(director.active_source_id(), Some(AGENT));

        director.handle_event(
            event(
                "a2",
                AGENT,
                CompanionEventKind::Achievement,
                0.55,
                112.0,
                terminal(),
                0.8,
            ),
            false,
            false,
            0.5,
            112.0,
        );
        director.declare_state(state(SourceLevel::Paused, None), DeskAccess::Free, 112.5);
        assert_eq!(director.active_source_id(), Some(HWP));
        assert_eq!(
            reactions(&director.deliver_arrival_reaction(false, 113.0)),
            [CompanionReaction::Spark]
        );
        assert_eq!(director.sustained_reaction(), Some(CompanionReaction::Paw));

        let mut director = agent_at_work(200.0);
        director.declare_state(
            state(SourceLevel::Active, Some(Milestone::SittingStarted)),
            DeskAccess::Free,
            210.0,
        );
        let ended = director.declare_state(
            state(SourceLevel::Away, Some(Milestone::SittingEnded)),
            DeskAccess::Free,
            211.0,
        );
        assert!(ended.is_empty());
        director.handle_event(
            event(
                "a2",
                AGENT,
                CompanionEventKind::Achievement,
                0.55,
                212.0,
                terminal(),
                0.8,
            ),
            false,
            false,
            0.5,
            212.0,
        );
        assert!(director
            .declare_state(state(SourceLevel::Away, None), DeskAccess::Free, 212.5)
            .is_empty());
        assert_eq!(director.active_source_id(), None);
    }

    /// An agent at work beside its own window, the pet already dressed for it.
    fn agent_at_work(at: f64) -> ActivityDirector {
        let mut director = ActivityDirector::default();
        director.handle_event(
            event(
                "a1",
                AGENT,
                CompanionEventKind::HighIntensity,
                0.8,
                at,
                terminal(),
                0.8,
            ),
            false,
            false,
            0.5,
            at,
        );
        director.deliver_arrival_reaction(false, at + 1.0);
        assert_eq!(director.active_source_id(), Some(AGENT));
        director
    }

    /// Sitting, the first keystroke and typing, for a minute: through the
    /// thirty seconds attention counts the agent's last word and past them,
    /// where as a score the desk would have won.
    #[test]
    fn the_desk_never_draws_the_pet_off_a_working_agent() {
        use CompanionEventKind::{ActivityStarted, HighIntensity, Present};
        for kind in [Present, ActivityStarted, HighIntensity] {
            let mut director = agent_at_work(100.0);
            let mut now = 101.0;
            let mut sent = 0;
            while now < 160.0 {
                now += 0.5;
                sent += 1;
                let effects = director.handle_event(
                    desk(&format!("f{sent}"), kind, now),
                    false,
                    false,
                    0.5,
                    now,
                );
                assert!(
                    effects.is_empty(),
                    "{kind:?} took the pet at {now}: {effects:?}"
                );
                assert_eq!(
                    director.active_source_id(),
                    Some(AGENT),
                    "{kind:?} at {now}"
                );
                assert_eq!(director.last_dispatched_id(), Some("a1"));
            }
        }
    }

    /// The desk's question is urgent to attention, so as a score it skipped
    /// the dwell and took a working agent's seat on the spot.
    #[test]
    fn the_desks_question_does_not_interrupt_a_working_agent() {
        let mut director = agent_at_work(100.0);
        let effects = director.handle_event(
            desk("f1", CompanionEventKind::AttentionRequired, 105.0),
            false,
            false,
            0.5,
            105.0,
        );
        assert!(
            effects.is_empty(),
            "the question took the seat: {effects:?}"
        );
        assert_eq!(director.active_source_id(), Some(AGENT));
        assert_eq!(director.sustained_reaction(), Some(CompanionReaction::Work));
    }

    /// A long tool call is still the agent's turn: the watch outlives
    /// attention's thirty seconds by design, and the desk waits for the whole
    /// of it. When the watch expires the desk's next word has the seat.
    #[test]
    fn a_quiet_agent_keeps_the_seat_until_its_watch_expires() {
        let mut director = agent_at_work(100.0);
        for at in [160.0, 250.0, 399.5] {
            let effects = director.handle_event(
                desk(&format!("f{at}"), CompanionEventKind::Present, at),
                false,
                false,
                0.5,
                at,
            );
            assert!(
                effects.is_empty(),
                "the desk took a quiet agent's seat at {at}: {effects:?}"
            );
            assert_eq!(director.active_source_id(), Some(AGENT));
        }
        assert!(
            !director.expire_silent(false, 400.0).is_empty(),
            "the watch did not expire"
        );

        director.handle_event(
            desk("f2", CompanionEventKind::Present, 401.0),
            false,
            false,
            0.5,
            401.0,
        );
        assert_eq!(director.active_source_id(), Some(HWP));
        assert_eq!(director.last_dispatched_id(), Some("f2"));
    }

    /// The agent finishes, or ends, and what the desk said while it waited is
    /// already the next candidate: queued, and dispatched once the pet is free.
    #[test]
    fn the_desk_takes_the_seat_the_moment_the_agent_lets_go() {
        use CompanionEventKind::{Achievement, ActivityEnded, HighIntensity};
        for last_word in [Achievement, ActivityEnded] {
            let mut director = agent_at_work(100.0);
            director.handle_event(desk("f1", HighIntensity, 110.0), false, false, 0.5, 110.0);
            assert_eq!(director.active_source_id(), Some(AGENT));

            director.handle_event(
                event("a2", AGENT, last_word, 0.55, 112.0, terminal(), 0.8),
                false,
                false,
                0.5,
                112.0,
            );
            assert_eq!(director.active_source_id(), None, "{last_word:?}");
            assert!(
                director
                    .resume_pending_if_ready(false, false, false, 0.5, 112.5)
                    .is_empty(),
                "{last_word:?}: the desk went ahead of the agent's goodbye"
            );
            director.resume_pending_if_ready(true, false, false, 0.5, 113.0);
            assert_eq!(director.active_source_id(), Some(HWP), "{last_word:?}");
            assert_eq!(director.last_dispatched_id(), Some("f1"));
            assert_eq!(director.sustained_reaction(), Some(CompanionReaction::Work));
        }
    }

    /// The other way round. As a score an agent's new turn lost to the typing
    /// it interrupted; as a candidate list it is the only thing there. Past the
    /// desk's dwell, because attention's dwell is unchanged.
    #[test]
    fn an_agent_starting_a_turn_takes_the_seat_from_the_desk() {
        use CompanionEventKind::{ActivityStarted, HighIntensity, Present};
        let mut director = ActivityDirector::default();
        director.handle_event(desk("f1", Present, 100.0), false, false, 0.5, 100.0);
        director.deliver_arrival_reaction(false, 101.0);
        director.handle_event(desk("f2", HighIntensity, 102.0), false, false, 0.5, 102.0);
        assert_eq!(director.last_dispatched_id(), Some("f2"));

        let effects = director.handle_event(
            event("a1", AGENT, ActivityStarted, 0.35, 110.0, terminal(), 0.8),
            false,
            false,
            0.5,
            110.0,
        );
        assert_eq!(director.active_source_id(), Some(AGENT), "{effects:?}");
        assert_eq!(director.last_dispatched_id(), Some("a1"));

        director.handle_event(desk("f3", HighIntensity, 111.0), false, false, 0.5, 111.0);
        assert_eq!(
            director.active_source_id(),
            Some(AGENT),
            "the desk took it straight back"
        );
    }

    /// Plan §9.6b. The agent finishes and the desk's word is queued. The pet
    /// is not free to take it up -- looking at the cursor, say -- for longer
    /// than attention keeps the agent out (its cooldown, and the dwell the
    /// queued word acquired), and in that time the agent starts its next turn
    /// and takes the seat directly. When the pet is free, the queued word is
    /// from before the agent came back: dropped, not dispatched. Dropping it
    /// forgets nothing -- the word is still in `recent`, so the next time the
    /// agent lets go the desk takes the seat.
    #[test]
    fn a_desk_word_queued_before_the_agent_came_back_does_not_take_its_seat() {
        use CompanionEventKind::{Achievement, ActivityStarted, HighIntensity};
        let mut director = agent_at_work(100.0);
        director.handle_event(desk("f1", HighIntensity, 110.0), false, false, 0.5, 110.0);

        director.handle_event(
            event("a2", AGENT, Achievement, 0.55, 112.0, terminal(), 0.8),
            false,
            false,
            0.5,
            112.0,
        );
        assert_eq!(director.active_source_id(), None);
        let mut now = 112.0;
        while now < 115.5 {
            now += 0.5;
            assert!(director
                .resume_pending_if_ready(false, false, false, 0.5, now)
                .is_empty());
        }

        director.handle_event(
            event("a3", AGENT, ActivityStarted, 0.35, 116.0, terminal(), 0.8),
            false,
            false,
            0.5,
            116.0,
        );
        assert_eq!(
            director.active_source_id(),
            Some(AGENT),
            "the agent's next turn did not take the seat"
        );
        assert_eq!(director.last_dispatched_id(), Some("a3"));

        let effects = director.resume_pending_if_ready(true, false, false, 0.5, 116.5);
        assert!(
            effects.is_empty(),
            "the queued desk word acted: {effects:?}"
        );
        assert_eq!(
            director.active_source_id(),
            Some(AGENT),
            "the queued desk word took the agent's seat"
        );
        assert_eq!(director.last_dispatched_id(), Some("a3"));
        assert!(
            director
                .resume_pending_if_ready(true, false, false, 0.5, 117.0)
                .is_empty(),
            "the dropped word came back"
        );

        director.handle_event(
            event("a4", AGENT, Achievement, 0.55, 120.0, terminal(), 0.8),
            false,
            false,
            0.5,
            120.0,
        );
        director.resume_pending_if_ready(true, false, false, 0.5, 121.0);
        assert_eq!(
            director.active_source_id(),
            Some(HWP),
            "dropping the queued word forgot the desk"
        );
        assert_eq!(director.last_dispatched_id(), Some("f1"));
    }
}
