// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! Sprite sheets as bytes, and the built-in mascot built out of them.
//!
//! Ported from Swift's `RoamlingPet`. Only the shipped sheets' path is here
//! -- the older authored sheets and the pose-derived emergency fallback stay in
//! Swift until something needs them. `docs/history/windows.md`, W4.
//!
//! The decoder is the Rust `image` crate, which is what W2b was waiting on: it
//! gives WebP and PNG together, on every platform, with no C vendored in.

pub mod package;

use roamling_core::pet_image::BUILT_IN_PALETTE;
use roamling_core::{
    standard_tracks, Palette, PaletteMap, PetAnimationFrame, PetAnimationTrack,
    PetImageSource,
};
use std::collections::BTreeMap;
use std::sync::OnceLock;

/// A decoded sheet, as bytes rather than a platform image.
///
/// The decoder lives in the core because the macOS shell needs it too, and the
/// core is the crate that shell already links. It is the same type either way.
pub use roamling_core::PetImage;

/// Which sheet a frame index lands on.
///
/// Petdex's grid is a nine-row contract with no room for sleeping, being
/// carried or watching the cursor. Those live on a second sheet, addressed by
/// continuing the index past the end of the first -- so a track's frame list
/// never has to say which sheet it means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sheet {
    Package,
    Extension,
}

/// Where one frame is: which sheet, and the cell's top-left corner.
#[derive(Debug, Clone, Copy)]
pub struct FrameRect {
    pub sheet: Sheet,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

pub struct PetAsset {
    /// What the menu calls it. `BuiltInPetKind.mochi.displayName` on the Swift
    /// side; a package's manifest supplies it once the catalogue exists.
    pub display_name: String,
    pub atlas: PetImage,
    pub extension_atlas: Option<PetImage>,
    pub frame_width: usize,
    pub frame_height: usize,
    pub columns: usize,
    pub rows: usize,
    pub extension_columns: usize,
    pub extension_rows: usize,
    pub tracks: BTreeMap<String, PetAnimationTrack>,
    pub behavior_mappings: BTreeMap<String, String>,
}

impl PetAsset {
    fn frame_count(&self) -> usize {
        self.columns * self.rows
    }

    /// Ported from `PetAsset.frameImage(at:)`, including its bounds check: a
    /// track that names a cell the sheet does not have draws nothing rather
    /// than reading past the end.
    pub fn frame_rect(&self, index: usize) -> Option<FrameRect> {
        let (sheet, offset, stride, image) = if index < self.frame_count() {
            (Sheet::Package, index, self.columns, &self.atlas)
        } else {
            let extension = self.extension_atlas.as_ref()?;
            (
                Sheet::Extension,
                index - self.frame_count(),
                self.extension_columns,
                extension,
            )
        };
        if stride == 0 {
            return None;
        }
        let x = (offset % stride) * self.frame_width;
        let y = (offset / stride) * self.frame_height;
        if x + self.frame_width > image.width || y + self.frame_height > image.height {
            return None;
        }
        Some(FrameRect {
            sheet,
            x,
            y,
            width: self.frame_width,
            height: self.frame_height,
        })
    }

    pub fn sheet(&self, which: Sheet) -> Option<&PetImage> {
        match which {
            Sheet::Package => Some(&self.atlas),
            Sheet::Extension => self.extension_atlas.as_ref(),
        }
    }
}

const CELL_WIDTH: usize = 192;
const CELL_HEIGHT: usize = 208;
const COLUMNS: usize = 8;
const STANDARD_ROWS: usize = 9;
const EXTENSION_ROWS: usize = 8;
/// Where Mochi already is, measured over every drawn cell of the shipped

// Drawn by a script that is not published (R34, 2026-12-22). They replaced the
// `mochi-v3` package's sheets, so a `~/.codex/pets/mochi-v3` still wears the old
// drawing. Compiled in rather than read from disk: the built-in mascot has to
// exist even when nothing else does.
pub(crate) const STANDARD: &[u8] =
    include_bytes!("../../../Sources/RoamlingPet/Resources/BuiltInPets/mochi-standard-atlas.webp");
pub(crate) const EXTENSION: &[u8] =
    include_bytes!("../../../Sources/RoamlingPet/Resources/BuiltInPets/mochi-extension-atlas.webp");

struct BuiltInSource {
    standard: PetImageSource,
    extension: PetImageSource,
    standard_map: PaletteMap,
    extension_map: PaletteMap,
}

impl BuiltInSource {
    fn decode() -> Option<Self> {
        let standard = PetImageSource::decode(STANDARD)?;
        let extension = PetImageSource::decode(EXTENSION)?;
        if standard.width() != CELL_WIDTH * COLUMNS
            || standard.height() != CELL_HEIGHT * STANDARD_ROWS
            || extension.width() != CELL_WIDTH * COLUMNS
            || extension.height() != CELL_HEIGHT * EXTENSION_ROWS
        {
            return None;
        }
        // Which pixels are fur and which are eye, decided once. The eye pass
        // walks cell by cell because it looks for rings of outline, and a ring
        // detector run over the whole atlas would have to separate 57 cats'
        // worth of outline at the same time.
        let cell = (CELL_WIDTH, CELL_HEIGHT);
        let standard_map = standard.region_map(cell);
        let extension_map = extension.region_map(cell);
        Some(Self {
            standard,
            extension,
            standard_map,
            extension_map,
        })
    }

