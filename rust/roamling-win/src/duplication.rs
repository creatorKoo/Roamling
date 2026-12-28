// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! Reading the screen without stalling on it.
//!
//! `BitBlt` from a screen DC measured 256-1117 ms per readback and did not
//! scale with area, because on a composited desktop it forces a GPU-to-CPU
//! sync no matter how few pixels are asked for. `docs/history/windows.md` section 5
//! carries the numbers. Desktop Duplication is the path that does not: the
//! compositor hands over the frame it already has.
//!
//! Two things fall out of using it that `BitBlt` did not give:
//!
//! - **Change detection is free.** `AcquireNextFrame` times out when nothing
//!   has been drawn since the last call, and a screen that has not changed
//!   still has the luminance it had. Most calls cost nothing at all.
//! - **A locked screen says so.** The duplication is lost rather than quietly
//!   returning black, which is the failure `capture::screen_is_readable` had to
//!   guard against by hand.

use std::time::{Duration, Instant};
use windows::core::Interface;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D, D3D11_CPU_ACCESS_READ,
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_READ, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
    DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
};

pub struct Duplicated {
    /// Row-major BGRA, top row first. Borrowed from the mapped staging texture,
    /// so it only lives until `release`.
    pub width: usize,
    pub height: usize,
    pub stride: usize,
    /// What was drawn to in each of the `MOMENTS` before this, in the frame's
    /// own pixels, or nothing when it was not watched for. It is what tells a
    /// video from the rest of the desktop: `docs/protected-video.md`.
    pub moments: Vec<Vec<RECT>>,
}

/// What a look at the screen came back with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Read,
    /// Nothing was drawn since the last look, so the previous answer stands.
    Unchanged,
    /// The last frame was only now given back. Ask again on a later tick.
    NotYet,
}

/// How long after a frame is given back the next one can be believed.
///
/// While a frame is held, Windows only keeps count of what changed; the pixels
/// are brought up to date by the compositor's next pass after the release.
/// Asking in the same breath reported "nothing changed" twelve times out of
/// twelve on a screen that had, so half of all looks were wasted and the pet
/// judged its seat by a screen one look old. Two passes at 60 Hz, one at 24.
///
/// The frame is still held in between rather than given back at once: a free
/// duplication is copied into on every pass, for as long as the app runs.
const SETTLE: Duration = Duration::from_millis(50);

/// How many moments running a video has to be drawn in. Whatever else is going
/// on, a line of text or a hover, misses one of them.
const MOMENTS: usize = 3;
/// How long each lasts: long enough for a frame at 13 a second to fall in it.
const MOMENT: Duration = Duration::from_millis(80);
/// A moment that ran on for this long says nothing about what is moving. The
/// message loop was held up, by a menu or a machine under load.
const TOO_LONG: Duration = Duration::from_millis(400);

/// One display's duplication, kept alive across captures.
///
/// Creating this costs far more than using it, and `AcquireNextFrame` only
/// answers for a duplication that has been held open, so it is built once and
/// rebuilt only when Windows takes it away.
pub struct Duplication {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    output: IDXGIOutput1,
    duplication: IDXGIOutputDuplication,
    staging: Option<(ID3D11Texture2D, u32, u32)>,
    /// Set while a frame is held; `AcquireNextFrame` will not give another one
    /// until it is released.
    holding: bool,
    released_at: Instant,
    /// The moments so far, while a look is waiting for the rest of them.
    watching: Option<Vec<Vec<RECT>>>,
}

