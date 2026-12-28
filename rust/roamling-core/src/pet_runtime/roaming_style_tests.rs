// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! R31 (`docs/requests.md`): a walk that travels at the pace of the drawn body,
//! and a phone's strolls that are mostly level or diagonal rather than long
//! climbs up and down a tall screen.

use super::*;

/// A phone held upright, in dp, after the status and gesture bars: the screen
/// the tester's "mostly up and down" came from.
fn phone() -> DisplaySnapshot {
    let frame = WorldRect::new(0.0, 0.0, 384.0, 790.0);
    DisplaySnapshot {
        id: "android".into(),
        name: String::new(),
        frame,
        visible_frame: frame,
        scale: 1.0,
    }
}

fn pet_on_phone(style: RoamingStyle, seed: u64) -> PetRuntime {
    let mut pet = PetRuntime::new(WorldPoint::new(192.0, 395.0), RuntimeTuning::handheld(), seed);
    // The tester's size: 0.65x of 96 x 104.
    pet.set_object_size(WorldSize::new(62.4, 67.6));
    pet.set_displays(vec![phone()]);
    pet.set_roaming_style(style);
    pet
}

/// Strolls the way the runtime takes them -- the first candidate, as the
/// director does with no capture (`placement.rs` `stroll_verdict`) -- from
/// wherever the last one ended. Returns the share of walking distance whose
/// heading is steeper than 60 degrees, and every destination.
fn walk(pet: &mut PetRuntime, strolls: usize) -> (f64, Vec<WorldPoint>) {
    let mut steep = 0.0;
    let mut total = 0.0;
    let mut stops = Vec::new();
    for _ in 0..strolls {
        let here = pet.movement.position();
        let Some(next) = pet.stroll_candidates().into_iter().next() else { continue };
        let leg = next.vector_from(here);
        let length = leg.length();
        if leg.dy.abs().atan2(leg.dx.abs()).to_degrees() >= 60.0 {
            steep += length;
        }
        total += length;
        stops.push(next);
        pet.movement.teleport(next, false);
    }
    (steep / total, stops)
}

#[test]
fn a_pet_at_one_x_walks_at_the_tuned_speed() {
    let mut pet = PetRuntime::new(WorldPoint::new(500.0, 400.0), RuntimeTuning::default(), 7);
    pet.set_object_size(WorldSize::new(96.0, 104.0));
    // Exactly, not nearly: the recorded session runs at this size and has to
    // replay byte for byte.
    assert_eq!(pet.walking_speed(), RuntimeTuning::default().walking_speed);
}

#[test]
fn a_smaller_pet_walks_slower_in_proportion_down_to_a_floor() {
    let tuned = RuntimeTuning::default().walking_speed;
    let mut pet = PetRuntime::new(WorldPoint::new(500.0, 400.0), RuntimeTuning::default(), 7);
    pet.set_object_size(WorldSize::new(62.4, 67.6));
    assert!((pet.walking_speed() - tuned * 0.65).abs() < 1e-9, "0.65x walks at 0.65x");
    pet.set_object_size(WorldSize::new(192.0, 208.0));
    assert!((pet.walking_speed() - tuned * 2.0).abs() < 1e-9, "2x walks at 2x");
    pet.set_object_size(WorldSize::new(9.6, 10.4));
    assert!(
        (pet.walking_speed() - tuned * WALKING_SCALE_FLOOR).abs() < 1e-9,
        "a 0.1x speck does not crawl"
    );
}

/// The speed is the one the walk actually gets, not a number on the side: a
/// stroll starts at the footprint's pace and keeps it every tick.
#[test]
fn a_stroll_travels_at_the_footprint_pace() {
    let mut pet = pet_on_phone(RoamingStyle::Handheld, 11);
    pet.begin_stroll(WorldPoint::new(300.0, 600.0), 10.0, 1.0 / 60.0);
    assert_eq!(pet.state(), BehaviorState::Wander);
    assert!((pet.movement.configuration().maximum_speed - pet.walking_speed()).abs() < 1e-9);
    pet.update_roaming(10.1, 1.0 / 60.0);
    assert!((pet.movement.configuration().maximum_speed - 160.0 * 0.65).abs() < 1e-9);
}

