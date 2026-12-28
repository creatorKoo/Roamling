// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! A downsampled luminance view of one display, so the pet can tell a busy
//! part of the screen from an empty one.
//!
//! It does not read the screen. Sixty-four columns across a whole monitor is
//! roughly forty pixels per sample -- enough to see that a region is dense,
//! nowhere near enough to see what it says. No OCR, no image ever written
//! anywhere. `docs/history/mvp.md` MVP 4.
//!
//! The frame comes from Desktop Duplication rather than `BitBlt`. See
//! `duplication.rs` for why, and `docs/history/windows.md` section 5 for the numbers
//! that made the original plan wrong.

use crate::duplication::{Duplication, Look};
use crate::platform;
use roamling_core::{DisplaySnapshot, LuminanceField, ScreenMotion, WorldRect};
use windows::Win32::Foundation::RECT;
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, OpenInputDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS,
};

/// The macOS provider's number, so both platforms hand the scorer the same
/// shape of field. `MacCaptureProvider.sampleColumns`.
const COLUMNS: usize = 64;

pub struct Capture {
    pub field: Option<LuminanceField>,
    /// What was moving, in world units. Goes to the core with `field`, which
    /// decides what it means.
    pub motion: ScreenMotion,
    pub read_ms: f64,
    pub shrink_ms: f64,
    /// The screen had not been drawn to since the last look, so the previous
    /// answer still stands. Most calls end here and cost almost nothing.
    pub unchanged: bool,
    /// No look was taken yet; ask again next tick. See `duplication::Look`.
    pub pending: bool,
}

/// Holds the duplication open between captures, because opening it is the
/// expensive part and `AcquireNextFrame` only answers for one already held.
#[derive(Default)]
pub struct Capturer {
    duplication: Option<Duplication>,
    opened_for: String,
}

impl Capturer {
    pub fn luminance(&mut self, display: &DisplaySnapshot) -> Capture {
        let mut result = Capture {
            field: None,
            motion: ScreenMotion::default(),
            read_ms: 0.0,
            shrink_ms: 0.0,
            unchanged: false,
            pending: false,
        };
        if !screen_is_readable() {
            return result;
        }
        if self.opened_for != display.id || self.duplication.is_none() {
            self.duplication = Duplication::open(&display.id);
            self.opened_for = display.id.clone();
        }
        let Some(duplication) = self.duplication.as_mut() else {
            return result;
        };

        let rows = ((COLUMNS as f64 * (display.frame.size.height / display.frame.size.width))
            .round() as usize)
            .max(2);
        let mut samples: Option<Vec<f64>> = None;
        let mut moments = Vec::new();
        let mut shrink_ms = 0.0;

        let at = std::time::Instant::now();
        // Nothing plays without keeping the display on, and watching for what
        // moves takes a few frames more than looking does.
        let outcome = duplication.next_frame(platform::keeps_display_on(), |pixels, frame| {
            let started = std::time::Instant::now();
            samples = Some(average(
                pixels,
                frame.width,
                frame.height,
                frame.stride,
                rows,
            ));
            let in_world =
                |rect: &RECT| on_display(rect, frame.width, frame.height, display.frame);
            moments = frame.moments.iter().map(|moment| moment.iter().map(in_world).collect()).collect();
            shrink_ms = started.elapsed().as_secs_f64() * 1000.0;
        });
        result.read_ms = (at.elapsed().as_secs_f64() * 1000.0 - shrink_ms).max(0.0);
        result.shrink_ms = shrink_ms;

        match outcome {
            Ok(Look::Read) => {
                result.motion = ScreenMotion {
                    moments,
                    is_full_screen: platform::has_full_screen_window(display),
                };
                result.field = samples.map(|samples| LuminanceField {
                    bounds: display.frame,
                    columns: COLUMNS,
                    rows,
                    samples,
                });
            }
            Ok(Look::Unchanged) => result.unchanged = true,
            Ok(Look::NotYet) => result.pending = true,
            Err(()) => {
                // Gone for good rather than merely lost; drop it so the next
                // call opens a fresh one.
                self.duplication = None;
            }
        }
        result
    }
}

