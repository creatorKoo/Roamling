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
fn the_handheld_tuning_pauses_ten_to_twenty_two_seconds() {
    let tuning = RuntimeTuning::handheld();
    assert_eq!(tuning.wander_pause, crate::tuning::HANDHELD_WANDER_PAUSE);
    assert!((tuning.wander_delay(0.0) - 10.5).abs() < 1e-9);
    assert!((tuning.wander_delay(1.0) - 21.75).abs() < 1e-9);
    let desktop = RuntimeTuning::default();
    assert_eq!(
        RuntimeTuning { wander_pause: desktop.wander_pause, ..tuning },
        desktop,
        "only the pause differs from the desktop pet"
    );
}

/// The tester's screen with the desktop rule was 57% steep by walking
/// distance (the design's 1.1 estimate). The handheld rule has to bring that
/// well down, over several seeds, and never leave the safe area.
#[test]
fn handheld_strolls_are_mostly_level_or_diagonal() {
    for seed in [3_u64, 29, 101, 977] {
        let mut desktop = pet_on_phone(RoamingStyle::Desktop, seed);
        let (desktop_steep, _) = walk(&mut desktop, 600);
        let mut handheld = pet_on_phone(RoamingStyle::Handheld, seed);
        let (handheld_steep, stops) = walk(&mut handheld, 600);
        assert!(desktop_steep > 0.45, "seed {seed}: the desktop rule climbs ({desktop_steep:.2})");
        assert!(handheld_steep < 0.35, "seed {seed}: handheld climbs {handheld_steep:.2}");
        let safe = placement_frame(&phone(), &[phone()]).inset_by(62.4 / 2.0 + 18.0, 67.6 / 2.0 + 12.0);
        for stop in stops {
            assert!(
                stop.x >= safe.min_x() - 1e-9 && stop.x <= safe.max_x() + 1e-9
                    && stop.y >= safe.min_y() - 1e-9 && stop.y <= safe.max_y() + 1e-9,
                "seed {seed}: {stop:?} left the safe area"
            );
        }
    }
}

/// The desktop rule kept most strolls on the bottom band, which on a phone is
/// where the keyboard and the gesture bar are. Handheld strolls spread out.
#[test]
fn handheld_strolls_do_not_keep_to_the_bottom_band() {
    let mut pet = pet_on_phone(RoamingStyle::Handheld, 41);
    let (_, stops) = walk(&mut pet, 600);
    let safe = placement_frame(&phone(), &[phone()]).inset_by(62.4 / 2.0 + 18.0, 67.6 / 2.0 + 12.0);
    let band_top = safe.max_y() - swift_min(170.0, safe.size.height * 0.32);
    let in_band = stops.iter().filter(|stop| stop.y >= band_top).count() as f64 / stops.len() as f64;
    assert!(in_band < 0.45, "{in_band:.2} of handheld strolls ended on the bottom band");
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