    fn images(&self, targets: Palette) -> Option<(PetImage, PetImage)> {
        std::thread::scope(|scope| {
            let extension = scope.spawn(|| {
                self.extension
                    .recolored(&self.extension_map, BUILT_IN_PALETTE, targets)
            });
            let standard =
                self.standard
                    .recolored(&self.standard_map, BUILT_IN_PALETTE, targets)?;
            Some((standard, extension.join().ok()??))
        })
    }
}

fn built_in_source() -> Option<&'static BuiltInSource> {
    static SOURCE: OnceLock<Option<BuiltInSource>> = OnceLock::new();
    SOURCE.get_or_init(BuiltInSource::decode).as_ref()
}

/// Decode the straight-alpha sheets and cache their nearest-family maps before
/// a live palette session begins.
pub fn prepare_built_in_mochi_recolor() -> bool {
    built_in_source().is_some()
}


/// Name key and palette for each preset, in menu order.
pub fn built_in_mochi_presets() -> &'static [(&'static str, Palette)] {
    roamling_core::pet_image::palette_presets()
}

/// Where marking, body and eyes already are. The debug controls open here, and
/// coming back to it has to restore the original bytes.
pub const fn built_in_mochi_palette() -> Palette {
    BUILT_IN_PALETTE
}

/// Waking up, for as long as `wake` and the runtime's stretch put together
/// (0.7 s + 1.9 s): eyes opening in the curl, the rump going up, the stretch
/// held at full length, then standing, sitting and a blink. Fourteen cells in
/// two rows of the extension sheet, and the seat it ends on is `idle`'s own.
fn stretching_frames(first: usize, second: usize) -> Vec<(usize, f64)> {
    let mut frames: Vec<(usize, f64)> = [0.20, 0.24, 0.20, 0.12, 0.12, 0.12, 0.38, 0.30]
        .iter()
        .enumerate()
        .map(|(offset, duration)| (first + offset, *duration))
        .collect();
    frames.extend(
        [0.14, 0.14, 0.18, 0.14, 0.12, 0.08]
            .iter()
            .enumerate()
            .map(|(offset, duration)| (second + offset, *duration)),
    );
    frames.push((0, 0.12));
    frames
}

/// The two-pawed cheer, 1.2 s over eight cells: up, two sways at the top, down.
/// `timing::FULL_CELEBRATE` is this track's length.
fn cheering_frames(start: usize) -> Vec<(usize, f64)> {
    [(0, 0.09), (1, 0.09), (2, 0.07), (3, 0.12), (4, 0.15), (5, 0.15), (4, 0.15), (5, 0.15),
        (6, 0.09), (7, 0.14)]
        .iter()
        .map(|(offset, duration)| (start + offset, *duration))
        .collect()
}

/// One paw up, waved from side to side three times, 1.2 s over four cells. A
/// hello or a goodbye; a finished turn gets the two-pawed cheer.
fn greeting_frames(start: usize) -> Vec<(usize, f64)> {
    [(0, 0.12), (1, 0.14), (2, 0.06), (3, 0.14), (2, 0.06), (1, 0.14), (2, 0.06), (3, 0.14), (2, 0.06),
        (1, 0.14), (0, 0.14)]
        .iter()
        .map(|(offset, duration)| (start + offset, *duration))
        .collect()
}