/// A rectangle of the frame's pixels, where the display is in the world.
fn on_display(rect: &RECT, width: usize, height: usize, display: WorldRect) -> WorldRect {
    let across = display.size.width / width.max(1) as f64;
    let down = display.size.height / height.max(1) as f64;
    WorldRect::new(
        display.min_x() + rect.left as f64 * across,
        display.min_y() + rect.top as f64 * down,
        (rect.right - rect.left) as f64 * across,
        (rect.bottom - rect.top) as f64 * down,
    )
}

/// Box-average the frame down to the sample grid.
///
/// Averaging rather than picking one pixel per cell is the whole point: a page
/// of text point-sampled reads as blank, which is exactly the thing this is
/// here to notice.
///
/// **Every pixel counts, and that is a deliberate reversal.** This used to take
/// at most sixteen samples per axis per cell, on the reasoning that sixteen is
/// plenty to tell dense from empty. It is not. A cell on a 2560-wide screen is
/// forty pixels across, so the cap stepped by three and looked at one pixel in
/// nine -- and a one-pixel antialiased stroke has two chances in three of being
/// stepped straight over. Faint text is exactly the case made of thin strokes
/// and low contrast, and the pet sat on it. macOS never had this problem: it
/// asks ScreenCaptureKit for a 64-column image and the system scaler reads
/// every pixel.
///
/// The cost of reading all of them is paid back by doing integer work per
/// pixel. The 51 ms that justified the cap was floating-point per pixel with a
/// cast; weights scaled to 1024 make it a multiply-add on bytes.
fn average(pixels: &[u8], width: usize, height: usize, stride: usize, rows: usize) -> Vec<f64> {
    // Rec. 709, scaled so the three sum to exactly 1024 -- the screen is sRGB
    // and this is the same weighting macOS reaches through a DeviceGray
    // context. The two will not agree bit for bit and nothing requires them to:
    // the differential fixture takes a field as *input* and pins only the
    // scoring done with it.
    const BLUE: u64 = 74;
    const GREEN: u64 = 732;
    const RED: u64 = 218;
    const UNIT: u64 = 1_024;

    if width == 0 || height == 0 || rows == 0 {
        return vec![0.0; COLUMNS * rows];
    }

    // Which column each source x falls in, worked out once rather than as a
    // division inside the inner loop.
    let column_for: Vec<usize> = (0..width)
        .map(|x| (x * COLUMNS / width).min(COLUMNS - 1))
        .collect();

    // A screen far beyond 4K would make reading every row cost more than the
    // answer is worth. Skipping rows keeps the horizontal resolution, which is
    // the axis that catches the vertical stems letters are mostly made of.
    let row_step = (height * width).div_ceil(4_000_000).max(1);

    let mut totals = vec![0u64; COLUMNS * rows];
    let mut counts = vec![0u64; COLUMNS * rows];

    for y in (0..height).step_by(row_step) {
        let target = (y * rows / height).min(rows - 1) * COLUMNS;
        let line = y * stride;
        if line + width * 4 > pixels.len() {
            continue;
        }
        let row = &pixels[line..line + width * 4];
        for (x, pixel) in row.chunks_exact(4).enumerate() {
            let at = target + column_for[x];
            totals[at] += BLUE * pixel[0] as u64 + GREEN * pixel[1] as u64 + RED * pixel[2] as u64;
            counts[at] += 1;
        }
    }

    totals
        .iter()
        .zip(counts.iter())
        .map(|(total, count)| {
            if *count == 0 {
                0.0
            } else {
                *total as f64 / (*count as f64 * UNIT as f64 * 255.0)
            }
        })
        .collect()
}