#[test]
fn the_handheld_tuning_pauses_seventeen_to_thirty_six_seconds() {
    let tuning = RuntimeTuning::handheld();
    assert_eq!(tuning.wander_pause, crate::tuning::HANDHELD_WANDER_PAUSE);
    assert!((tuning.wander_delay(0.0) - 17.5).abs() < 1e-9);
    assert!((tuning.wander_delay(1.0) - 36.25).abs() < 1e-9);
    let desktop = RuntimeTuning::default();
    assert_eq!(
        RuntimeTuning { wander_pause: desktop.wander_pause, ..tuning },
        desktop,
        "only the pause differs from the desktop pet"
    );
}

/// R39: every handheld stroll destination lies on one of the four edges of the
/// safe area, visits all four edges, and mostly hugs the perimeter instead of
/// crossing the centre of the screen.
#[test]
fn handheld_strolls_stay_on_the_edges_and_rarely_cross_the_middle() {
    let safe = placement_frame(&phone(), &[phone()]).inset_by(62.4 / 2.0 + 18.0, 67.6 / 2.0 + 12.0);
    let on_edge = |point: WorldPoint| {
        (point.x - safe.min_x()).abs() < 1e-6
            || (point.x - safe.max_x()).abs() < 1e-6
            || (point.y - safe.min_y()).abs() < 1e-6
            || (point.y - safe.max_y()).abs() < 1e-6
    };
    let in_middle = |point: WorldPoint| {
        point.x > safe.min_x() + safe.size.width * 0.25
            && point.x < safe.max_x() - safe.size.width * 0.25
            && point.y > safe.min_y() + safe.size.height * 0.20
            && point.y < safe.max_y() - safe.size.height * 0.20
    };

    for seed in [3_u64, 29, 101, 977] {
        let mut handheld = pet_on_phone(RoamingStyle::Handheld, seed);
        let (_, stops) = walk(&mut handheld, 600);
        assert!(stops.len() >= 550, "seed {seed}: too few valid strolls ({})", stops.len());
        let mut edges = [false; 4];
        let mut crossings = 0usize;
        for (i, &stop) in stops.iter().enumerate() {
            assert!(
                stop.x >= safe.min_x() - 1e-9 && stop.x <= safe.max_x() + 1e-9
                    && stop.y >= safe.min_y() - 1e-9 && stop.y <= safe.max_y() + 1e-9,
                "seed {seed}: {stop:?} left the safe area"
            );
            assert!(on_edge(stop), "seed {seed}: {stop:?} is not on a screen edge");
            if (stop.x - safe.min_x()).abs() < 1e-6 { edges[0] = true; }
            if (stop.x - safe.max_x()).abs() < 1e-6 { edges[1] = true; }
            if (stop.y - safe.min_y()).abs() < 1e-6 { edges[2] = true; }
            if (stop.y - safe.max_y()).abs() < 1e-6 { edges[3] = true; }
            if i > 0 {
                let mid = WorldPoint::new(
                    (stops[i - 1].x + stop.x) / 2.0,
                    (stops[i - 1].y + stop.y) / 2.0,
                );
                if in_middle(mid) {
                    crossings += 1;
                }
            }
        }
        assert!(edges.iter().all(|&seen| seen), "seed {seed}: missed an edge: {edges:?}");
        let cross_share = crossings as f64 / (stops.len() - 1) as f64;
        assert!(
            cross_share < 0.30,
            "seed {seed}: crossed the middle too often ({cross_share:.2})"
        );
    }
}

