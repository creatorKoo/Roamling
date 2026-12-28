// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! What the shell reads off the machine, as core domain values.
//!
//! The macOS counterpart is `MacPlatform.makeServices()`. Nothing Win32 leaves
//! this file: `HMONITOR`, `POINT` and `HWND` do not cross into the runtime.

use roamling_core::{DisplaySnapshot, WorldPoint, WorldRect};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, HDC, HMONITOR, MONITORINFOEXW,
    MONITOR_DEFAULTTOPRIMARY,
};
use windows::Win32::System::Power::{
    CallNtPowerInformation, SystemExecutionState, ES_DISPLAY_REQUIRED,
};
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetLastInputInfo, LASTINPUTINFO, VIRTUAL_KEY, VK_LBUTTON, VK_LCONTROL,
    VK_RBUTTON,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetClassNameW, GetCursorPos, GetLayeredWindowAttributes, GetSystemMetrics,
    GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
    IsZoomed, GWL_EXSTYLE, GWL_STYLE, LAYERED_WINDOW_ATTRIBUTES_FLAGS, LWA_COLORKEY,
    SM_SWAPBUTTON, WS_CAPTION, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TRANSPARENT,
};

/// The world plane is the Windows virtual screen divided by one scale factor.
///
/// It is already top-left/y-down with negative coordinates allowed, which is
/// exactly what `WorldPoint` wants -- so unlike AppKit there is no flip here.
///
/// **Why divide at all.** macOS hands the core *logical points*; a
/// per-monitor-DPI-aware Windows process gets *physical pixels*. Taking the
/// physical plane as the world -- which is what this did until 2026-09-04 --
/// keeps the desktop whole but makes every tuned constant mean something
/// different on the two platforms: walk 160, notice 170 and catch 74 are points
/// on a Mac and pixels here, so a 150% display gets two thirds of the distance.
/// The user reported exactly that: movement and pointer awareness felt short.
///
/// **Why one factor rather than per monitor.** The desktop is *laid out* in
/// physical pixels. Dividing each monitor by its own scale tears the plane --
/// two monitors at different scales would overlap or leave a gap where the
/// desktop has neither. A single scalar is a similarity transform of the whole
/// virtual screen, so the plane stays exactly as connected as Windows says it
/// is. The primary display's scale is the factor, which makes the primary
/// monitor agree with macOS exactly and leaves a secondary at a different scale
/// moving by the ratio between them -- visible only as a slightly different
/// walking speed there, never as a hole in the world.
///
/// **Why it is fixed for the session.** Everything the core holds is in these
/// units, including the resting place written to settings. Changing the factor
/// while the pet is standing somewhere would move it without anything having
/// happened. A display change mid-session is rare and a restart settles it.
pub fn world_scale() -> f64 {
    static SCALE: std::sync::OnceLock<f64> = std::sync::OnceLock::new();
    *SCALE.get_or_init(|| {
        let mut scale = 1.0;
        unsafe {
            // MONITOR_DEFAULTTOPRIMARY, from a point no monitor owns.
            let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
            let mut dpi_x = 96u32;
            let mut dpi_y = 96u32;
            if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok() {
                scale = dpi_x as f64 / 96.0;
            }
        }
        if scale > 0.0 {
            scale
        } else {
            1.0
        }
    })
}

fn rect_to_world(rect: RECT) -> WorldRect {
    let scale = world_scale();
    WorldRect::new(
        rect.left as f64 / scale,
        rect.top as f64 / scale,
        (rect.right - rect.left) as f64 / scale,
        (rect.bottom - rect.top) as f64 / scale,
    )
}

/// `EnumDisplayMonitors` in the order Windows reports it, which puts the
/// primary first often enough not to rely on it -- the core does not care.
pub fn displays() -> Vec<DisplaySnapshot> {
    let mut found: Vec<DisplaySnapshot> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut found as *mut Vec<DisplaySnapshot> as isize),
        );
    }
    found
}

unsafe extern "system" fn collect(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    out: LPARAM,
) -> windows::Win32::Foundation::BOOL {
    let list = &mut *(out.0 as *mut Vec<DisplaySnapshot>);
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if !GetMonitorInfoW(monitor, &mut info.monitorInfo as *mut _).as_bool() {
        return true.into();
    }

    let mut dpi_x = 96u32;
    let mut dpi_y = 96u32;
    let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y);

    let name = String::from_utf16_lossy(&info.szDevice)
        .trim_end_matches('\0')
        .to_string();
    list.push(DisplaySnapshot {
        // Stable within a session, which is all the core asks of it.
        id: name.clone(),
        name,
        frame: rect_to_world(info.monitorInfo.rcMonitor),
        // The taskbar's exclusion, and macOS's `visibleFrame` equivalent.
        visible_frame: rect_to_world(info.monitorInfo.rcWork),
        scale: dpi_x as f64 / 96.0,
    });
    true.into()
}