/// Down in a heap, then the head goes round twice, slower and slower: 2.2 s, as
/// long as `timing::DIZZY` sits it there.
fn dizzy_frames(start: usize) -> Vec<(usize, f64)> {
    let mut frames = vec![(start, 0.16), (start + 1, 0.16)];
    frames.extend((0..9).map(|turn| (start + 2 + turn % 6, 0.12)));
    frames.extend([(5, 0.16), (6, 0.18), (7, 0.22), (2, 0.24)].map(|(cell, step)| (start + cell, step)));
    frames
}

fn track(name: &str, frames: &[(usize, f64)], loops: bool) -> PetAnimationTrack {
    let mut built = PetAnimationTrack::new(
        name,
        frames
            .iter()
            .map(|(index, duration)| PetAnimationFrame::new(*index, *duration))
            .collect(),
        loops,
    );
    built.fallback = Some("idle".to_string());
    built
}

/// Ported from `MascotPetFactory.makeStandardMochi`.
pub fn built_in_mochi() -> Option<PetAsset> {
    let atlas = PetImage::decode(STANDARD)?;
    let extension = PetImage::decode(EXTENSION)?;
    if atlas.width != CELL_WIDTH * COLUMNS
        || atlas.height != CELL_HEIGHT * STANDARD_ROWS
        || extension.width != CELL_WIDTH * COLUMNS
        || extension.height != CELL_HEIGHT * EXTENSION_ROWS
    {
        return None;
    }
    Some(built_in_mochi_from_images(atlas, extension))
}

/// Build Mochi at caller-selected family targets. The cached inputs are still
/// straight alpha here; premultiplication only happens inside `recolored`.
pub fn built_in_mochi_recolored(targets: Palette) -> Option<PetAsset> {
    let source = built_in_source()?;
    let (atlas, extension_sheet) = source.images(targets)?;
    Some(built_in_mochi_from_images(atlas, extension_sheet))
}

