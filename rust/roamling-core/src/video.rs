// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! Where a video is playing (R35, R36).
//!
//! The system hands a capture nothing but black where a protected one is, and
//! black with no detail in it is what the seat scorer calls perfectly empty.
//! So the pet used to walk to the middle of the film and sleep there. An
//! ordinary one shows its picture, which keeps the pet off most of it in a
//! window and off none of it on the whole screen. What tells either from the
//! rest of the desktop is that it never stops being drawn, while something
//! keeps the display from going to sleep. `docs/protected-video.md`.

use std::sync::Arc;

use crate::clearance::rooms_among;
use crate::emptiness::LuminanceField;
use crate::geometry::{WorldPoint, WorldRect, WorldSize};

/// Half an 8-bit level. Every pixel behind a sample has to be black for the
/// average to come in under it.
const BLACK: f64 = 0.001;
/// How much of a redrawn area has to be black. Subtitles and a control bar are
/// not protected, so they show up in the capture on top of the black.
const BLACK_SHARE: f64 = 0.8;
/// The part of the height that has to be black without exception. Subtitles
/// sit below it and controls sit above and below; the text of an application
/// that happens to have a black background sits in it.
const PICTURE_BAND: (f64, f64) = (0.15, 0.65);
/// An area this wide, or this tall, for its display is a film with bars.
const SPANS_DISPLAY: f64 = 0.95;
/// A paused video is not redrawn. How long it is still taken for one.
const FORGET_AFTER: f64 = 600.0;
/// Two sightings this close together are one video rather than two flashes.
const CONFIRM_WITHIN: f64 = 10.0;
/// How long a single sighting keeps asking for the look that would confirm it.
const SECOND_LOOK_WITHIN: f64 = 5.0;
/// A video over this much of its display leaves nowhere else to be, once
/// there is no clear spot left beside it.
const COVERS_DISPLAY: f64 = 0.5;
/// How much of a cell has to be drawn to. One on the edge of a video carries
/// whatever is beside it too.
const COVERED: f64 = 0.9;
/// An ordinary video not seen moving for this long is no longer kept clear of.
/// Its picture is still there to be seen if it is only paused, and what moved
/// may have been text streaming by while a video played somewhere else.
const MOVING_LASTS: f64 = 10.0;
/// Less black than this and the film is over, whatever is still dark. Lower
/// than the bar for noticing it: a pause screen puts words over the picture.
const STILL_THERE: f64 = 0.3;

const NEVER: f64 = f64::NEG_INFINITY;

/// A block of whole cells, both ends included.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Cells {
    first_column: usize,
    last_column: usize,
    first_row: usize,
    last_row: usize,
}

/// What a look says besides how bright the display is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ScreenMotion {
    /// What was drawn to in each of a few short moments running, just before
    /// the look. Empty unless something is keeping the display on, the way a
    /// player does. Everything drawn since the last look will not do: a few
    /// seconds of a desk in use add up to the whole display.
    pub moments: Vec<Vec<WorldRect>>,
    /// Whether one window has the whole display to itself.
    pub is_full_screen: bool,
}

/// Where on a display a video is, for asking whether the pet is on it.
#[derive(Debug, Clone, PartialEq)]
pub struct VideoArea {
    bounds: WorldRect,
    columns: usize,
    rows: usize,
    cells: Vec<bool>,
    /// The same, and what was seen moving once. Nobody has to leave that, and
    /// nobody has to walk into it either.
    suspected: Vec<bool>,
}

impl VideoArea {
    fn cell(&self) -> WorldSize {
        WorldSize::new(
            self.bounds.size.width / self.columns as f64,
            self.bounds.size.height / self.rows as f64,
        )
    }

    /// Whether a body standing at `point` is on the video. A little more than
    /// the body: a cell the video fills less of than `COVERED` is not one of
    /// its own, and the picture may reach that far into it.
    pub fn is_under(&self, point: WorldPoint, body: WorldSize) -> bool {
        self.touches(&self.cells, point, body)
    }

    fn touches(&self, cells: &[bool], point: WorldPoint, body: WorldSize) -> bool {
        let cell = self.cell();
        let across = body.width / 2.0 + cell.width * COVERED;
        let down = body.height / 2.0 + cell.height * COVERED;
        let span = |low: f64, high: f64, size: f64, count: usize| {
            let first = ((low / size).floor().max(0.0) as usize).min(count);
            first..((high / size).ceil().max(0.0) as usize).clamp(first, count)
        };
        let (x, y) = (point.x - self.bounds.min_x(), point.y - self.bounds.min_y());
        span(y - down, y + down, cell.height, self.rows).any(|row| {
            span(x - across, x + across, cell.width, self.columns)
                .any(|column| cells[row * self.columns + column])
        })
    }