pub fn pointer() -> WorldPoint {
    let mut point = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut point);
    }
    let scale = world_scale();
    WorldPoint::new(point.x as f64 / scale, point.y as f64 / scale)
}

pub fn primary_button_down() -> bool {
    // The high bit is "currently down"; the low bit is "pressed since last
    // call" and would make the runtime see a click the user already released.
    unsafe {
        let key = primary_button(GetSystemMetrics(SM_SWAPBUTTON) != 0);
        (GetAsyncKeyState(key.0 as i32) as u16 & 0x8000) != 0
    }
}

/// `GetAsyncKeyState` reads the physical button, while `WM_LBUTTONDOWN` follows
/// the user's choice in Settings. On a left-handed mouse the two disagreed: the
/// click caught the pet, and the next tick saw nothing held and dropped it.
fn primary_button(swapped: bool) -> VIRTUAL_KEY {
    if swapped {
        VK_RBUTTON
    } else {
        VK_LBUTTON
    }
}

/// The affection key: left Control, the Windows stand-in for the Mac's left
/// Command. Held, a cursor coming close is a hand rather than a threat.
pub fn affection_held() -> bool {
    unsafe { (GetAsyncKeyState(VK_LCONTROL.0 as i32) as u16 & 0x8000) != 0 }
}

/// Seconds since a text or editing key was last pressed, machine-wide.
///
/// The low bit means "pressed since the previous call", so a key tapped and
/// released between two half-second samples is still seen. Every tracked key is
/// read on every sample: stopping at the first hit would leave the other low
/// bits set and report stale typing on the next sample.
pub fn keyboard_idle_duration() -> f64 {
    static STATE: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();

    let mut pressed = false;
    for key in 0x08..=0xE2 {
        if is_typing_key(key) {
            pressed |= unsafe { (GetAsyncKeyState(key) as u16 & 0x0001) != 0 };
        }
    }

    let now = Instant::now();
    let mut last_key_at = STATE
        .get_or_init(|| Mutex::new(None))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if pressed {
        *last_key_at = Some(now);
    }
    last_key_at
        .map(|at| now.duration_since(at).as_secs_f64())
        .unwrap_or(f64::INFINITY)
}

fn is_typing_key(key: i32) -> bool {
    matches!(
        key,
        // Backspace, Tab, Return, Space and navigation/editing keys.
        0x08 | 0x09 | 0x0D | 0x20..=0x28 | 0x2D..=0x2E
            // Number row, letters and the numeric keypad.
            | 0x30..=0x39 | 0x41..=0x5A | 0x60..=0x6F
            // Punctuation keys on the main keyboard, including OEM 102.
            | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2
    )
}

/// Seconds since the last keyboard or mouse input, machine-wide.
///
/// `GetLastInputInfo` needs no permission at all, unlike the macOS side which
/// had to avoid an event tap to stay permission-free.
pub fn user_idle_duration() -> f64 {
    let mut info = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    unsafe {
        if !GetLastInputInfo(&mut info).as_bool() {
            return 0.0;
        }
        // Both wrap at 49.7 days; the subtraction wraps with them.
        GetTickCount().wrapping_sub(info.dwTime) as f64 / 1000.0
    }
}

/// Whether anything is asking for the display not to go to sleep, which is
/// what a player does for as long as its video plays and is in sight.
///
/// It says that much and no more: not who asks, nor what is playing, and it is
/// one answer for the whole machine. A call or a presentation asks too.
pub fn keeps_display_on() -> bool {
    let mut state = 0u32;
    let answer = unsafe {
        CallNtPowerInformation(
            SystemExecutionState,
            None,
            0,
            Some(&mut state as *mut u32 as *mut std::ffi::c_void),
            std::mem::size_of::<u32>() as u32,
        )
    };
    answer.is_ok() && state & ES_DISPLAY_REQUIRED.0 != 0
}

/// Whether one window has the whole of this display, taskbar and all.
pub fn has_full_screen_window(display: &DisplaySnapshot) -> bool {
    full_screen_window_besides(display, unsafe { GetCurrentProcessId() })
}

struct FrontWindow {
    monitor: RECT,
    /// The process whose windows do not count: the pet's own.
    own: u32,
    is_full_screen: bool,
}