/// The statistic the seat scorer actually uses, over the whole field.
///
/// `VisualEmptiness` scores a region by the mean difference between
/// neighbouring cells, against a reference of 0.02 -- a figure calibrated on
/// macOS against rendered terminal output. Printing the same number here is the
/// only way to tell a field that is too flat to judge from a scorer that is
/// judging it wrongly.
pub fn mean_gradient(field: &roamling_core::LuminanceField) -> f64 {
    let mut total = 0.0;
    let mut count = 0usize;
    for row in 0..field.rows {
        for column in 0..field.columns {
            let Some(value) = field.sample(column as i64, row as i64) else {
                continue;
            };
            if column + 1 < field.columns {
                if let Some(right) = field.sample(column as i64 + 1, row as i64) {
                    total += (right - value).abs();
                    count += 1;
                }
            }
            if row + 1 < field.rows {
                if let Some(below) = field.sample(column as i64, row as i64 + 1) {
                    total += (below - value).abs();
                    count += 1;
                }
            }
        }
    }
    if count == 0 {
        0.0
    } else {
        total / count as f64
    }
}

/// Whether there is anything to look at.
///
/// A locked workstation switches the input desktop to Winlogon's secure one.
/// Desktop Duplication reports that honestly by losing the duplication, but
/// this is checked first anyway: it costs nothing and it keeps the pet from
/// rebuilding a duplication it cannot use, over and over, while the machine
/// sits locked. Also true while a UAC prompt owns the desktop.
pub fn screen_is_readable() -> bool {
    unsafe {
        match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) {
            Ok(desktop) => {
                let _ = CloseDesktop(desktop);
                true
            }
            Err(_) => false,
        }
    }
}