    /// Whether a straight walk goes over the video on its way, or ends on it.
    pub fn is_crossed(&self, from: WorldPoint, to: WorldPoint, body: WorldSize) -> bool {
        let cell = self.cell();
        let steps = (from.distance(to) / (cell.width.min(cell.height) / 2.0)).ceil().max(1.0) as usize;
        (1..=steps).any(|step| {
            let done = step as f64 / steps as f64;
            let at = WorldPoint::new(from.x + (to.x - from.x) * done, from.y + (to.y - from.y) * done);
            self.touches(&self.suspected, at, body)
        })
    }

    /// Everywhere inside `within` that a body fits without being on the video,
    /// whatever else is there.
    pub(crate) fn rooms_off(&self, within: WorldRect, body: WorldSize) -> impl Iterator<Item = WorldPoint> + '_ {
        rooms_among(self.bounds, self.columns, self.rows, &self.cells, within, body)
            .filter(move |room| !self.is_under(*room, body))
    }
}

/// `moving` without the pet's own breathing, which never stops either. What
/// moves under and around its body is a video only where that goes on past it
/// both ways, across and up or down. Beside a video it goes on one way only,
/// and a pet standing on its corner is still on it.
fn without_the_pet(field: &LuminanceField, mut moving: Vec<bool>, pet: WorldRect) -> Vec<bool> {
    let cell = field.cell_size();
    let near = WorldRect::new(
        pet.min_x() - cell.width,
        pet.min_y() - cell.height,
        pet.size.width + cell.width * 2.0,
        pet.size.height + cell.height * 2.0,
    );
    let is_near = |column: usize, row: usize| {
        let left = field.bounds.min_x() + column as f64 * cell.width;
        let top = field.bounds.min_y() + row as f64 * cell.height;
        left < near.max_x()
            && left + cell.width > near.min_x()
            && top < near.max_y()
            && top + cell.height > near.min_y()
    };
    let seen = moving.clone();
    // The first cell past the pet in this direction.
    let goes_on = |mut column: usize, mut row: usize, across: isize, down: isize| loop {
        let (Some(x), Some(y)) = (column.checked_add_signed(across), row.checked_add_signed(down)) else {
            return false;
        };
        if x >= field.columns || y >= field.rows {
            return false;
        }
        (column, row) = (x, y);
        if !is_near(column, row) {
            return seen[row * field.columns + column];
        }
    };
    for (index, is_moving) in moving.iter_mut().enumerate() {
        let (column, row) = (index % field.columns, index / field.columns);
        *is_moving &= !is_near(column, row)
            || (goes_on(column, row, -1, 0) || goes_on(column, row, 1, 0))
                && (goes_on(column, row, 0, -1) || goes_on(column, row, 0, 1));
    }
    moving
}

/// The cells drawn to in every one of the moments.
fn moving_cells(field: &LuminanceField, moments: &[Vec<WorldRect>]) -> Vec<bool> {
    let cell = field.cell_size();
    let mut moving = vec![!moments.is_empty(); field.samples.len()];
    for moment in moments {
        let mut covered = vec![0.0; field.samples.len()];
        for rect in moment {
            let span = |low: f64, high: f64, size: f64, count: usize| {
                let first = (low / size).floor().max(0.0) as usize;
                first..((high / size).ceil().max(0.0) as usize).min(count)
            };
            let (left, right) = (rect.min_x() - field.bounds.min_x(), rect.max_x() - field.bounds.min_x());
            let (top, bottom) = (rect.min_y() - field.bounds.min_y(), rect.max_y() - field.bounds.min_y());
            for row in span(top, bottom, cell.height, field.rows) {
                let y = row as f64 * cell.height;
                let down = bottom.min(y + cell.height) - top.max(y);
                for column in span(left, right, cell.width, field.columns) {
                    let x = column as f64 * cell.width;
                    let across = right.min(x + cell.width) - left.max(x);
                    covered[row * field.columns + column] +=
                        across * down / (cell.width * cell.height);
                }
            }
        }
        for (is_moving, covered) in moving.iter_mut().zip(covered) {
            *is_moving &= covered >= COVERED;
        }
    }
    moving
}