impl Duplication {
    /// `device_name` is what `EnumDisplayMonitors` reported, like `\\.\DISPLAY1`.
    /// Matching on it is what picks the right adapter on a machine with two GPUs.
    pub fn open(device_name: &str) -> Option<Self> {
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
            let mut adapter_index = 0;
            while let Ok(adapter) = factory.EnumAdapters1(adapter_index) {
                adapter_index += 1;
                let mut output_index = 0;
                while let Ok(output) = adapter.EnumOutputs(output_index) {
                    output_index += 1;
                    let Ok(description) = output.GetDesc() else {
                        continue;
                    };
                    let name = String::from_utf16_lossy(&description.DeviceName)
                        .trim_end_matches('\0')
                        .to_string();
                    if name != device_name {
                        continue;
                    }

                    // The device has to be on the adapter that drives this
                    // output, or `DuplicateOutput` refuses.
                    let mut device: Option<ID3D11Device> = None;
                    let mut context: Option<ID3D11DeviceContext> = None;
                    for driver in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
                        let made = D3D11CreateDevice(
                            &adapter,
                            // A device made against an explicit adapter must
                            // say UNKNOWN, which is why the loop passes the
                            // driver type only as a fallback path.
                            windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN,
                            None,
                            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                            None,
                            D3D11_SDK_VERSION,
                            Some(&mut device),
                            None,
                            Some(&mut context),
                        );
                        let _ = driver;
                        if made.is_ok() {
                            break;
                        }
                    }
                    let Some(device) = device else {
                        return None;
                    };
                    let Some(context) = context else {
                        return None;
                    };
                    let output1: IDXGIOutput1 = match output.cast() {
                        Ok(value) => value,
                        Err(_) => return None,
                    };
                    let duplication = match output1.DuplicateOutput(&device) {
                        Ok(value) => value,
                        Err(_) => return None,
                    };
                    return Some(Self {
                        device,
                        context,
                        output: output1,
                        duplication,
                        staging: None,
                        holding: false,
                        released_at: Instant::now(),
                        watching: None,
                    });
                }
            }
            None
        }
    }

    /// Windows takes the duplication away on a mode change, a lock, a
    /// full-screen transition, or a GPU reset. Reopening is the documented
    /// response, and it is why `open` keeps the output around.
    fn reopen(&mut self) -> bool {
        unsafe {
            match self.output.DuplicateOutput(&self.device) {
                Ok(fresh) => {
                    self.duplication = fresh;
                    self.holding = false;
                    self.released_at = Instant::now();
                    self.watching = None;
                    true
                }
                Err(_) => false,
            }
        }
    }

    fn staging_for(&mut self, width: u32, height: u32) -> Option<ID3D11Texture2D> {
        if let Some((texture, w, h)) = &self.staging {
            if *w == width && *h == height {
                return Some(texture.clone());
            }
        }
        let description = D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut texture: Option<ID3D11Texture2D> = None;
        unsafe {
            self.device
                .CreateTexture2D(&description, None, Some(&mut texture))
                .ok()?;
        }
        let texture = texture?;
        self.staging = Some((texture.clone(), width, height));
        Some(texture)
    }

    /// The dirty rectangles of the frame being held. None is the answer to any
    /// trouble: the frame is still good for everything else it is read for.
    unsafe fn redrawn(&self, info: &DXGI_OUTDUPL_FRAME_INFO) -> Vec<RECT> {
        let size = std::mem::size_of::<RECT>();
        let mut rects = vec![RECT::default(); info.TotalMetadataBufferSize as usize / size + 1];
        let mut filled = 0u32;
        let answer = self.duplication.GetFrameDirtyRects(
            (rects.len() * size) as u32,
            rects.as_mut_ptr(),
            &mut filled,
        );
        rects.truncate(if answer.is_ok() { filled as usize / size } else { 0 });
        rects
    }

    fn give_back(&mut self) {
        if self.holding {
            unsafe {
                let _ = self.duplication.ReleaseFrame();
            }
            self.holding = false;
            self.released_at = Instant::now();
        }
    }

    /// Take the next frame, if the screen has drawn one, and hand its pixels to
    /// `read`. A look takes two calls: one gives back the frame the last look
    /// kept, and one at least `SETTLE` later takes the new one.
    ///
    /// With `watch` it takes a few more, to see what is moving. The first frame
    /// comes with everything drawn since the last look, which on a desk in use
    /// is all of it; what is drawn in each of the short moments after it is
    /// what never stops. The pixels are still only read once.
    pub fn next_frame<R>(&mut self, watch: bool, read: R) -> Result<Look, ()>
    where
        R: FnOnce(&[u8], Duplicated),
    {
        unsafe {
            self.give_back();
            let settled = if self.watching.is_some() { MOMENT } else { SETTLE };
            if self.released_at.elapsed() < settled {
                return Ok(Look::NotYet);
            }
            let is_late = self.released_at.elapsed() > TOO_LONG;

            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut resource: Option<IDXGIResource> = None;
            // Zero timeout: this runs on the message loop and must never wait
            // for the compositor to draw something.
            match self
                .duplication
                .AcquireNextFrame(0, &mut info, &mut resource)
            {
                Ok(()) => {}
                Err(error) if error.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                    // Watching, that is a moment in which nothing was drawn, so
                    // nothing is playing. The frame before it still stands.
                    return match self.watching.take() {
                        Some(_) => self.hand_over(Vec::new(), read),
                        None => Ok(Look::Unchanged),
                    };
                }
                Err(error) if error.code() == DXGI_ERROR_ACCESS_LOST => {
                    // Locked screen, mode change, a full-screen app taking
                    // over. Rebuild and let the next tick try again.
                    return if self.reopen() { Ok(Look::NotYet) } else { Err(()) };
                }
                Err(_) => return Err(()),
            }
            self.holding = true;

            // A frame can arrive carrying nothing but a pointer move, and the
            // very first one after `DuplicateOutput` carries nothing at all --
            // the surface is whatever was in that memory, which is zeroes.
            // `LastPresentTime` is how the API says so: zero means the desktop
            // image was not updated, so there is nothing here to read.
            //
            // Reading it anyway produced an all-black field, and an all-black
            // field has no gradient and no spread -- which the seat scorer
            // reads as a *perfectly empty screen* and the pet takes as
            // permission to sit anywhere, including on the user's text. Every
            // capture session began with one.
            if info.LastPresentTime == 0 {
                return match self.watching.take() {
                    Some(_) => self.hand_over(Vec::new(), read),
                    None => Ok(Look::Unchanged),
                };
            }

            let Some(resource) = resource else {
                return Err(());
            };
            let Ok(frame) = resource.cast::<ID3D11Texture2D>() else {
                return Err(());
            };
            let mut description = D3D11_TEXTURE2D_DESC::default();
            frame.GetDesc(&mut description);

            let Some(staging) = self.staging_for(description.Width, description.Height) else {
                return Err(());
            };
            self.context.CopyResource(&staging, &frame);

            let moments = match self.watching.take() {
                None if !watch => Vec::new(),
                None => {
                    self.watching = Some(Vec::new());
                    self.give_back();
                    return Ok(Look::NotYet);
                }
                Some(_) if is_late => Vec::new(),
                Some(mut moments) => {
                    moments.push(self.redrawn(&info));
                    if moments.len() < MOMENTS {
                        self.watching = Some(moments);
                        self.give_back();
                        return Ok(Look::NotYet);
                    }
                    moments
                }
            };
            self.hand_over(moments, read)
        }
    }

    /// Reads the frame that was copied last.
    fn hand_over<R>(&mut self, moments: Vec<Vec<RECT>>, read: R) -> Result<Look, ()>
    where
        R: FnOnce(&[u8], Duplicated),
    {
        let Some((staging, width, height)) = self.staging.clone() else {
            return Err(());
        };
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            if self
                .context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .is_err()
            {
                return Err(());
            }
            let stride = mapped.RowPitch as usize;
            let height = height as usize;
            let pixels = std::slice::from_raw_parts(mapped.pData as *const u8, stride * height);
            read(
                pixels,
                Duplicated {
                    width: width as usize,
                    height,
                    stride,
                    moments,
                },
            );
            self.context.Unmap(&staging, 0);
            Ok(Look::Read)
        }
    }
}