impl Capturer {
    /// Let go of the duplication.
    ///
    /// Unlike `BitBlt`, this path holds a D3D11 device and an open duplication
    /// between captures -- that is what makes it fast. The cost is a GPU
    /// resource kept alive in a process that runs all day, which may be enough
    /// to stop the GPU idling all the way down. Whether it actually is has not
    /// been measured. Releasing it the moment the user turns capture off is
    /// cheap either way, and reopening costs only the next capture.
    pub fn release(&mut self) {
        self.duplication = None;
        self.opened_for.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A BGRA frame of white paper with thin, faint vertical strokes across the
    /// left half -- one pixel wide, every third pixel, at the contrast of grey
    /// text on white. The right half is bare.
    fn page(width: usize, height: usize) -> Vec<u8> {
        let mut pixels = vec![0xFFu8; width * height * 4];
        for y in 0..height {
            for x in (0..width / 2).step_by(3) {
                let at = (y * width + x) * 4;
                // 190 on 255: light grey, the kind of text this kept missing.
                pixels[at] = 190;
                pixels[at + 1] = 190;
                pixels[at + 2] = 190;
            }
        }
        pixels
    }

    /// The defect this replaced: stepping through a cell can land entirely
    /// between one-pixel strokes, so a page of faint text reads as bare paper
    /// and the pet sits on it. Reading every pixel cannot miss them.
    #[test]
    fn faint_thin_text_is_not_stepped_over() {
        let (width, height) = (COLUMNS * 40, 40 * 8);
        let pixels = page(width, height);
        let samples = average(&pixels, width, height, width * 4, 8);
        assert_eq!(samples.len(), COLUMNS * 8);

        // One stroke in three columns of pixels, at 190 against 255:
        // (190 + 255 + 255) / 3 = 233.3, so about 0.915 of full white.
        let inked = samples[0];
        assert!(
            (inked - 233.0 / 255.0).abs() < 0.01,
            "the written half averaged {inked}, not the ink it actually has"
        );

        // The bare half is white, and the two halves have to be far enough
        // apart that a seat chooser can tell them apart at all.
        let bare = samples[COLUMNS - 1];
        assert!((bare - 1.0).abs() < 1e-6, "the bare half averaged {bare}");
        assert!(
            bare - inked > 0.05,
            "written and bare paper differ by only {}",
            bare - inked
        );
    }

    #[test]
    fn a_redrawn_rectangle_lands_where_its_display_is() {
        let display = WorldRect::new(-1_280.0, 100.0, 1_280.0, 720.0);
        let rect = RECT { left: 480, top: 270, right: 960, bottom: 540 };
        assert_eq!(
            on_display(&rect, 1_920, 1_080, display),
            WorldRect::new(-960.0, 280.0, 320.0, 180.0),
        );
    }

    /// A window that keeps being drawn, with and without the flag Chrome gives a
    /// protected video, and a pet that is not drawn standing in the middle of
    /// it: the whole path, from the screen to where the pet goes. Ignored
    /// because it needs a lit, unlocked desktop and shows on it:
    /// `cargo test -p roamling-win leaves_a_video -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn a_pet_leaves_a_video_of_either_kind_and_nothing_else() {
        use crate::platform;
        use roamling_core::{PetRuntime, RuntimeTuning, TickInput, WorldPoint, WorldSize};
        use std::time::{Duration, Instant};
        use windows::core::{w, Interface};
        use windows::Win32::Graphics::Direct3D11::*;
        use windows::Win32::Graphics::Dxgi::{Common::*, *};
        use windows::Win32::System::Power::*;
        use windows::Win32::UI::HiDpi::*;
        use windows::Win32::UI::WindowsAndMessaging::*;

        const AT: (i32, i32) = (60, 60);
        const SIZE: (i32, i32) = (640, 360);

        let run = |flags: DXGI_SWAP_CHAIN_FLAG, is_playing: bool| unsafe {
            // What a player asks for, and the end of this process takes back.
            let kept_on = if is_playing { ES_DISPLAY_REQUIRED } else { EXECUTION_STATE(0) };
            SetThreadExecutionState(ES_CONTINUOUS | kept_on);
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let window = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"), w!(""), WS_POPUP, AT.0, AT.1, SIZE.0, SIZE.1, None, None, None, None,
            )
            .unwrap();
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            let (mut device, mut context) = (None, None);
            D3D11CreateDevice(
                None, windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE, None,
                D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION,
                Some(&mut device), None, Some(&mut context),
            )
            .unwrap();
            let (device, context): (ID3D11Device, ID3D11DeviceContext) =
                (device.unwrap(), context.unwrap());
            let factory: IDXGIFactory2 =
                device.cast::<IDXGIDevice>().unwrap().GetAdapter().unwrap().GetParent().unwrap();
            let chain = factory
                .CreateSwapChainForHwnd(
                    &device, window,
                    &DXGI_SWAP_CHAIN_DESC1 {
                        Width: SIZE.0 as u32,
                        Height: SIZE.1 as u32,
                        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                        BufferCount: 2,
                        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                        Flags: flags.0 as u32,
                        ..Default::default()
                    },
                    None, None,
                )
                .unwrap();

            let displays = platform::displays();
            let scale = platform::world_scale();
            let centre = WorldPoint::new(
                (AT.0 + SIZE.0 / 2) as f64 / scale, (AT.1 + SIZE.1 / 2) as f64 / scale,
            );
            let display =
                displays.iter().find(|display| display.frame.contains(centre)).unwrap().clone();
            let mut pet = PetRuntime::new(centre, RuntimeTuning::default(), 7);
            pet.set_displays(displays);
            pet.set_object_size(WorldSize::new(96.0, 104.0));
            pet.set_next_wander_at(f64::INFINITY);

            let mut capturer = Capturer::default();
            let started = Instant::now();
            let mut looked_at = f64::NEG_INFINITY;
            let mut left_at = None;
            let mut looks = 0;
            let mut frame = 0u32;
            let mut message = MSG::default();
            while started.elapsed() < Duration::from_secs(20) && left_at.is_none() {
                while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&message);
                }
                // A picture, a little different every time.
                let mut target = None;
                let buffer: ID3D11Texture2D = chain.GetBuffer(0).unwrap();
                device.CreateRenderTargetView(&buffer, None, Some(&mut target)).unwrap();
                let shade = 0.3 + (frame % 60) as f32 * 0.004;
                context.ClearRenderTargetView(&target.unwrap(), &[shade, 0.4, 0.5, 1.0]);
                let _ = chain.Present(0, DXGI_PRESENT(0));
                frame += 1;