/// The cells of `mask` that touch, gathered into blocks, without the ones too
/// small to be in the way of a pet of this size.
fn blocks(field: &LuminanceField, mut mask: Vec<bool>, body: WorldSize) -> Vec<(Cells, Vec<usize>)> {
    let cell = field.cell_size();
    let mut found = Vec::new();
    for start in 0..mask.len() {
        if !std::mem::take(&mut mask[start]) {
            continue;
        }
        let (mut members, mut at) = (vec![start], 0);
        while let Some(index) = members.get(at).copied() {
            at += 1;
            let (row, column) = (index / field.columns, index % field.columns);
            let mut reach = |is_there: bool, next: usize| {
                if is_there && std::mem::take(&mut mask[next]) {
                    members.push(next);
                }
            };
            reach(column > 0, index.wrapping_sub(1));
            reach(column + 1 < field.columns, index + 1);
            reach(row > 0, index.wrapping_sub(field.columns));
            reach(row + 1 < field.rows, index + field.columns);
        }
        let rows = members.iter().map(|index| index / field.columns);
        let columns = members.iter().map(|index| index % field.columns);
        let area = Cells {
            first_column: columns.clone().min().unwrap_or(0),
            last_column: columns.max().unwrap_or(0),
            first_row: rows.clone().min().unwrap_or(0),
            last_row: rows.max().unwrap_or(0),
        };
        // A cell more than was counted: the ones cut by its edges were not.
        let width = (area.last_column - area.first_column + 2) as f64 * cell.width;
        let height = (area.last_row - area.first_row + 2) as f64 * cell.height;
        if width >= body.width && height >= body.height {
            found.push((area, members));
        }
    }
    found
}

impl Cells {
    fn all(field: &LuminanceField) -> Self {
        Self {
            first_column: 0,
            last_column: field.columns - 1,
            first_row: 0,
            last_row: field.rows - 1,
        }
    }

    fn contains(&self, column: usize, row: usize) -> bool {
        (self.first_column..=self.last_column).contains(&column)
            && (self.first_row..=self.last_row).contains(&row)
    }

    fn indices<'a>(&self, columns: usize) -> impl Iterator<Item = usize> + 'a {
        let block = *self;
        (block.first_row..=block.last_row).flat_map(move |row| {
            (block.first_column..=block.last_column).map(move |column| row * columns + column)
        })
    }

    fn count(&self) -> usize {
        (self.last_column - self.first_column + 1) * (self.last_row - self.first_row + 1)
    }
}

fn is_mostly_black(field: &LuminanceField, area: Cells) -> bool {
    let black = area.indices(field.columns).filter(|index| field.samples[*index] <= BLACK).count();
    black as f64 >= area.count() as f64 * BLACK_SHARE
}

/// The part of the display a moving black area says is a video, if it does.
fn as_video(field: &LuminanceField, area: Cells) -> Option<Cells> {
    let rows = (area.last_row - area.first_row + 1) as f64;
    let picture_is_black = area.indices(field.columns).all(|index| {
        let height = ((index / field.columns - area.first_row) as f64 + 0.5) / rows;
        !(PICTURE_BAND.0..=PICTURE_BAND.1).contains(&height) || field.samples[index] <= BLACK
    });
    if !picture_is_black || !is_mostly_black(field, area) {
        return None;
    }
    // A film wider than its display has black above and below it that is not
    // redrawn. The pet fits in there, and the subtitles go there.
    let columns = (area.last_column - area.first_column + 1) as f64 / field.columns as f64;
    let whole = Cells::all(field);
    if columns >= SPANS_DISPLAY || rows / field.rows as f64 >= SPANS_DISPLAY {
        let (mut bars, mut black) = (0usize, 0usize);
        for index in whole.indices(field.columns) {
            if !area.contains(index % field.columns, index / field.columns) {
                bars += 1;
                black += usize::from(field.samples[index] <= BLACK);
            }
        }
        if black as f64 >= bars as f64 * BLACK_SHARE {
            return Some(whole);
        }
    }
    Some(area)
}

/// What the looks at one display have said about video so far.
#[derive(Debug, Clone, Default)]
pub(crate) struct VideoMemory {
    /// The last look, as it was before anything was marked in it.
    seen: Option<LuminanceField>,
    /// For every cell of `seen`, when it was last redrawn while black.
    redrawn_at: Vec<f64>,
    /// Seen on two looks running, so it is not a window that opened black.
    confirmed: bool,
    sighted_at: Option<f64>,
    /// For every cell, when it was last seen moving with a picture in it, and
    /// whether that was twice running.
    moved_at: Vec<f64>,
    is_moving: Vec<bool>,
    /// The last look had something moving in it that was not known to move.
    glimpsed_at: Option<f64>,
    film: Option<Film>,
}

/// A video of either kind in a window with the display to itself. That says
/// more than the picture does, so it outlasts a pause and a still scene.
#[derive(Debug, Clone, Copy)]
struct Film {
    seen_at: f64,
    confirmed: bool,
}