impl Drop for Duplication {
    fn drop(&mut self) {
        if self.holding {
            unsafe {
                let _ = self.duplication.ReleaseFrame();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform;
    use windows::core::w;
    use windows::Win32::Foundation::{COLORREF, RECT};
    use windows::Win32::Graphics::Gdi::{
        CreateSolidBrush, DeleteObject, FillRect, GdiFlush, GetDC, ReleaseDC,
    };
    use windows::Win32::UI::HiDpi::{
        SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows::Win32::UI::WindowsAndMessaging::*;

    unsafe fn pump(milliseconds: u64) {
        let end = Instant::now() + Duration::from_millis(milliseconds);
        let mut message = MSG::default();
        while Instant::now() < end {
            while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&message);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Paints a square a new grey and looks for it, the way the tick does.
    /// Ignored because it needs a lit, unlocked desktop and shows on it:
    /// `cargo test -p roamling-win every_change -- --ignored`.
    #[test]
    #[ignore]
    fn every_change_is_seen_at_the_next_look() {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let display = platform::displays().remove(0);
            let scale = platform::world_scale();
            let x = (display.frame.size.width * scale) as i32 - 160;
            let y = (display.frame.size.height * scale) as i32 - 260;
            let window = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"), w!(""), WS_POPUP, x, y, 120, 120, None, None, None, None,
            )
            .unwrap();
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            // The control paints itself once, over whatever is there.
            pump(100);

            let mut duplication = Duplication::open(&display.id).unwrap();
            let mut missed = Vec::new();
            for step in 0..12u8 {
                let level = 20 + step * 18;
                let context = GetDC(window);
                let brush = CreateSolidBrush(COLORREF(level as u32 * 0x01_01_01));
                FillRect(context, &RECT { left: 0, top: 0, right: 120, bottom: 120 }, brush);
                let _ = GdiFlush();
                let _ = DeleteObject(brush);
                ReleaseDC(window, context);
                pump(300);

                let mut seen = None;
                let mut looks = 0;
                let look = loop {
                    looks += 1;
                    let look = duplication.next_frame(false, |pixels, frame| {
                        let at = (y as usize + 60) * frame.stride + (x as usize + 60) * 4;
                        seen = Some(pixels[at]);
                    });
                    if look != Ok(Look::NotYet) {
                        break look;
                    }
                    pump(16);
                };
                println!("painted {level:3}  saw {seen:?}  {look:?} after {looks} calls");
                if !seen.is_some_and(|seen| seen.abs_diff(level) <= 3) {
                    missed.push(level);
                }
            }
            let _ = DestroyWindow(window);
            assert!(missed.is_empty(), "missed {missed:?}");
        }
    }
}