                let now = started.elapsed().as_secs_f64();
                pet.begin_tick(now);
                let out = pet.finish_tick(&TickInput {
                    now, pointer: WorldPoint::new(-9_000.0, -9_000.0), primary_button_down: false,
                    user_idle_duration: 5.0, capture_authorized: true, focus_authorized: false,
                    did_query_focus: false, queried_focus: None, pointer_is_over_pet: false,
                    affection_held: false,
                });
                if out.position.distance(centre) > 150.0 {
                    left_at = Some(now);
                }
                let is_due = out
                    .luminance_requests
                    .first()
                    .is_some_and(|request| now - looked_at >= request.interval);
                if is_due {
                    let look = capturer.luminance(&display);
                    if !look.pending {
                        looked_at = now;
                    }
                    if let Some(field) = look.field {
                        looks += 1;
                        let largest = |rects: &Vec<WorldRect>| {
                            rects.iter().map(|one| one.size.width * one.size.height).fold(0.0, f64::max)
                                / (display.frame.size.width * display.frame.size.height)
                        };
                        let under = field.samples[((centre.y - display.frame.min_y())
                            / field.cell_size().height) as usize * field.columns
                            + ((centre.x - display.frame.min_x()) / field.cell_size().width) as usize];
                        println!(
                            "{now:5.1}s  under the pet {under:.4}  drawn {:.0?}% of the display",
                            look.motion.moments.iter().map(|one| 100.0 * largest(one)).collect::<Vec<_>>(),
                        );
                        pet.see_screen(field, &look.motion, now);
                    }
                }
                std::thread::sleep(Duration::from_millis(16));
            }
            let _ = DestroyWindow(window);
            assert!(looks > 0, "nothing to look at: is the display on?");
            left_at
        };

        let protected = run(DXGI_SWAP_CHAIN_FLAG_DISPLAY_ONLY, true);
        println!("left the protected one after {protected:?}");
        let ordinary = run(DXGI_SWAP_CHAIN_FLAG(0), true);
        println!("left the ordinary one after {ordinary:?}");
        let animation = run(DXGI_SWAP_CHAIN_FLAG(0), false);
        println!("left the animation after {animation:?}");
        assert!(protected.is_some_and(|at| at < 18.0));
        assert!(ordinary.is_some_and(|at| at < 18.0));
        assert_eq!(animation, None, "nobody is watching that");
    }

    /// The instrument that found the black-frame bug, so it gets its own guard:
    /// a flat field has no gradient at all, and the seat scorer reads exactly
    /// that as a perfectly empty screen.
    #[test]
    fn a_flat_field_has_no_gradient_and_a_checkerboard_has_all_of_it() {
        let flat = roamling_core::LuminanceField::new(
            roamling_core::WorldRect::new(0.0, 0.0, 100.0, 100.0),
            4,
            4,
            vec![0.0; 16],
        )
        .expect("field");
        assert_eq!(mean_gradient(&flat), 0.0);

        let checker: Vec<f64> = (0..16).map(|i| ((i / 4 + i % 4) % 2) as f64).collect();
        let busy = roamling_core::LuminanceField::new(
            roamling_core::WorldRect::new(0.0, 0.0, 100.0, 100.0),
            4,
            4,
            checker,
        )
        .expect("field");
        assert_eq!(mean_gradient(&busy), 1.0);
    }

    /// The old cap, reproduced, to show it was not a theoretical loss: stepping
    /// by three over strokes drawn every three pixels can see none of them.
    #[test]
    fn the_sixteen_sample_cap_could_miss_every_stroke() {
        let (width, height) = (COLUMNS * 40, 40 * 8);
        let pixels = page(width, height);
        let cell = width / COLUMNS;
        let step = cell.div_ceil(16).max(1);
        assert_eq!(step, 3, "the cap stepped by three on a screen this wide");

        // Start one pixel in, which is where a cell boundary lands for many
        // columns, and every sample falls between the strokes.
        let mut total = 0u64;
        let mut count = 0u64;
        for y in (0..40).step_by(step) {
            for x in (1..cell).step_by(step) {
                let at = (y * width + x) * 4;
                total += pixels[at] as u64;
                count += 1;
            }
        }
        let seen = total as f64 / count as f64 / 255.0;
        assert!(
            seen > 0.99,
            "the cap saw {seen}; if it saw the ink this test is no longer the point"
        );

        // And what is actually there is meaningfully darker.
        let truth = average(&pixels, width, height, width * 4, 8)[0];
        assert!(
            seen - truth > 0.05,
            "stepping lost only {}, which would not have mattered",
            seen - truth
        );
    }
}