fn full_screen_window_besides(display: &DisplaySnapshot, own: u32) -> bool {
    let scale = world_scale();
    let edge = |value: f64| (value * scale).round() as i32;
    let mut front = FrontWindow {
        monitor: RECT {
            left: edge(display.frame.min_x()),
            top: edge(display.frame.min_y()),
            right: edge(display.frame.max_x()),
            bottom: edge(display.frame.max_y()),
        },
        own,
        is_full_screen: false,
    };
    unsafe {
        // Stopping early is reported as a failure, and is how it always ends.
        let _ = EnumWindows(Some(front_window), LPARAM(&mut front as *mut FrontWindow as isize));
    }
    front.is_full_screen
}

/// Front to back, until the window in the middle of the display.
unsafe extern "system" fn front_window(window: HWND, out: LPARAM) -> BOOL {
    let front = &mut *(out.0 as *mut FrontWindow);
    let mut process = 0u32;
    GetWindowThreadProcessId(window, Some(&mut process));
    // An overlay that lets everything through is drawn over the film too.
    let passes_through = GetWindowLongPtrW(window, GWL_EXSTYLE) as u32
        & (WS_EX_TRANSPARENT.0 | WS_EX_NOACTIVATE.0)
        != 0;
    if process == front.own
        || passes_through
        || !IsWindowVisible(window).as_bool()
        || IsIconic(window).as_bool()
        || is_cloaked(window)
        || has_holes(window)
    {
        return true.into();
    }
    let mut frame = RECT::default();
    if GetWindowRect(window, &mut frame).is_err() {
        return true.into();
    }
    let x = (front.monitor.left + front.monitor.right) / 2;
    let y = (front.monitor.top + front.monitor.bottom) / 2;
    if !(frame.left..frame.right).contains(&x) || !(frame.top..frame.bottom).contains(&y) {
        return true.into();
    }
    let caption = GetWindowLongPtrW(window, GWL_STYLE) as u32 & WS_CAPTION.0 == WS_CAPTION.0;
    front.is_full_screen = fills(frame, front.monitor, IsZoomed(window).as_bool() && caption)
        && !is_desktop(window);
    false.into()
}

/// A maximised window reaches past every edge but the taskbar's, and past that
/// one as well when the taskbar hides itself.
fn fills(window: RECT, monitor: RECT, is_maximised: bool) -> bool {
    !is_maximised
        && window.left <= monitor.left
        && window.top <= monitor.top
        && window.right >= monitor.right
        && window.bottom >= monitor.bottom
}

/// On another virtual desktop, or a store app that is not really open.
unsafe fn is_cloaked(window: HWND) -> bool {
    let mut cloaked = 0u32;
    let answer = DwmGetWindowAttribute(
        window,
        DWMWA_CLOAKED,
        &mut cloaked as *mut u32 as *mut std::ffi::c_void,
        std::mem::size_of::<u32>() as u32,
    );
    answer.is_ok() && cloaked != 0
}

/// Whether what is behind the window can show through parts of it. LG laptops
/// keep one of these over the whole work area, in front of everything and with
/// nothing in it, and it says neither that a film is covered nor that it is one.
///
/// Windows does not tell whether anything is drawn at a given point. It does
/// refuse the attributes of a window that hands over its own alpha, while an
/// ordinary one that is layered, as the Claude app is, answers that it is opaque.
unsafe fn has_holes(window: HWND) -> bool {
    if GetWindowLongPtrW(window, GWL_EXSTYLE) as u32 & WS_EX_LAYERED.0 == 0 {
        return false;
    }
    let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS(0);
    let answer = GetLayeredWindowAttributes(window, None, None, Some(&mut flags));
    answer.is_err() || flags.0 & LWA_COLORKEY.0 != 0
}