impl VideoMemory {
    /// Takes in one look: the field, and what was moving in it. `pet` is where
    /// the pet's body is; nothing smaller than it is in its way.
    pub(crate) fn see(
        &mut self,
        field: LuminanceField,
        motion: &ScreenMotion,
        pet: WorldRect,
        now: f64,
    ) {
        let body = pet.size;
        let is_same_grid = self.seen.as_ref().is_some_and(|seen| {
            seen.bounds == field.bounds && seen.columns == field.columns && seen.rows == field.rows
        });
        if !is_same_grid {
            // Another display, so nothing known about the last one applies.
            *self = Self {
                redrawn_at: vec![NEVER; field.samples.len()],
                moved_at: vec![NEVER; field.samples.len()],
                is_moving: vec![false; field.samples.len()],
                ..Self::default()
            };
        }
        let moving = without_the_pet(&field, moving_cells(&field, &motion.moments), pet);
        self.see_black(&field, &moving, body, now);
        self.see_picture(&field, &moving, body, now);
        self.see_film(&field, &moving, motion.is_full_screen, body, now);
        self.seen = Some(field);
        self.settle();
    }

    /// A protected video: moving, and black.
    fn see_black(&mut self, field: &LuminanceField, moving: &[bool], body: WorldSize, now: f64) {
        for (at, sample) in self.redrawn_at.iter_mut().zip(&field.samples) {
            if *sample > BLACK {
                *at = NEVER;
            }
        }
        let before = self.redrawn_at.clone();
        let black = moving
            .iter()
            .zip(&field.samples)
            .map(|(is_moving, sample)| *is_moving && *sample <= BLACK)
            .collect();
        for (area, _) in blocks(field, black, body) {
            if let Some(video) = as_video(field, area) {
                let seen_before = video
                    .indices(field.columns)
                    .filter(|index| now - before[*index] <= CONFIRM_WITHIN)
                    .count();
                self.confirmed |= seen_before * 2 >= video.count();
                self.sighted_at = Some(now);
                for index in video.indices(field.columns) {
                    if field.samples[index] <= BLACK {
                        self.redrawn_at[index] = now;
                    }
                }
            } else if is_mostly_black(field, area) {
                // Words over the middle of a video already known to be one.
                for index in area.indices(field.columns) {
                    if self.redrawn_at[index] > NEVER {
                        self.redrawn_at[index] = now;
                    }
                }
            }
        }
    }

    /// An ordinary one: moving, with a picture in it.
    fn see_picture(&mut self, field: &LuminanceField, moving: &[bool], body: WorldSize, now: f64) {
        let had_glimpse = self.glimpsed_at.take().is_some();
        let mut news = 0;
        for (_, members) in blocks(field, moving.to_vec(), body) {
            // What is known to be protected is remembered as that, for longer.
            for index in members.into_iter().filter(|index| self.redrawn_at[*index] < now) {
                self.is_moving[index] |= now - self.moved_at[index] <= CONFIRM_WITHIN;
                news += usize::from(!self.is_moving[index]);
                self.moved_at[index] = now;
            }
        }
        // One look more, not one after another: a desk in use has something
        // new moving in it every time.
        let body_cells = body.width * body.height / (field.cell_size().width * field.cell_size().height);
        if !had_glimpse && news as f64 >= body_cells {
            self.glimpsed_at = Some(now);
        }
        self.let_still_ones_go(now);
    }

    fn see_film(
        &mut self, field: &LuminanceField, moving: &[bool], is_full_screen: bool, body: WorldSize,
        now: f64,
    ) {
        let share = moving.iter().filter(|cell| **cell).count() as f64 / moving.len().max(1) as f64;
        // An upright one has a third of the display, and black beside it.
        let is_alone = || {
            let beside = || moving.iter().zip(&field.samples).filter(|(is_moving, _)| !**is_moving);
            let black = beside().filter(|(_, sample)| **sample <= BLACK).count();
            black as f64 >= beside().count() as f64 * BLACK_SHARE
                && !blocks(field, moving.to_vec(), body).is_empty()
        };
        if !is_full_screen && self.film.take().is_some() {
            // The picture went with the window, so it is no longer all over the
            // display. Where it has gone is what this look saw moving.
            for (is_moving, at) in self.is_moving.iter_mut().zip(&mut self.moved_at) {
                if *at < now {
                    (*is_moving, *at) = (false, NEVER);
                }
            }
        }
        self.film = match self.film {
            _ if !is_full_screen => None,
            film if share < COVERS_DISPLAY && !is_alone() => film,
            film => Some(Film {
                seen_at: now,
                confirmed: film
                    .is_some_and(|film| film.confirmed || now - film.seen_at <= CONFIRM_WITHIN),
            }),
        };
    }

    /// True when there were any.
    fn let_still_ones_go(&mut self, now: f64) -> bool {
        let mut has_changed = false;
        for (is_moving, at) in self.is_moving.iter_mut().zip(&self.moved_at) {
            if *is_moving && now - *at > MOVING_LASTS {
                *is_moving = false;
                has_changed = true;
            }
        }
        has_changed
    }