/// Starting in the middle of the screen heads straight to the nearest edge.
#[test]
fn handheld_pet_in_the_middle_heads_to_the_nearest_edge() {
    let safe = placement_frame(&phone(), &[phone()]).inset_by(62.4 / 2.0 + 18.0, 67.6 / 2.0 + 12.0);
    let mut pet = pet_on_phone(RoamingStyle::Handheld, 17);
    pet.set_position(WorldPoint::new(110.0, 400.0)); // closer to Left than Right/Top/Bottom
    let next = pet.stroll_candidates().into_iter().next().unwrap();
    assert!((next.x - safe.min_x()).abs() < 1e-6, "expected left edge, got {next:?}");
}

/// R39: dragging and putting a phone pet down keeps it in that spot for two
/// minutes before it resumes edge strolls, without changing the desktop rule.
#[test]
fn handheld_drag_and_drop_stays_where_placed_longer_than_desktop() {
    let drop_at = WorldPoint::new(200.0, 380.0);
    let mut phone_pet = pet_on_phone(RoamingStyle::Handheld, 13);
    phone_pet.set_position(drop_at);
    phone_pet.touch_down(drop_at, 10.0);
    phone_pet.pointer_dragged(WorldPoint::new(220.0, 380.0), 20.0, 10.5);
    phone_pet.pointer_up(WorldPoint::new(220.0, 380.0), true, 11.0);
    assert!(
        phone_pet.next_wander_at >= 11.0 + super::holding::HANDHELD_DROP_STAY - 1e-6,
        "handheld pet left too soon: next_wander_at={}",
        phone_pet.next_wander_at
    );

    let mut desk_pet = pet_on_phone(RoamingStyle::Desktop, 13);
    desk_pet.set_position(drop_at);
    desk_pet.touch_down(drop_at, 10.0);
    desk_pet.pointer_dragged(WorldPoint::new(220.0, 380.0), 20.0, 10.5);
    desk_pet.pointer_up(WorldPoint::new(220.0, 380.0), true, 11.0);
    assert!(
        (desk_pet.next_wander_at - (11.0 + 1.4)).abs() < 1e-6,
        "desktop drop delay must not change: {}",
        desk_pet.next_wander_at
    );
}

/// With a second display there is a seam to cross, which only the desktop rule
/// knows how to plan. The handheld rule steps aside rather than strand the pet.
#[test]
fn a_second_display_hands_strolls_back_to_the_desktop_rule() {
    let mut two = pet_on_phone(RoamingStyle::Handheld, 5);
    let mut second = phone();
    second.id = "second".into();
    second.frame = WorldRect::new(384.0, 0.0, 384.0, 790.0);
    second.visible_frame = second.frame;
    two.set_displays(vec![phone(), second.clone()]);
    let mut reference = pet_on_phone(RoamingStyle::Desktop, 5);
    reference.set_displays(vec![phone(), second]);
    assert_eq!(two.stroll_candidates(), reference.stroll_candidates());
}

/// The style is the shell's choice, and the desktop shells never make it: a
/// runtime that was not told walks exactly as it always did.
#[test]
fn a_runtime_that_was_not_told_keeps_the_desktop_rule() {
    let mut fresh = PetRuntime::new(WorldPoint::new(192.0, 395.0), RuntimeTuning::handheld(), 19);
    fresh.set_object_size(WorldSize::new(62.4, 67.6));
    fresh.set_displays(vec![phone()]);
    let mut desktop = pet_on_phone(RoamingStyle::Desktop, 19);
    assert_eq!(fresh.stroll_candidates(), desktop.stroll_candidates());
}

#[test]
fn a_leg_past_the_edge_bounces_back_inside() {
    use super::roaming::bounce;
    assert_eq!(bounce(50.0, 0.0, 100.0), 50.0);
    assert_eq!(bounce(130.0, 0.0, 100.0), 70.0);
    assert_eq!(bounce(-20.0, 0.0, 100.0), 20.0);
    assert_eq!(bounce(250.0, 0.0, 100.0), 50.0, "a leg past both walls keeps folding");
    assert_eq!(bounce(f64::NAN, 10.0, 100.0), 10.0);
    assert_eq!(bounce(42.0, 10.0, 10.0), 10.0, "a safe area with no width has one place");
}