/// The wallpaper is a window too, as large as all the displays together.
unsafe fn is_desktop(window: HWND) -> bool {
    let mut name = [0u16; 16];
    let length = GetClassNameW(window, &mut name).max(0) as usize;
    matches!(String::from_utf16_lossy(&name[..length]).as_str(), "Progman" | "WorkerW")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_screen_window_covers_the_taskbar_and_a_maximised_one_is_not_one() {
        let monitor = RECT { left: -1_920, top: 0, right: 0, bottom: 1_080 };
        let window = |by: i32, bottom: i32| RECT {
            left: -1_920 - by, top: -by, right: by, bottom,
        };
        assert!(fills(window(0, 1_080), monitor, false));
        assert!(!fills(window(8, 1_040), monitor, true));
        assert!(!fills(window(0, 1_040), monitor, false), "the size of the work area");
        assert!(!fills(window(8, 1_088), monitor, true), "over a taskbar that hides itself");
    }

    /// A window over a whole display, all but invisible, for a moment. Ignored
    /// because it needs a lit, unlocked desktop:
    /// `cargo test -p roamling-win whole_display -- --ignored`.
    #[test]
    #[ignore]
    fn a_window_over_the_whole_display_is_found_on_that_display_only() {
        use windows::core::w;
        use windows::Win32::Foundation::COLORREF;
        use windows::Win32::UI::HiDpi::{
            SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        };
        use windows::Win32::UI::WindowsAndMessaging::*;
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let displays = displays();
            let before: Vec<bool> = displays.iter().map(|one| full_screen_window_besides(one, 0)).collect();
            let scale = world_scale();
            let frame = displays[0].frame;
            let over_it_all = || {
                CreateWindowExW(
                    WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED, w!("STATIC"), w!(""), WS_POPUP,
                    (frame.min_x() * scale).round() as i32, (frame.min_y() * scale).round() as i32,
                    (frame.size.width * scale).round() as i32, (frame.size.height * scale).round() as i32,
                    None, None, None, None,
                )
                .unwrap()
            };
            let window = over_it_all();
            let _ = SetLayeredWindowAttributes(window, COLORREF(0), 1, LWA_ALPHA);
            let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
            // In front of it, one with nothing drawn in it: its own alpha.
            let overlay = over_it_all();
            let _ = ShowWindow(overlay, SW_SHOWNOACTIVATE);
            let during: Vec<bool> = displays.iter().map(|one| full_screen_window_besides(one, 0)).collect();
            let to_the_pet = has_full_screen_window(&displays[0]);
            let _ = DestroyWindow(window);
            let overlay_alone = full_screen_window_besides(&displays[0], 0);
            let _ = DestroyWindow(overlay);
            println!("before {before:?}  during {during:?}  overlay alone {overlay_alone}");
            assert!(during[0]);
            assert_eq!(overlay_alone, before[0], "an overlay is not a film");
            assert_eq!(during[1..], before[1..]);
            assert_eq!(to_the_pet, before[0], "its own windows are not anyone's film");
        }
    }

    /// A plausible factor, and the same one every time it is asked. Everything
    /// the core holds is in units derived from this, so a value that drifted
    /// mid-session would move the pet without anything having happened.
    #[test]
    fn the_world_scale_is_sane_and_stable() {
        let scale = world_scale();
        assert!(
            (0.5..=8.0).contains(&scale),
            "{scale} is not a display scale"
        );
        assert_eq!(scale, world_scale());
    }

    /// The invariant that catches the mistake this conversion invites: dividing
    /// the displays but not the pointer, or the other way round. Either way the
    /// cursor stops landing on any monitor, and the pet spends its life running
    /// from something that is nowhere.
    #[test]
    fn the_pointer_lands_on_a_display() {
        let displays = displays();
        if displays.is_empty() {
            return; // No desktop session; nothing to check against.
        }
        let pointer = pointer();
        assert!(
            displays
                .iter()
                .any(|display| display.frame.contains(pointer)),
            "pointer {pointer:?} is on none of {:?}",
            displays.iter().map(|d| d.frame).collect::<Vec<_>>()
        );
    }

    #[test]
    fn a_left_handed_mouse_is_held_by_its_other_button() {
        assert_eq!(primary_button(false), VK_LBUTTON);
        assert_eq!(primary_button(true), VK_RBUTTON);
    }

    /// Both rectangles go through the same conversion, so the work area has to
    /// stay inside the monitor it belongs to.
    #[test]
    fn the_work_area_stays_inside_its_display() {
        for display in displays() {
            assert!(display.frame.size.width > 0.0 && display.frame.size.height > 0.0);
            let frame = display.frame;
            let visible = display.visible_frame;
            assert!(
                visible.origin.x >= frame.origin.x - 0.5
                    && visible.origin.y >= frame.origin.y - 0.5
                    && visible.size.width <= frame.size.width + 0.5
                    && visible.size.height <= frame.size.height + 0.5,
                "{visible:?} is not inside {frame:?}"
            );
        }
    }

    #[test]
    fn typing_keys_exclude_mouse_buttons_and_modifiers() {
        for key in [0x01, 0x02, 0x10, 0x11, 0x12, 0x5B, 0x70] {
            assert!(!is_typing_key(key), "{key:#x} is not text or editing");
        }
        for key in [0x08, 0x0D, 0x20, 0x25, 0x2E, 0x30, 0x41, 0x60, 0xBA, 0xE2] {
            assert!(is_typing_key(key), "{key:#x} should count as typing");
        }
    }
}