fn built_in_mochi_from_images(atlas: PetImage, extension_sheet: PetImage) -> PetAsset {
    let mut tracks = standard_tracks(COLUMNS);
    let jump_row = 4 * COLUMNS;

    // A finished turn waves. The Petdex `waving` row is authored here for that,
    // and the extension sheet's longer `celebrate` answers ahead of it below.
    // `jumping` is left alone -- it opens a turn rather than closing one.
    tracks.insert(
        "idle".into(),
        track(
            "idle",
            &[
                (0, 1.20),
                (1, 0.10),
                (2, 0.10),
                (3, 0.10),
                (4, 0.10),
                (5, 0.10),
            ],
            true,
        ),
    );
    // Without this, `landing` falls through to jumping and the pet throws a
    // full celebration every time it is dropped.
    tracks.insert(
        "landing".into(),
        track(
            "landing",
            &[
                (jump_row + 4, 0.10),
                (jump_row + 3, 0.12),
                (jump_row + 2, 0.10),
                (jump_row, 0.18),
            ],
            false,
        ),
    );

    let mut extension_atlas = None;
    let mut extension_columns = 0;
    let mut extension_rows = 0;
    let mut behavior_mappings = BTreeMap::new();

    if let Some(sheet) = Some(extension_sheet).filter(|sheet| {
        sheet.width == CELL_WIDTH * COLUMNS && sheet.height == CELL_HEIGHT * EXTENSION_ROWS
    }) {
        extension_atlas = Some(sheet);
        extension_columns = COLUMNS;
        extension_rows = EXTENSION_ROWS;

        // Indices continue past the package grid, so the extension sheet's
        // first cell is 72. `gaze` is the exception: it points back into the
        // package's own review row, and is played faster the closer the pointer
        // gets, so the tail flick doubles as watching.
        let base = COLUMNS * STANDARD_ROWS;
        let range = |start: usize, count: usize, step: f64| -> Vec<(usize, f64)> {
            (0..count).map(|i| (start + i, step)).collect()
        };
        tracks.insert(
            "gaze".into(),
            track("gaze", &range(8 * COLUMNS, 6, 0.172), true),
        );
        tracks.insert(
            "sleeping".into(),
            track("sleeping", &range(base, 3, 0.667), true),
        );
        tracks.insert(
            "caught".into(),
            track("caught", &range(base + 3, 4, 0.150), true),
        );
        tracks.insert(
            "sitting".into(),
            track("sitting", &range(base + COLUMNS, 4, 0.600), false),
        );
        // `wake` and `stretch` are one capability, and the player only restarts
        // a track when the capability changes, so this runs straight
        // through both states rather than replaying the first half.
        tracks.insert(
            "stretching".into(),
            track("stretching", &stretching_frames(base + COLUMNS * 2, base + COLUMNS * 4), false),
        );
        tracks.insert(
            "greeting".into(),
            track("greeting", &greeting_frames(base + COLUMNS + 4), false),
        );
        tracks.insert(
            "celebrate".into(),
            track("celebrate", &cheering_frames(base + COLUMNS * 3), false),
        );
        // Thrown: once round in 0.48 s, and the other way round to the left.
        let tumble = range(base + COLUMNS * 5, 8, 0.06);
        let mut other_way = tumble.clone();
        other_way[1..].reverse();
        tracks.insert("thrown".into(), track("thrown", &tumble, true));
        tracks.insert("thrown-left".into(), track("thrown-left", &other_way, true));
        tracks.insert(
            "dizzy".into(),
            track("dizzy", &dizzy_frames(base + COLUMNS * 6), false),
        );
        // Nodding along: strong-weak two-beat groove, one pass is `timing::NOD_BEAT`.
        let nod: Vec<(usize, f64)> = [0.22, 0.10, 0.24, 0.18, 0.16, 0.22, 0.18, 0.18]
            .iter()
            .enumerate()
            .map(|(offset, duration)| (base + COLUMNS * 7 + offset, *duration))
            .collect();
        tracks.insert("nodding".into(), track("nodding", &nod, true));

        for (behavior, name) in [
            ("gaze", "gaze"),
            ("sleep", "sleeping"),
            ("caught", "caught"),
            ("sit", "sitting"),
            ("stretch", "stretching"),
            ("celebrate", "celebrate"),
            ("greet", "greeting"),
            ("thrown", "thrown"),
            ("thrownLeft", "thrown-left"),
            ("dizzy", "dizzy"),
            ("nod", "nodding"),
        ] {
            behavior_mappings.insert(behavior.to_string(), name.to_string());
        }
    }

    PetAsset {
        display_name: "Bori".to_string(),
        atlas,
        extension_atlas,
        frame_width: CELL_WIDTH,
        frame_height: CELL_HEIGHT,
        columns: COLUMNS,
        rows: STANDARD_ROWS,
        extension_columns,
        extension_rows,
        tracks,
        behavior_mappings,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use roamling_core::PaletteTargets;

    #[test]
    fn stretching_track_matches_the_runtime_wake_and_stretch() {
        use roamling_core::{BehaviorState, CompanionEvent, CompanionEventKind, DisplaySnapshot,
            PetRuntime, RuntimeTuning, TickInput, WorldPoint, WorldRect};
        let asset = built_in_mochi().unwrap();
        let duration: f64 = asset.tracks["stretching"].frames.iter().map(|frame| frame.duration).sum();
        assert!((duration - 2.6).abs() < 1e-10, "stretching track lasts {duration}");
        let mut pet = PetRuntime::new(WorldPoint::new(500.0, 400.0), RuntimeTuning::default(), 7);
        let frame = WorldRect::new(0.0, 0.0, 1280.0, 800.0);
        pet.set_displays(vec![DisplaySnapshot {
            id: "main".into(), name: "main".into(), frame, visible_frame: frame, scale: 1.0,
        }]);
        pet.set_flags(false, false, true);
        let mut input = TickInput {
            now: 100.0, pointer: WorldPoint::new(-1000.0, -1000.0), primary_button_down: false,
            user_idle_duration: 1000.0, capture_authorized: false, focus_authorized: false,
            did_query_focus: false, queried_focus: None, pointer_is_over_pet: false, affection_held: false,
        };
        for i in 0..=300 {
            input.now = 100.0 + i as f64 / 100.0;
            pet.begin_tick(input.now);
            pet.finish_tick(&input);
        }
        assert_eq!(pet.state(), BehaviorState::Sleep);
        pet.handle_activity_event(CompanionEvent::new("wake", "codex:turn", 104.0,
            CompanionEventKind::AttentionRequired, 1.0, None), 104.0);
        assert_eq!(pet.state(), BehaviorState::Wake);
        // Exact state boundaries, with a small epsilon for floating point timestamps.
        pet.begin_tick(104.0 + roamling_core::timing::WAKE + 1e-8);
        assert_eq!(pet.state(), BehaviorState::Stretch);
        pet.begin_tick(104.0 + duration - 1e-6);
        assert_eq!(pet.state(), BehaviorState::Stretch);
        pet.begin_tick(104.0 + duration + 1e-6);
        assert_eq!(pet.state(), BehaviorState::WaitingForUser);
    }

    /// A hello and a goodbye are the one paw, never the cheer, and the state
    /// lasts exactly as long as it.
    #[test]
    fn the_wave_and_the_state_that_plays_it_are_the_same_length() {
        use roamling_core::source_state::{Milestone, SourceLevel, StateDeclaration};
        use roamling_core::{timing, ActivitySourceType, AnimationResolver, BehaviorState, PetCapability,
            PetRuntime, RuntimeTuning, WorldPoint};
        for (asset, name, expected) in [
            (built_in_mochi().unwrap(), "greeting", timing::FULL_CELEBRATE),
            (package::built_in_ssal().unwrap().asset, "greeting", timing::FULL_CELEBRATE),
        ] {
            let resolver =
                AnimationResolver::new(asset.tracks.clone(), asset.behavior_mappings.clone());
            let track = resolver.resolve(PetCapability::Greet).expect("a wave");
            assert_eq!(track.name, name);
            assert!((track.duration() - expected).abs() < 1e-9, "{name} {}", track.duration());
            assert!(!track.loops);
            let mut pet = PetRuntime::new(WorldPoint::new(500.0, 400.0), RuntimeTuning::default(), 7);
            pet.set_celebrate_track("celebrate", 1.0);
            pet.set_greet_track(&track.name, track.duration());
            for (now, level, milestone) in [
                (103.0, SourceLevel::Beside, None),
                (104.0, SourceLevel::Away, Some(Milestone::SittingEnded)),
            ] {
                pet.declare_state(StateDeclaration { source_id: "app:work".into(), level, milestone, hint: None,
                    source_type: ActivitySourceType::System, focused: true }, now);
            }
            assert_eq!(pet.state(), BehaviorState::Greet);
            pet.begin_tick(104.0 + expected - 1e-6);
            assert_eq!(pet.state(), BehaviorState::Greet, "{name} was cut short");
            pet.begin_tick(104.0 + expected + 1e-6);
            assert_eq!(pet.state(), BehaviorState::Idle, "{name} was held on");
        }
    }

    /// The state is held for as long as the cheer lasts, so the last frame is
    /// the one it leaves on.
    #[test]
    fn the_cheer_and_the_state_that_plays_it_are_the_same_length() {
        use roamling_core::{timing, AnimationResolver, BehaviorState, CompanionEvent,
            CompanionEventKind, PetCapability, PetRuntime, RuntimeTuning, WorldPoint};
        for (asset, name, expected) in [
            (built_in_mochi().unwrap(), "celebrate", timing::FULL_CELEBRATE),
            (package::built_in_ssal().unwrap().asset, "celebrate", timing::FULL_CELEBRATE),
        ] {
            let resolver =
                AnimationResolver::new(asset.tracks.clone(), asset.behavior_mappings.clone());
            let track = resolver.resolve(PetCapability::Celebrate).expect("a cheer");
            assert_eq!(track.name, name);
            assert!((track.duration() - expected).abs() < 1e-9, "{name} {}", track.duration());
            assert!(!track.loops);
            let mut pet = PetRuntime::new(WorldPoint::new(500.0, 400.0), RuntimeTuning::default(), 7);
            pet.set_celebrate_track(&track.name, track.duration());
            pet.handle_activity_event(CompanionEvent::new("done", "codex:turn", 104.0,
                CompanionEventKind::Achievement, 1.0, None), 104.0);
            assert_eq!(pet.state(), BehaviorState::Celebrate);
            pet.begin_tick(104.0 + expected - 1e-6);
            assert_eq!(pet.state(), BehaviorState::Celebrate, "{name} was cut short");
            pet.begin_tick(104.0 + expected + 1e-6);
            assert_eq!(pet.state(), BehaviorState::Idle, "{name} was held on");
        }
    }

    /// The core holds these two states and hears nothing of the tracks, so the
    /// numbers are written on both sides.
    #[test]
    fn being_thrown_has_art_of_its_own_as_long_as_its_states() {
        use roamling_core::{timing, AnimationResolver, PetCapability};
        let asset = built_in_mochi().unwrap();
        let resolver =
            AnimationResolver::new(asset.tracks.clone(), asset.behavior_mappings.clone());
        let cells = |capability| -> Vec<usize> {
            resolver.resolve(capability).unwrap().frames.iter().map(|frame| frame.index).collect()
        };
        assert_eq!(cells(PetCapability::Thrown), (112..120).collect::<Vec<_>>());
        assert_eq!(cells(PetCapability::ThrownLeft), [112, 119, 118, 117, 116, 115, 114, 113]);
        let dizzy = resolver.resolve(PetCapability::Dizzy).unwrap();
        assert!((dizzy.duration() - timing::DIZZY).abs() < 1e-9, "{}", dizzy.duration());
        assert!(!dizzy.loops);
        let extension = asset.extension_atlas.as_ref().unwrap();
        for index in 112..128 {
            let cell = asset.frame_rect(index).expect("on the sheet");
            let middle = ((cell.y + 104) * extension.width + cell.x + 96) * 4 + 3;
            assert_eq!(extension.pixels[middle], 255, "cell {index} is empty");
        }

        // Ssal has his own tumble and dizzy rows on the 8x7 extension sheet (R40).
        let ssal = package::built_in_ssal().unwrap().asset;
        let resolver = AnimationResolver::new(ssal.tracks.clone(), ssal.behavior_mappings.clone());
        let ssal_cells = |capability| -> Vec<usize> {
            resolver.resolve(capability).unwrap().frames.iter().map(|frame| frame.index).collect()
        };
        assert_eq!(ssal_cells(PetCapability::Thrown), (104..112).collect::<Vec<_>>());
        assert_eq!(ssal_cells(PetCapability::ThrownLeft), [104, 111, 110, 109, 108, 107, 106, 105]);
        let ssal_dizzy = resolver.resolve(PetCapability::Dizzy).unwrap();
        assert!((ssal_dizzy.duration() - timing::DIZZY).abs() < 1e-9, "{}", ssal_dizzy.duration());
        assert!(!ssal_dizzy.loops);
        let ssal_ext = ssal.extension_atlas.as_ref().unwrap();
        for index in (84..88).chain(96..120) {
            let cell = ssal.frame_rect(index).expect("on Ssal extension sheet");
            let middle = ((cell.y + 104) * ssal_ext.width + cell.x + 96) * 4 + 3;
            assert_eq!(ssal_ext.pixels[middle], 255, "Ssal cell {index} is empty");
        }
    }

    /// The core counts beats and hears nothing of the track, so the number is
    /// written on both sides.
    #[test]
    fn a_nod_is_one_beat_long_for_both_built_in_pets() {
        use roamling_core::{timing, AnimationResolver, PetCapability};
        for (asset, start) in [
            (built_in_mochi().unwrap(), 128usize),
            (package::built_in_ssal().unwrap().asset, 120usize),
        ] {
            let resolver =
                AnimationResolver::new(asset.tracks.clone(), asset.behavior_mappings.clone());
            let nod = resolver.resolve(PetCapability::Nod).unwrap();
            assert!((nod.duration() - timing::NOD_BEAT).abs() < 1e-9, "{}", nod.duration());
            assert!(nod.loops);
            let mut unique: Vec<usize> = nod.frames.iter().map(|frame| frame.index).collect();
            unique.dedup();
            assert_eq!(unique, (start..start + 8).collect::<Vec<_>>());
            let extension = asset.extension_atlas.as_ref().unwrap();
            for index in start..start + 8 {
                let cell = asset.frame_rect(index).expect("on the sheet");
                let middle = ((cell.y + 104) * extension.width + cell.x + 96) * 4 + 3;
                assert_eq!(extension.pixels[middle], 255, "cell {index} is empty");
            }
        }
    }

    /// Both of the dizzy eyes are found, whole, in every cell. Drawn as open
    /// spirals they were not: one was lit on a black cat, and which one changed
    /// from cell to cell.
    #[test]
    fn both_dizzy_eyes_take_the_eye_colour() {
        const EYE: u8 = 2;
        let extension = PetImageSource::decode(EXTENSION).expect("extension");
        let map = extension.region_map((CELL_WIDTH, CELL_HEIGHT));
        for column in 2..COLUMNS {
            let eye = |from: usize, to: usize| {
                (6 * CELL_HEIGHT..7 * CELL_HEIGHT)
                    .flat_map(|y| (from..to).map(move |x| (x, y)))
                    .filter(|(x, y)| {
                        map.regions()[y * CELL_WIDTH * COLUMNS + column * CELL_WIDTH + x] == EYE
                    })
                    .count()
            };
            for (from, to) in [(0, 87), (87, CELL_WIDTH)] {
                let pixels = eye(from, to);
                assert!((240..300).contains(&pixels), "cell {column}, from {from}: {pixels}");
            }
        }
    }

    /// The sheets are a contract, not just data: `docs/art/mochi-sheet.md` and
    /// `CLAUDE.md` both pin 8 columns by 9 and 8 rows at 192x208.
    #[test]
    fn the_shipped_sheets_are_the_shape_the_tracks_assume() {
        let asset = built_in_mochi().expect("the built-in mascot has to decode");
        assert_eq!(asset.atlas.width, 8 * 192);
        assert_eq!(asset.atlas.height, 9 * 208);
        let extension = asset
            .extension_atlas
            .as_ref()
            .expect("the extension sheet ships too");
        assert_eq!(extension.width, 8 * 192);
        assert_eq!(extension.height, 8 * 208);
    }

    // There used to be a test here asserting the pinned palette equalled a
    // runtime census of the two sheets. Both the census and the anchors it
    // measured are gone: anchors were the wrong description of what the answer
    // cats do, and measuring one on an answer cat returned lightness 11 for a
    // marking that actually sits at 58 (`docs/history/palette-making.md` §0). The pinned
    // values are now a marking measurement, taken in `output/palette-answers/`
    // with the region masks, and `the_default_palette_is_a_byte_identity`
    // below is what keeps them honest.

    /// The controls open at the measured anchors. Going through the palette
    /// path there must be byte-for-byte the same as the ordinary decoder.
    #[test]
    fn the_default_palette_is_a_byte_identity() {
        let asset = built_in_mochi().expect("the built-in mascot has to decode");
        assert_eq!(asset.atlas, PetImage::decode(STANDARD).expect("standard"));
        assert_eq!(
            asset.extension_atlas.expect("extension"),
            PetImage::decode(EXTENSION).expect("extension")
        );
    }

    /// The region split is the whole argument, so it gets a number to defend.
    ///
    /// Measured again when the sheets were redrawn (2026-12-22, R34): marking
    /// 232,056, body 269,963, eyes 26,107. Sorting the drawn pixels by lightness
    /// alone, outside this code, comes close: 237,096 dark and 272,260 light.
    /// The first sheet read 242,663, 228,117 and 21,051.
    ///
    /// The eye figure is worth a band in both directions. Far below and ring
    /// detection has broken. Far above and the false blobs are back: taking every ring at
    /// face value instead of the best pair put 514px of tail into the landing
    /// animation's last frame and 931px into the jump's, which is how this was
    /// found. Neither failure shows up in a render test.
    ///
    /// On the first sheet it was 30,529 until the growth was stopped from
    /// leaving the eye, in two steps. First the eyelid and the socket shading round the eye, brown like
    /// the iris, which is why lightness had let them in. Then the fur beside the
    /// eye, which three steps of growth could reach by walking round the outside
    /// of the rim. Nobody could see either while eyes stayed brown; a black cat
    /// with gold eyes drew them on the cheek.
    #[test]
    fn the_shipped_sheet_splits_into_the_regions_that_were_measured() {
        let standard = PetImageSource::decode(STANDARD).expect("standard");
        let map = standard.region_map((CELL_WIDTH, CELL_HEIGHT));
        let (marking, body, eye) = (map.marking_pixels(), map.body_pixels(), map.eye_pixels());
        assert!(
            (222_000..242_000).contains(&marking),
            "marking pixels moved a long way from the measurement: {marking}"
        );
        assert!(
            (260_000..280_000).contains(&body),
            "body pixels moved a long way from the measurement: {body}"
        );
        assert!(
            (25_000..27_500).contains(&eye),
            "eye pixels left the measured band: {eye}"
        );
    }

    /// Writes each preset's idle row as raw RGBA so it can be looked at.
    ///
    /// Numbers measured off an answer cat are not a promise that the preset
    /// looks right: the operator sits between them and the screen. The same
    /// reason `ROAMLING_WRITE_TRACE` exists -- some things are only true if you
    /// go and check.
    #[test]
    fn write_presets_when_asked() {
        let Some(directory) = std::env::var_os("ROAMLING_WRITE_PRESETS") else {
            return;
        };
        let directory = std::path::PathBuf::from(directory);
        std::fs::create_dir_all(&directory).expect("preset directory");
        assert!(prepare_built_in_mochi_recolor());
        // Three sizes, because three different questions get asked. The idle
        // row is what the close-ups crop. The whole standard sheet is the only
        // way to see a false eye out on a tail in row four, or to check that a
        // catchlight survives in every frame and not just the one being looked
        // at. The extension sheet carries sleeping, caught, sitting and
        // stretching, and "the outline is thin when the mouse picks him up" is
        // a claim about a row that lives only there.
        for (name, palette) in built_in_mochi_presets() {
            let asset = built_in_mochi_recolored(*palette).expect("recoloured");
            let row = CELL_WIDTH * COLUMNS * 4 * CELL_HEIGHT;
            std::fs::write(
                directory.join(format!("{name}.rgba")),
                &asset.atlas.pixels[..row],
            )
            .expect("write");
            std::fs::write(
                directory.join(format!("full.{name}.rgba")),
                &asset.atlas.pixels,
            )
            .expect("write");
            let extension = asset.extension_atlas.as_ref().expect("extension");
            std::fs::write(directory.join(format!("ext.{name}.rgba")), &extension.pixels)
                .expect("write");
        }
        let source = built_in_source().expect("source");
        let regions = source.standard_map.regions();
        let row = CELL_WIDTH * COLUMNS * CELL_HEIGHT;
        std::fs::write(directory.join("regions.bin"), &regions[..row]).expect("write");
        std::fs::write(directory.join("full.regions.bin"), regions).expect("write");
        std::fs::write(
            directory.join("ext.regions.bin"),
            source.extension_map.regions(),
        )
        .expect("write");
        let shape = |width: usize, pixels: usize| format!("{width} {}", pixels / width);
        std::fs::write(
            directory.join("size.txt"),
            format!("{} {}", CELL_WIDTH * COLUMNS, CELL_HEIGHT),
        )
        .expect("write");
        std::fs::write(
            directory.join("full.size.txt"),
            shape(CELL_WIDTH * COLUMNS, regions.len()),
        )
        .expect("write");
        std::fs::write(
            directory.join("ext.size.txt"),
            shape(CELL_WIDTH * COLUMNS, source.extension_map.regions().len()),
        )
        .expect("write");
    }

    #[test]
    fn recoloring_the_shipped_sheets_preserves_every_alpha_byte() {
        let original = built_in_mochi().expect("original");
        assert!(prepare_built_in_mochi_recolor());
        // Every region moved at once: the alpha plane has to survive all three.
        let recolored = built_in_mochi_recolored(Palette::new(
            PaletteTargets::new(214.0, 30.0, 95.0, 120.0),
            PaletteTargets::new(210.0, 80.0, 96.0, 40.0),
            PaletteTargets::new(140.0, 5.0, 90.0, 120.0),
        ))
        .expect("recolored");
        for (before, after) in [
            (&original.atlas, &recolored.atlas),
            (
                original
                    .extension_atlas
                    .as_ref()
                    .expect("original extension"),
                recolored.extension_atlas.as_ref().expect("new extension"),
            ),
        ] {
            assert_eq!(before.pixels.len(), after.pixels.len());
            for (before, after) in before
                .pixels
                .chunks_exact(4)
                .zip(after.pixels.chunks_exact(4))
            {
                assert_eq!(before[3], after[3]);
            }
        }
    }

    /// Every frame every track names has to land on a cell that exists. A typo
    /// in an index is otherwise invisible until the pet blinks out mid-track.
    #[test]
    fn every_track_frame_lands_on_a_real_cell() {
        let asset = built_in_mochi().expect("decode");
        for (name, track) in &asset.tracks {
            for frame in &track.frames {
                assert!(
                    asset.frame_rect(frame.index).is_some(),
                    "track {name} names frame {} and no cell holds it",
                    frame.index
                );
            }
        }
    }

    /// The index continues past the package grid rather than restarting, which
    /// is the whole reason a track never has to say which sheet it means.
    #[test]
    fn the_extension_sheet_continues_the_index() {
        let asset = built_in_mochi().expect("decode");
        let last = asset.frame_rect(71).expect("last package cell");
        assert_eq!(last.sheet, Sheet::Package);
        let first = asset.frame_rect(72).expect("first extension cell");
        assert_eq!(first.sheet, Sheet::Extension);
        assert_eq!((first.x, first.y), (0, 0));
    }

    /// Premultiplication is easy to leave out and invisible until it is on a
    /// screen, so it gets a check: no channel may exceed its own alpha.
    #[test]
    fn the_decoded_sheet_is_premultiplied() {
        let asset = built_in_mochi().expect("decode");
        for pixel in asset.atlas.pixels.chunks_exact(4) {
            let alpha = pixel[3];
            assert!(
                pixel[0] <= alpha && pixel[1] <= alpha && pixel[2] <= alpha,
                "a channel is brighter than its alpha, so the sheet is straight"
            );
        }
    }
}