    /// Lets go of what has not been redrawn for too long. True when that
    /// changed anything, and the field has to be marked again.
    pub(crate) fn expire(&mut self, now: f64) -> bool {
        let mut has_changed = self.let_still_ones_go(now);
        if self.film.is_some_and(|film| now - film.seen_at > FORGET_AFTER) {
            self.film = None;
            has_changed = true;
        }
        if self.sighted_at.is_none() {
            return has_changed;
        }
        for at in &mut self.redrawn_at {
            if *at > NEVER && now - *at > FORGET_AFTER {
                *at = NEVER;
                has_changed = true;
            }
        }
        if has_changed {
            self.settle();
        }
        has_changed
    }

    fn settle(&mut self) {
        if self.redrawn_at.iter().all(|at| *at == NEVER) {
            self.confirmed = false;
            self.sighted_at = None;
        }
    }

    fn is_video(&self, index: usize) -> bool {
        self.film.is_some_and(|film| film.confirmed)
            || self.redrawn_at[index] > NEVER
            || self.is_moving[index]
    }

    /// The last look with every cell of a video turned into content. Black
    /// next to white is as busy as the scorer can be told anything is.
    pub(crate) fn marked(&self) -> Option<LuminanceField> {
        let mut field = self.seen.clone()?;
        for index in 0..field.samples.len() {
            if self.is_video(index) {
                field.samples[index] = ((index / field.columns + index % field.columns) % 2) as f64;
            }
        }
        Some(field)
    }

    /// The same cells by themselves, if there are any.
    pub(crate) fn area(&self) -> Option<Arc<VideoArea>> {
        let field = self.seen.as_ref()?;
        let cells: Vec<bool> = (0..field.samples.len()).map(|index| self.is_video(index)).collect();
        let suspected: Vec<bool> = cells
            .iter()
            .zip(&self.moved_at)
            .map(|(is_video, at)| *is_video || self.glimpsed_at.is_some_and(|glimpsed| glimpsed == *at))
            .collect();
        suspected.contains(&true).then(|| {
            Arc::new(VideoArea {
                bounds: field.bounds,
                columns: field.columns,
                rows: field.rows,
                cells,
                suspected,
            })
        })
    }

    /// The display the looks were of.
    pub(crate) fn bounds(&self) -> Option<WorldRect> {
        self.seen.as_ref().map(|field| field.bounds)
    }

    fn share(&self) -> f64 {
        let known = self.redrawn_at.iter().filter(|at| **at > NEVER).count();
        known as f64 / self.redrawn_at.len().max(1) as f64
    }

    /// Big enough, and seen twice, so it may drive the pet off its display.
    pub(crate) fn covers_display(&self) -> bool {
        self.film.is_some_and(|film| film.confirmed)
            || self.confirmed && self.share() >= COVERS_DISPLAY
    }

    /// A window with the display to itself is showing one.
    pub(crate) fn is_film(&self) -> bool {
        self.film.is_some()
    }

    /// Enough of it is left that the film is still on.
    pub(crate) fn is_still_there(&self) -> bool {
        self.film.is_some() || self.share() >= STILL_THERE
    }

    /// Seen only once: worth a second look soon.
    pub(crate) fn wants_second_look(&self, now: f64) -> bool {
        let is_recent = |at: f64| now - at <= SECOND_LOOK_WITHIN;
        self.film.is_some_and(|film| !film.confirmed && is_recent(film.seen_at))
            || self.glimpsed_at.is_some_and(is_recent)
            || !self.confirmed
                && self.sighted_at.is_some_and(is_recent)
                && self.share() >= COVERS_DISPLAY
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLUMNS: usize = 64;
    const ROWS: usize = 40;
    const SCREEN: WorldRect = WorldRect {
        origin: crate::geometry::WorldPoint { x: 0.0, y: 0.0 },
        size: WorldSize { width: 1_600.0, height: 1_000.0 },
    };
    /// The pet, asleep in a corner out of the way.
    const PET: WorldRect = WorldRect {
        origin: crate::geometry::WorldPoint { x: 1_504.0, y: 0.0 },
        size: WorldSize { width: 96.0, height: 104.0 },
    };

    fn screen(sample: impl Fn(f64, f64) -> f64) -> LuminanceField {
        let samples = (0..ROWS * COLUMNS)
            .map(|index| {
                sample(
                    ((index % COLUMNS) as f64 + 0.5) * 25.0,
                    ((index / COLUMNS) as f64 + 0.5) * 25.0,
                )
            })
            .collect();
        LuminanceField::new(SCREEN, COLUMNS, ROWS, samples).unwrap()
    }

    /// The same thing drawn in every moment of the look.
    fn drawn(rects: &[WorldRect]) -> ScreenMotion {
        ScreenMotion { moments: vec![rects.to_vec(); 3], is_full_screen: false }
    }

    /// An ordinary picture: something everywhere, nowhere black.
    fn picture() -> LuminanceField {
        screen(|x, y| 0.3 + 0.2 * (x + y) / 2_600.0)
    }

    fn playing_in(rect: WorldRect) -> LuminanceField {
        screen(|x, y| {
            if rect.contains(crate::geometry::WorldPoint::new(x, y)) { 0.0 } else { 0.4 }
        })
    }

    #[test]
    fn a_black_area_that_keeps_being_drawn_is_a_video_and_a_still_one_is_not() {
        let window = WorldRect::new(200.0, 200.0, 800.0, 450.0);
        let mut memory = VideoMemory::default();
        memory.see(playing_in(window), &drawn(&[]), PET, 1.0);
        assert_eq!(memory.marked(), Some(playing_in(window)), "a black wallpaper stays empty");
        memory.see(playing_in(window), &drawn(&[window]), PET, 4.0);
        assert_eq!(memory.share(), 800.0 * 450.0 / 1.6e6);
        assert!(!memory.covers_display(), "a window leaves the rest of the desktop");
        // An ordinary window redrawn beside it changes nothing.
        let beside = WorldRect::new(1_100.0, 200.0, 300.0, 300.0);
        memory.see(playing_in(window), &drawn(&[beside]), PET, 7.0);
        assert_eq!(memory.share(), 800.0 * 450.0 / 1.6e6);
    }

    #[test]
    fn subtitles_and_controls_do_not_hide_it_and_text_on_black_is_not_one() {
        let subtitles = screen(|x, y| {
            if (400.0..1_200.0).contains(&x) && (850.0..925.0).contains(&y) { 0.3 } else { 0.0 }
        });
        let mut memory = VideoMemory::default();
        memory.see(subtitles.clone(), &drawn(&[SCREEN]), PET, 1.0);
        memory.see(subtitles, &drawn(&[SCREEN]), PET, 2.0);
        assert!(memory.covers_display());

        // A terminal with a black background: as black overall, but its lines
        // run through the middle.
        let terminal = screen(|x, y| if x < 250.0 && y < 700.0 { 0.2 } else { 0.0 });
        let mut memory = VideoMemory::default();
        memory.see(terminal.clone(), &drawn(&[SCREEN]), PET, 1.0);
        memory.see(terminal, &drawn(&[SCREEN]), PET, 2.0);
        assert_eq!(memory.share(), 0.0);
    }

    #[test]
    fn the_bars_of_a_film_belong_to_it() {
        let film = WorldRect::new(0.0, 175.0, 1_600.0, 650.0);
        let mut memory = VideoMemory::default();
        memory.see(screen(|_, _| 0.0), &drawn(&[film]), PET, 1.0);
        assert_eq!(memory.share(), 1.0);
        // Below a browser's own bars they do not: that is a page.
        let mut memory = VideoMemory::default();
        memory.see(screen(|_, y| if y < 175.0 { 0.5 } else { 0.0 }), &drawn(&[film]), PET, 1.0);
        assert_eq!(memory.share(), 0.65);
    }

    #[test]
    fn one_black_flash_asks_for_a_second_look_and_settles_nothing() {
        let mut memory = VideoMemory::default();
        memory.see(screen(|_, _| 0.0), &drawn(&[SCREEN]), PET, 10.0);
        assert!(!memory.covers_display());
        assert!(memory.wants_second_look(10.5));
        assert!(!memory.wants_second_look(16.0), "it does not go on asking");
        // Black still, and nothing drawn: a window that opened black.
        memory.see(screen(|_, _| 0.0), &drawn(&[]), PET, 11.0);
        assert!(!memory.covers_display());
        memory.see(screen(|_, _| 0.0), &drawn(&[SCREEN]), PET, 12.0);
        assert!(memory.covers_display());
        assert!(!memory.wants_second_look(12.0));
    }

    #[test]
    fn a_pause_is_remembered_for_ten_minutes_and_a_picture_ends_it_at_once() {
        let mut memory = VideoMemory::default();
        for now in [10.0, 13.0] {
            memory.see(screen(|_, _| 0.0), &drawn(&[SCREEN]), PET, now);
        }
        assert!(!memory.expire(612.0));
        assert!(memory.is_still_there());
        assert!(memory.expire(614.0));
        assert!(!memory.is_still_there() && !memory.covers_display());
        assert_eq!(memory.marked(), Some(screen(|_, _| 0.0)));

        for now in [700.0, 703.0] {
            memory.see(screen(|_, _| 0.0), &drawn(&[SCREEN]), PET, now);
        }
        assert!(memory.covers_display());
        memory.see(screen(|_, _| 0.5), &drawn(&[SCREEN]), PET, 706.0);
        assert!(!memory.is_still_there() && !memory.covers_display());
    }

    #[test]
    fn words_over_a_paused_film_do_not_end_it() {
        let mut memory = VideoMemory::default();
        for now in [10.0, 13.0] {
            memory.see(screen(|_, _| 0.0), &drawn(&[SCREEN]), PET, now);
        }
        // Title and synopsis on the left, a control bar along the bottom.
        memory.see(
            screen(|x, y| {
                if (x < 700.0 && (300.0..700.0).contains(&y)) || y > 850.0 { 0.3 } else { 0.0 }
            }),
            &drawn(&[SCREEN]),
            PET,
            16.0,
        );
        assert!(memory.is_still_there());
    }

    #[test]
    fn only_what_is_drawn_every_moment_is_moving() {
        let video = WorldRect::new(200.0, 200.0, 800.0, 450.0);
        let desk = WorldRect::new(0.0, 0.0, 1_600.0, 1_000.0);
        // Someone is using the desk: once in a while all of it is drawn, and
        // what is drawn over the video arrives as two rectangles, cut through
        // the middle of a cell.
        let motion = ScreenMotion {
            moments: vec![
                vec![desk],
                vec![video, WorldRect::new(1_200.0, 100.0, 200.0, 200.0)],
                vec![
                    WorldRect::new(200.0, 200.0, 800.0, 110.0),
                    WorldRect::new(200.0, 310.0, 800.0, 340.0),
                ],
            ],
            is_full_screen: false,
        };
        let mut memory = VideoMemory::default();
        memory.see(playing_in(video), &motion, PET, 1.0);
        assert_eq!(memory.share(), 800.0 * 450.0 / 1.6e6);
        // All of it drawn all the time is no black video, only a busy desk.
        let mut memory = VideoMemory::default();
        memory.see(playing_in(video), &drawn(&[desk]), PET, 1.0);
        assert_eq!(memory.share(), 800.0 * 450.0 / 1.6e6, "and what is black in it still is one");
    }

    #[test]
    fn an_ordinary_video_in_a_window_is_marked_while_it_moves() {
        let window = WorldRect::new(200.0, 200.0, 800.0, 450.0);
        let marked = |memory: &VideoMemory| {
            let (now, before) = (memory.marked().unwrap(), picture());
            now.samples.iter().zip(&before.samples).filter(|(a, b)| a != b).count()
        };
        let mut memory = VideoMemory::default();
        memory.see(picture(), &drawn(&[window]), PET, 1.0);
        assert_eq!(marked(&memory), 0, "once is anything at all");
        memory.see(picture(), &drawn(&[window]), PET, 7.0);
        assert_eq!(marked(&memory), 32 * 18);
        // It misses a look and is still one; paused, it is a picture again.
        memory.see(picture(), &drawn(&[]), PET, 13.0);
        assert_eq!(marked(&memory), 32 * 18);
        assert!(!memory.expire(17.0));
        assert!(memory.expire(17.5));
        assert_eq!(marked(&memory), 0);

        // A spinner is smaller than the pet, and nothing to keep clear of.
        let spinner = WorldRect::new(400.0, 400.0, 50.0, 50.0);
        for now in [20.0, 23.0] {
            memory.see(picture(), &drawn(&[spinner]), PET, now);
        }
        assert_eq!(marked(&memory), 0);
    }

    #[test]
    fn an_ordinary_video_drives_it_off_only_from_a_full_screen_window() {
        // An agent's words streaming down a maximised window while a song
        // plays in a small one look just like this.
        let mut memory = VideoMemory::default();
        for now in [1.0, 4.0, 7.0] {
            memory.see(picture(), &drawn(&[SCREEN]), PET, now);
        }
        assert!(!memory.covers_display() && !memory.wants_second_look(7.5));

        let playing = ScreenMotion { is_full_screen: true, ..drawn(&[SCREEN]) };
        let still = ScreenMotion { moments: Vec::new(), is_full_screen: true };
        let mut memory = VideoMemory::default();
        memory.see(picture(), &still, PET, 1.0);
        assert!(!memory.is_still_there(), "a full screen of slides is not a film");
        memory.see(picture(), &playing, PET, 4.0);
        assert!(!memory.covers_display() && memory.wants_second_look(4.5));
        memory.see(picture(), &playing, PET, 5.0);
        assert!(memory.covers_display() && !memory.wants_second_look(5.5));

        // Paused it stays one for ten minutes; out of full screen it is over.
        memory.see(picture(), &still, PET, 100.0);
        assert!(!memory.expire(605.0) && memory.is_still_there());
        assert!(memory.expire(606.0) && !memory.is_still_there());
        for now in [700.0, 701.0] {
            memory.see(picture(), &playing, PET, now);
        }
        assert!(memory.covers_display());
        memory.see(picture(), &drawn(&[SCREEN]), PET, 704.0);
        assert!(!memory.is_still_there() && !memory.covers_display());
    }

    /// Where the pet stands, for a body in the middle of `at`.
    fn pet_at(x: f64, y: f64) -> WorldRect {
        WorldRect::new(x - PET.size.width / 2.0, y - PET.size.height / 2.0, PET.size.width, PET.size.height)
    }

    #[test]
    fn the_pet_breathing_is_a_video_only_where_one_goes_on_past_it() {
        let video = WorldRect::new(400.0, 200.0, 800.0, 450.0);
        let known = |pet: WorldRect, rects: &[WorldRect]| {
            let mut memory = VideoMemory::default();
            for now in [1.0, 2.0] {
                memory.see(picture(), &drawn(&[rects, &[pet]].concat()), pet, now);
            }
            memory.area()
        };
        let count = |area: &VideoArea| area.cells.iter().filter(|cell| **cell).count();
        // By itself, wherever the grid cuts it, and in a corner of the display.
        for (x, y) in [(200.0, 800.0), (212.0, 811.0), (48.0, 948.0), (1_552.0, 52.0)] {
            assert_eq!(known(pet_at(x, y), &[]), None, "{x},{y}");
        }
        // Beside the video, on each side, and off its corner: the video and no more.
        let around = [(300.0, 400.0), (1_300.0, 400.0), (800.0, 100.0), (800.0, 750.0), (1_290.0, 740.0)];
        for (x, y) in around {
            let area = known(pet_at(x, y), &[video]).unwrap();
            assert_eq!(count(&area), 32 * 18, "{x},{y}");
            assert!(!area.is_under(WorldPoint::new(x, y), PET.size), "{x},{y}");
        }
        // On it, across its edge, on its corner: the video, all of it.
        for (x, y) in [(800.0, 400.0), (400.0, 400.0), (800.0, 650.0), (1_180.0, 630.0), (400.0, 200.0)] {
            let area = known(pet_at(x, y), &[video]).unwrap();
            assert_eq!(count(&area), 32 * 18, "{x},{y}");
            assert!(area.is_under(WorldPoint::new(x, y), PET.size), "{x},{y}");
        }
    }

    #[test]
    fn a_glimpse_is_looked_at_once_more_and_walked_round_meanwhile() {
        let video = WorldRect::new(400.0, 200.0, 800.0, 450.0);
        let (left, right) = (WorldPoint::new(200.0, 400.0), WorldPoint::new(1_400.0, 400.0));
        let mut memory = VideoMemory::default();
        memory.see(picture(), &drawn(&[video]), PET, 1.0);
        assert!(memory.wants_second_look(1.5) && !memory.wants_second_look(6.5));
        let area = memory.area().expect("something may be there");
        assert!(!area.is_under(video.center(), PET.size), "nobody has to leave for it yet");
        assert!(area.is_crossed(left, right, PET.size));
        assert!(!area.is_crossed(left, WorldPoint::new(200.0, 900.0), PET.size));

        memory.see(picture(), &drawn(&[video]), PET, 2.0);
        assert!(!memory.wants_second_look(2.5));
        let area = memory.area().unwrap();
        assert!(area.is_under(video.center(), PET.size) && area.is_crossed(left, right, PET.size));

        // Something new every time is a desk in use, and not looked at all the time.
        let mut memory = VideoMemory::default();
        let asked = (0..8).filter(|k| {
            let now = f64::from(*k);
            let window = WorldRect::new(50.0 + 180.0 * now, 100.0, 170.0, 300.0);
            memory.see(picture(), &drawn(&[window]), PET, now);
            memory.wants_second_look(now + 0.5)
        });
        assert_eq!(asked.count(), 4);
        // One that has gone again leaves nothing behind.
        memory.see(picture(), &drawn(&[]), PET, 60.0);
        assert_eq!(memory.area(), None);
    }

    #[test]
    fn beside_an_upright_film_there_is_nothing_but_black() {
        let upright = WorldRect::new(500.0, 0.0, 600.0, 1_000.0);
        let see = |beside: f64| {
            let mut memory = VideoMemory::default();
            let field = screen(|x, _| if (500.0..1_100.0).contains(&x) { 0.3 } else { beside });
            for now in [1.0, 2.0] {
                let playing = ScreenMotion { is_full_screen: true, ..drawn(&[upright]) };
                memory.see(field.clone(), &playing, PET, now);
            }
            memory.covers_display()
        };
        assert!(see(0.0));
        assert!(!see(0.6), "a clip in a page of slides");
    }
}
