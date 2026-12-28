// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

// A console follows a console-subsystem process around, which is wrong for
// something that lives in the tray. Debug builds keep it, because the state
// log printed there is how the loop is watched while it is being built.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! W4: the Windows shell.
//!
//! The pet's decisions are not here. `roamling-core::PetRuntime` makes all of
//! them and this drives it -- reads the machine, hands it a `TickInput`, and
//! puts the result on screen. The macOS side reaches the same runtime through
//! uniffi; this side links it directly and pays no FFI.
//!
//! The window itself came out of the W0 spike (`output/w0/rust-overlay`), which
//! established on real hardware that Windows can do the seven things the
//! overlay needs. See `docs/history/windows.md`, section 9.

mod autostart;
mod capture;
mod diagnostics;
mod duplication;
mod effects;
mod focus;
mod media;
mod persistence;
mod platform;
mod settings;
mod shell;
mod sprite;
mod strings;
mod tray;
mod tuning;
mod update;
mod usage_guide;

use persistence::{
    guide_seen, is_work_app, persist_work_app_label, remember, remember_guide, remember_tuning,
    stored_tuning,
};
use roamling_agent::{installer, Agent, Receiver};
use roamling_core::{
    look_frame_index, AnimationResolver, BehaviorState, DisplaySnapshot, FocusActivity,
    InteractionOutput, PetAnimationPlayer, PetCapability, PetRuntime, ScreenSide, TickInput,
    WorldPoint, WorldSize,
};
use roamling_pet::{package, PetAsset};
use settings::Settings;
use sprite::Surface;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;
use strings::localized;
use windows::core::{w, Result};
use windows::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The pet's footprint in world units, matching `PetOverlayPanel.baseSize`.
/// The sheet's cells are twice this -- it is a 2x asset.
const BASE_WIDTH: f64 = 96.0;
const BASE_HEIGHT: f64 = 104.0;
const FOCUS_SAMPLE_INTERVAL: f64 = 0.5;
/// How often to ask Windows whether something is playing. Asking does not look
/// at the screen; what it saves is waiting for the next look that does.
const PLAYBACK_SAMPLE_INTERVAL: f64 = 1.0;
/// How often to come back while a look at the screen is under way.
const LOOKING_TICK_MS: u32 = 30;
/// The packaging check's "you have seen enough" timer. Not 1: that one is the
/// tick, and re-arming it here would change the frame rate instead.
const SMOKE_TIMER: usize = 2;
/// `installer/roamling.iss` passes this before it deletes the program.
const REMOVE_HOOKS_FLAG: &str = "--remove-hooks";

struct App {
    pet: PetRuntime,
    asset: PetAsset,
    /// The colour being worn. Remembered in settings, so this is the loaded
    /// value at startup rather than the sheet's own.
    palette: roamling_core::Palette,
    ssal_source: Option<package::SsalPalette>,
    /// Packages found on disk, and which one is showing. `None` is the
    /// built-in mascot, which is always available and never fails to load.
    catalog: Vec<package::PetDescriptor>,
    current_package: Option<std::path::PathBuf>,
    resolver: AnimationResolver,
    player: PetAnimationPlayer,
    /// Cached, because the tick needs the scale under the pet and enumerating
    /// monitors sixty times a second to learn it would be absurd.
    displays: Vec<DisplaySnapshot>,
    started: Instant,
    surface: Option<Surface>,
    /// Frame and scale currently on screen, so an unchanged tick redraws none.
    drawn: Option<(usize, f64)>,
    /// Set while the user is holding the pet, so drags can report a distance.
    drag_from: Option<POINT>,
    dragged: bool,
    /// What `SetTimer` is currently armed at, so it is only re-armed on change.
    tick_ms: u32,
    /// The user's own size multiplier, multiplied into the display's scale.
    /// `runtime.scale` on the macOS side, and the same settings key.
    scale: f64,
    /// What changed and when, for "Copy Diagnostics". Fed from the core's
    /// per-tick `diagnostics`, which keeps nothing itself.
    log: diagnostics::DiagnosticsLog,
    /// The runtime takes these but does not hand them back, so the menu keeps
    /// its own copy of what it last set.
    roaming: bool,
    avoiding: bool,
    interactive: bool,
    /// Presentation only and deliberately not persisted: every launch shows
    /// the pet again even if the previous one ended while hidden.
    hidden: bool,
    effects: effects::EffectOverlay,
    /// Windows has no permission prompt for either of these, so consent is a
    /// setting instead -- and both start off. `docs/windows.md`, the permission model.
    visual: bool,
    /// Whether the caret may be read. Reachable now that agent events exist --
    /// the core only asks for a caret while watching a window, and that watch
    /// starts with one.
    cursor_aware: bool,
    /// There for as long as the pet nods to music, and gone when that is off:
    /// then Windows is not asked.
    media: Option<media::MediaWatch>,
    capturer: capture::Capturer,
    /// The two loopback endpoints, and the channel their threads post to. This
    /// is what makes the pet notice anyone working -- without it the caret and
    /// the work seat are both unreachable. `docs/history/windows.md` W5b.
    ///
    /// Held, never read: dropping a `Receiver` stops its listener, so the field
    /// is what keeps the endpoints open for as long as the app runs.
    #[allow(dead_code)]
    receivers: Vec<Receiver>,
    agent_events: std::sync::mpsc::Receiver<roamling_core::CompanionEvent>,
    focus_activity: FocusActivity,
    work_apps: Vec<String>,
    /// Executable name (ASCII-lowercased) to FileDescription, restored from
    /// settings and extended when an executable first owns the foreground.
    work_app_labels: HashMap<String, String>,
    focus_sampled_at: f64,
    tokens: [(Agent, String); 2],
    /// Whether each agent's endpoint actually bound, for the menu's second
    /// status line. A port in use means another copy of Roamling has it.
    listening: [bool; 2],
    /// Whether to look for a new version on a timer. The check itself runs on
    /// its own thread and reports back through the channel.
    auto_update: bool,
    update_events: std::sync::mpsc::Receiver<update::Report>,
    update_sender: std::sync::mpsc::Sender<update::Report>,
    /// When the next automatic check is due, and whether one is in flight.
    update_at: f64,
    checking: bool,
    /// The version already swapped in and waiting for a restart.
    staged: Option<roamling_update::Version>,
    /// Events waiting for their moment, with the time each is due. Only the
    /// test reaction uses this -- it is two events three seconds apart, and a
    /// timer thread for that would need a second way into the runtime.
    deferred: Vec<(f64, roamling_core::CompanionEvent)>,
    /// When the last luminance readback happened, for the interval the core asks for.
    luminance_at: f64,
    is_look_pending: bool,
    playback_sampled_at: f64,
    settings: Settings,
    /// Last reported state, so the log says what changed rather than repeating.
    last_state: BehaviorState,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn main() -> Result<()> {
    // One pet per desktop. Without this an installed copy and one started by
    // hand both run: two Mochis, two tray icons, and only one of them able to
    // hold the agent ports -- and quitting from a tray menu leaves the other
    // one wandering, which is exactly how this was found.
    //
    // `Local\` scopes the name to the logon session, so two users signed in at
    // once still get a pet each.
    //
    // A copy started by an update first waits for the one it replaces, which
    // still holds the claim until it is gone.
    if std::env::args().any(|argument| argument == REMOVE_HOOKS_FLAG) {
        remove_hooks();
        return Ok(());
    }
    update::wait_for_previous_instance();
    if !claim_single_instance() {
        println!("another copy of Roamling is already running");
        return Ok(());
    }

    // Before any window exists, or the process is stuck with the wrong answer.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)? };

    let Some(built_in) = roamling_pet::built_in_mochi() else {
        eprintln!("the built-in mascot did not decode");
        return Ok(());
    };
    let displays = platform::displays();
    if displays.is_empty() {
        eprintln!("no displays; nothing to roam");
        return Ok(());
    }
    println!("{} display(s):", displays.len());
    for display in &displays {
        println!(
            "  {} {}x{} at ({},{})  scale {:.2}",
            display.name,
            display.frame.size.width,
            display.frame.size.height,
            display.frame.origin.x,
            display.frame.origin.y,
            display.scale
        );
    }

    let mut stored = Settings::load();
    // A colour chosen in an earlier run. Absent means the sheet as drawn.
    let palette = stored.palette();
    let work_apps = stored.work_apps();
    stored.clear_work_app_labels_except(&work_apps);
    let work_app_labels = stored.work_app_labels();
    let first = displays[0].visible_frame;
    let centre = WorldPoint::new(
        first.origin.x + first.size.width / 2.0,
        first.origin.y + first.size.height / 2.0,
    );
    // A remembered seat is only worth restoring if it is still on a screen.
    // Unplugging the monitor it was sleeping on should not strand it offscreen.
    let start = match (
        stored.bool(settings::HAS_POSITION, false),
        stored.number(settings::POSITION_X),
        stored.number(settings::POSITION_Y),
    ) {
        (true, Some(x), Some(y))
            if displays
                .iter()
                .any(|display| display.frame.contains(WorldPoint::new(x, y))) =>
        {
            WorldPoint::new(x, y)
        }
        _ => centre,
    };
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(1);

    // Whatever is on disk, and whichever of it was showing last. A package
    // that has gone away or stopped loading falls back to the built-in rather
    // than leaving the user with no pet.
    let catalog = package::discover(&package::default_roots());
    let wanted = stored.text(settings::PET_PACKAGE_PATH).map(PathBuf::from);
    let (mut asset, current_package) = match wanted {
        Some(path) if catalog.iter().any(|found| found.package == path) => {
            match package::load(&path) {
                Ok(loaded) => {
                    for warning in &loaded.warnings {
                        println!("   pet  {warning}");
                    }
                    println!("pet: {} from {}", loaded.asset.display_name, path.display());
                    (loaded.asset, Some(path))
                }
                Err(error) => {
                    println!("{}: {error}", path.display());
                    (built_in, None)
                }
            }
        }
        _ => (built_in, None),
    };
    println!("{} pet package(s) found", catalog.len());
    let ssal_source = if current_package.is_none()
        && stored.text(settings::BUILT_IN_PET).as_deref() == Some("ssal")
    {
        match package::built_in_ssal() {
            Ok(loaded) => {
                asset = loaded.asset;
                package::SsalPalette::built_in()
            }
            Err(error) => { eprintln!("built-in Ssal: {error}"); None }
        }
    } else {
        current_package.as_deref().and_then(package::SsalPalette::load)
    };
    if let Some(source) = &ssal_source {
        if source.apply(&mut asset, stored.ssal_palette()) {
            asset.display_name = ssal_name(stored.ssal_palette()).into();
            println!("palette: ssal restored from original sheets");
        }
    }

    let roaming = stored.bool(settings::ROAMING, true);
    let avoiding = stored.bool(settings::AVOID_POINTER, true);
    let interactive = stored.bool(settings::INTERACTIONS, true);
    let visual = stored.bool(settings::VISUAL_PLACEMENT, false);
    let cursor_aware = stored.bool(settings::CURSOR_AWARENESS, false);
    let media = stored
        .bool(settings::NOD_TO_MUSIC, true)
        .then(media::MediaWatch::start);
    let auto_update = stored.bool(settings::AUTO_UPDATE, true);
    // Clamped to the range the menu offers, so a hand-edited settings file
    // cannot produce a pet too small to see or too big to walk around. The
    // floor is the menu's smallest size: a tenth and a quarter were tried on a
    // desktop and looked wrong (R19), so half is as small as it goes.
    let scale = stored
        .number(settings::SCALE)
        .unwrap_or(1.0)
        .clamp(0.5, 2.0);

    let mut pet = PetRuntime::new(start, stored_tuning(&stored), seed);
    pet.set_displays(displays.clone());
    // World units, so this carries the user's size choice and nothing about
    // any display's DPI -- the same value macOS passes.
    pet.set_object_size(WorldSize::new(BASE_WIDTH * scale, BASE_HEIGHT * scale));
    pet.set_flags(roaming, avoiding, interactive);

    let resolver = AnimationResolver::new(asset.tracks.clone(), asset.behavior_mappings.clone());
    announce_gestures(&mut pet, &resolver);
    let player = PetAnimationPlayer::new(&resolver);

    // One token per agent, kept in settings under the same keys the macOS
    // runtime writes. It has to survive restarts: the hook command in the
    // user's own config carries a copy, so a fresh token every launch would
    // silently break every install.
    let mut tokens = Vec::new();
    for agent in [Agent::ClaudeCode, Agent::Codex] {
        let key = roamling_agent::token_key(agent);
        let token = match stored.text(key) {
            Some(existing) if existing.len() >= 24 => existing,
            _ => {
                let fresh = roamling_agent::make_token();
                stored.set(key, &fresh);
                fresh
            }
        };
        tokens.push((agent, token));
    }
    let tokens: [(Agent, String); 2] = [tokens[0].clone(), tokens[1].clone()];
    repair_hooks(&tokens);

    // Whatever a previous run swapped in. Deleted before anything else, and
    // before the check that might stage another one.
    update::clean_up();

    let (update_sender, update_events) = std::sync::mpsc::channel();
    let (agent_sender, agent_events) = std::sync::mpsc::channel();
    let started = Instant::now();
    let mut receivers = Vec::new();
    let mut listening = [false; 2];
    for (index, (agent, token)) in tokens.iter().enumerate() {
        // A port already in use means another copy of Roamling is running.
        // Losing one endpoint is not worth refusing to start over.
        match Receiver::start(*agent, token.clone(), started, agent_sender.clone()) {
            Ok(receiver) => {
                println!(
                    "listening for {} on 127.0.0.1:{}",
                    agent.display_name(),
                    agent.port()
                );
                receivers.push(receiver);
                listening[index] = true;
            }
            Err(error) => println!("{} endpoint unavailable: {error}", agent.display_name()),
        }
    }

    let hwnd = create_window()?;
    let effects = effects::EffectOverlay::new(hwnd)?;
    let tray_ok = tray::add(hwnd);
    APP.with(|slot| {
        *slot.borrow_mut() = Some(App {
            pet,
            asset,
            palette,
            resolver,
            player,
            displays,
            started,
            surface: None,
            drawn: None,
            drag_from: None,
            dragged: false,
            tick_ms: 0,
            scale,
            log: diagnostics::DiagnosticsLog::new(),
            roaming,
            avoiding,
            interactive,
            hidden: false,
            effects,
            visual,
            cursor_aware,
            media,
            catalog,
            current_package,
            ssal_source,
            capturer: capture::Capturer::default(),
            receivers,
            agent_events,
            focus_activity: FocusActivity::new(),
            work_apps,
            work_app_labels,
            focus_sampled_at: f64::NEG_INFINITY,
            tokens,
            listening,
            deferred: Vec::new(),
            auto_update,
            update_events,
            update_sender,
            // Not at zero: the first seconds after launch are the busiest, and
            // a network call there competes with getting the pet on screen.
            update_at: 30.0,
            checking: false,
            staged: None,
            luminance_at: f64::NEG_INFINITY,
            is_look_pending: false,
            playback_sampled_at: f64::NEG_INFINITY,
            settings: stored,
            last_state: BehaviorState::Idle,
        })
    });

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        // The pet must not make its own seat look busy once capture arrives.
        // That also makes it invisible to a screenshot, so there is a way out:
        // without it there is no way to check by eye what was actually drawn.
        if std::env::var_os("ROAMLING_ALLOW_CAPTURE").is_none() {
            let _ = SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE);
        }
        SetTimer(hwnd, 1, 16, None);

        // Everything is real by here: the tray icon, the layered window, the
        // decoded mascot, the strings the machine's language chose. A packaging
        // check can start the app and be told so, then have it leave.
        //
        // The macOS twin exists because v0.3.0 passed every check of the
        // bundle's *shape* and trapped on launch. Nothing about this shell can
        // fail that way -- one static exe, no resource lookup -- but "nobody
        // ever started it" is the same hole whatever digs it.
        if std::env::var("ROAMLING_SMOKE_TEST").as_deref() == Ok("1") {
            // The language the string table picked, and one string out of it.
            // A table that failed to parse still answers, with the key itself,
            // so printing the answer is what catches that.
            println!(
                "smoke.localization={} sample={}",
                strings::language(),
                strings::localized("menu.quit")
            );
            // Long enough for one timer tick to have drawn a frame, then out
            // through the ordinary quit path so the teardown below still runs.
            SetTimer(hwnd, SMOKE_TIMER, 400, None);
        }
    }
    // Applied here rather than while the asset is being built, so a remembered
    // colour goes down exactly the path a menu pick does.
    if palette != roamling_pet::built_in_mochi_palette()
        && roamling_pet::prepare_built_in_mochi_recolor()
    {
        APP.with(|slot| {
            if let Some(app) = slot.borrow_mut().as_mut() {
                if app.current_package.is_none() && app.ssal_source.is_none() {
                    if let Some(asset) = roamling_pet::built_in_mochi_recolored(palette) {
                        app.asset = asset;
                        app.drawn = None;
                    }
                }
            }
        });
    }
    println!("\ntray icon registered: {tray_ok}   (Windows 11 files new ones behind the chevron)");
    println!("roaming. right-click the tray icon for the menu.");

    #[cfg(debug_assertions)]
    if let Ok(index) = std::env::var("ROAMLING_EXPECT_SSAL_PRESET") {
        let index: usize = index.parse().expect("Ssal preset index");
        APP.with(|slot| {
            let slot = slot.borrow();
            let app = slot.as_ref().expect("initialized app");
            let palette = roamling_core::pet_image::ssal::PRESETS[index].1;
            let mut expected = package::built_in_ssal().expect("built-in Ssal").asset;
            assert!(package::SsalPalette::built_in().unwrap().apply(&mut expected, palette));
            assert!(app.current_package.is_none() && app.ssal_source.is_some());
            assert_eq!(app.settings.ssal_palette(), palette);
            assert!(app.asset.atlas.pixels == expected.atlas.pixels, "restarted Ssal standard pixels");
            assert!(app.asset.extension_atlas.as_ref().unwrap().pixels ==
                expected.extension_atlas.as_ref().unwrap().pixels, "restarted Ssal extension pixels");
            assert_eq!(format!("{:?}", app.asset.tracks), format!("{:?}", expected.tracks));
            assert_eq!(app.asset.display_name, ssal_name(palette));
            let menu = menu_state(app);
            assert!(menu.ssal_selected && !menu.built_in);
            assert_eq!(menu.ssal_palette, Some(index));
            println!("smoke.ssal_restart=PASS preset={index} pixels, tracks, name and menu");
        });
    }

    #[cfg(debug_assertions)]
    if let Ok(index) = std::env::var("ROAMLING_SELECT_SSAL_PRESET") {
        let index: usize = index.parse().expect("Ssal preset index");
        assert!(index < roamling_core::pet_image::ssal::PRESETS.len());
        let mut app = APP.with(|slot| slot.borrow_mut().take()).expect("initialized app");
        unsafe { perform(hwnd, tray::CMD_SSAL_PALETTE_BASE + index, &mut app, 0.0); }
        APP.with(|slot| *slot.borrow_mut() = Some(app));
    }

    #[cfg(debug_assertions)]
    if std::env::var("ROAMLING_SSAL_PALETTE_SMOKE").as_deref() == Ok("1") {
        let mut smoke_app = APP
            .with(|slot| slot.borrow_mut().take())
            .expect("app initialized");
        {
            let app = &mut smoke_app;
            adopt_ssal(app);
            apply_palette(app, roamling_core::pet_image::ssal::DEFAULT);
            let selected = app.current_package.clone();
            assert!(app.ssal_source.is_some());
            let bori = app.settings.palette();
            let original = app.asset.atlas.pixels.clone();
            let tracks = format!("{:?}", app.asset.tracks);
            unsafe {
                perform(hwnd, tray::CMD_SSAL_PALETTE_BASE + 1, app, 0.0);
            }
            let black = app.asset.atlas.pixels.clone();
            assert_ne!(original, black);
            assert_eq!(app.current_package, selected);
            assert_eq!(
                app.settings.ssal_palette(),
                roamling_core::pet_image::ssal::BLACK
            );
            assert_eq!(format!("{:?}", app.asset.tracks), tracks);
            unsafe {
                perform(hwnd, tray::CMD_SSAL_PALETTE_BASE, app, 0.0);
            }
            assert_eq!(app.asset.atlas.pixels, original);
            unsafe {
                perform(hwnd, tray::CMD_SSAL_PALETTE_BASE + 1, app, 0.0);
            }
            assert_eq!(app.asset.atlas.pixels, black);
            let custom_eye = roamling_core::Palette {
                eye: roamling_core::PaletteTargets::new(205.0, 15.0, 45.0, 80.0),
                ..roamling_core::pet_image::ssal::BLACK
            };
            let frame_before = app.player.current_frame_index();
            apply_palette(app, custom_eye);
            assert_ne!(app.asset.atlas.pixels, black);
            assert_eq!(app.player.current_frame_index(), frame_before);
            assert_eq!(app.current_package, selected);
            assert_eq!(app.settings.ssal_palette(), custom_eye);
            apply_palette(app, roamling_core::pet_image::ssal::BLACK);
            assert_eq!(app.asset.atlas.pixels, black);
            unsafe {
                perform(hwnd, tray::CMD_PET_BUILT_IN, app, 0.0);
            }
            assert!(app.current_package.is_none() && app.ssal_source.is_none());
            unsafe {
                perform(hwnd, tray::CMD_SSAL_PALETTE_BASE + 1, app, 0.0);
            }
            assert_eq!(app.asset.atlas.pixels, black);
            assert_eq!(app.settings.palette(), bori);
            for (index, (_, palette)) in roamling_core::pet_image::ssal::PRESETS.iter().enumerate() {
                let frame = app.player.current_frame_index();
                unsafe { perform(hwnd, tray::CMD_SSAL_PALETTE_BASE + index, app, 0.0); }
                assert_eq!(app.settings.ssal_palette(), *palette);
                assert_eq!(app.player.current_frame_index(), frame);
                assert_eq!(format!("{:?}", app.asset.tracks), tracks);
                assert!(app.current_package.is_none());
            }
            unsafe { perform(hwnd, tray::CMD_PALETTE_BASE + 1, app, 0.0); }
            assert!(app.ssal_source.is_none());
            unsafe { perform(hwnd, tray::CMD_SSAL_PALETTE_BASE, app, 0.0); }
            assert!(app.ssal_source.is_some());
            assert_eq!(app.settings.text(settings::BUILT_IN_PET).as_deref(), Some("ssal"));
            println!("smoke.ssal_palette=PASS nine built-in colours, frame/timing preserved, Bori switch, independent saved colours");
        }
        APP.with(|slot| *slot.borrow_mut() = Some(smoke_app));
    }

    if std::env::var("ROAMLING_SMOKE_TEST").as_deref() != Ok("1") {
        let seen = APP.with(|slot| slot.borrow().as_ref().map_or(0, |app| guide_seen(&app.settings)));
        usage_guide::show(seen, false);
    }

    let mut message = MSG::default();
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).as_bool() {
            if usage_guide::handle_message(&message) { continue; }
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    // Teardown, in an order this file chooses rather than whatever order a
    // thread-local destructor would run in at process exit.
    //
    // The GPU objects go first and explicitly. Two copies were once found still
    // alive minutes after being told to quit, both of them with a live desktop
    // duplication -- and a window that outlives its process is a pet that will
    // not go away. Whether releasing DXGI from the exit path is what wedged
    // them was never pinned down, which is the reason for the `exit` below
    // rather than an excuse for skipping this.
    if let Some(mut app) = APP.with(|slot| slot.borrow_mut().take()) {
        remember_guide(&mut app.settings);
        // A version still waiting for a quiet moment goes in on the way out,
        // and the next launch is the new one.
        if let Some(version) = app.staged.take() {
            match update::install() {
                Ok(()) => println!("update {version} put in place at quit"),
                Err(error) => println!("update {version} could not be put in place: {error}"),
            }
        }
        app.capturer.release();
        drop(app);
    }
    // And then leave, deterministically. A Win32 program that has closed its
    // window is finished, and there is no answer a driver can give during
    // teardown that should be able to keep the process -- and the pet -- on
    // screen. Nothing after this point needs to run.
    std::process::exit(0);
}

/// The pet's side is the core's to judge. The menu and the panels are this
/// side's: restarting would close them under the user's hand.
fn is_quiet_for_restart(app: &App, now: f64) -> bool {
    app.pet.is_quiet_for_restart(now)
        && !tray::is_menu_open()
        && !usage_guide::is_visible()
        && !tuning::is_visible()
}

/// Swaps the staged version in and starts it, then closes the window the way
/// Quit does. Both platforms keep these two together -- `update.rs` says why.
/// True when the window is on its way out.
fn restart_into_update(hwnd: HWND, app: &mut App) -> bool {
    let Some(version) = app.staged.take() else {
        return false;
    };
    if let Err(error) = update::install() {
        println!("update {version} could not be put in place: {error}");
        return false;
    }
    // Where the pet stands now, so the new copy comes back there.
    remember(&mut app.settings, app.pet.resting_place());
    if let Err(error) = update::relaunch() {
        // In place, and nothing started it. A pet that stays beats one that
        // vanishes; the next launch is the new version.
        println!("update {version} is in place but did not start: {error}");
        return false;
    }
    println!("restarting into {version}");
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
    true
}

/// Whether this process is the first one.
fn claim_single_instance() -> bool {
    let name = w!(r"Local\Roamling.SingleInstance");
    unsafe {
        match CreateMutexW(None, true, name) {
            Ok(handle) => {
                if GetLastError() == ERROR_ALREADY_EXISTS {
                    let _ = CloseHandle(handle);
                    false
                } else {
                    // The handle is deliberately not closed. `HANDLE` is a
                    // plain value with no destructor, so simply dropping it
                    // here leaves the mutex held -- which is the lifetime
                    // wanted, and the kernel releases it when the process ends.
                    true
                }
            }
            // Something is wrong with the kernel object, not with us. Running
            // is a better answer than refusing to start.
            Err(_) => true,
        }
    }
}

fn create_window() -> Result<HWND> {
    let instance = unsafe { GetModuleHandleW(None)? };
    let class = w!("RoamlingOverlay");
    let mut wc = WNDCLASSW {
        lpfnWndProc: Some(wndproc),
        hInstance: instance.into(),
        lpszClassName: class,
        ..Default::default()
    };
    // Without this the cursor turns into the busy pointer whenever the window
    // owns the click -- the pet looks like it has hung. Found by eye in W0.
    wc.hCursor = unsafe { LoadCursorW(None, IDC_ARROW)? };
    if unsafe { RegisterClassW(&wc) } == 0 {
        eprintln!("RegisterClassW failed");
    }

    // TRANSPARENT starts on: the pet is scenery until the runtime says it can
    // be grabbed. TOOLWINDOW keeps it off the taskbar, NOACTIVATE keeps it from
    // stealing focus from whatever the user is typing into.
    let ex =
        WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
    // No title, on purpose. A titled window is offered in every "share a window"
    // list, and this one gives no picture: it is kept out of captures. Whoever
    // builds the list waits five seconds for it, as Gemini does.
    unsafe {
        CreateWindowExW(
            ex,
            class,
            None,
            WS_POPUP,
            0,
            0,
            BASE_WIDTH as i32,
            BASE_HEIGHT as i32,
            None,
            None,
            instance,
            None,
        )
    }
}

/// One turn of the loop: read the machine, step the core, show the answer.
fn tick(hwnd: HWND, app: &mut App) {
    let now = app.started.elapsed().as_secs_f64();

    // State sources are sampled before event-shaped agent input. Keyboard
    // polling happens even when the foreground app is not watched, so low bits
    // from earlier typing cannot surface as a false first key after arrival.
    if now - app.focus_sampled_at >= FOCUS_SAMPLE_INTERVAL {
        app.focus_sampled_at = now;
        let frontmost = focus::foreground_application(&mut app.work_app_labels);
        if let Some(exe) = frontmost.as_deref() {
            let cache_key = focus::cache_key(exe);
            if let Some(label) = app.work_app_labels.get(&cache_key) {
                persist_work_app_label(&mut app.settings, &app.work_apps, exe, label);
            }
        }
        let keyboard_idle = platform::keyboard_idle_duration();
        let watched = frontmost
            .as_deref()
            .is_some_and(|foreground| is_work_app(&app.work_apps, foreground));
        let hint = if watched {
            focus::activity_location_hint()
        } else {
            None
        };
        let declarations =
            app.focus_activity
                .observe(frontmost.as_deref(), watched, keyboard_idle, now);
        let mut luminance_requests = Vec::new();
        for mut declaration in declarations {
            if declaration.focused {
                declaration.hint = hint.clone();
            }
            luminance_requests.extend(app.pet.declare_state(declaration, now));
        }
        refresh_luminance(app, &luminance_requests, now);
    }

    if now - app.playback_sampled_at >= PLAYBACK_SAMPLE_INTERVAL {
        app.playback_sampled_at = now;
        let keeps_display_on = platform::keeps_display_on();
        if app.visual {
            note_playback(app, keeps_display_on);
        }
        // Playing with nobody's eyes on it is what listening looks like from
        // here: a tab behind another, or a player with no picture.
        let is_playing = app.media.as_ref().is_some_and(media::MediaWatch::is_playing);
        app.pet.note_media(is_playing, keeps_display_on);
    }

    // Whatever the endpoints took while the loop was elsewhere. Draining here
    // rather than on the listener thread keeps the runtime single-threaded.
    let mut pending: Vec<_> = app.agent_events.try_iter().collect();
    // Anything the test reaction left for later, once its moment has come.
    let mut still_waiting = Vec::new();
    for (due, event) in std::mem::take(&mut app.deferred) {
        if due <= now {
            pending.push(event);
        } else {
            still_waiting.push((due, event));
        }
    }
    app.deferred = still_waiting;
    for mut event in pending {
        // Where the work probably is, for an event that did not say. The query
        // costs a round trip, so the core decides when it is worth making --
        // the same rule, in the same place, as `handleActivityEvent`.
        if event.location_hint.is_none() && roamling_core::wants_window_hint(event.kind) {
            event.location_hint = focus::activity_location_hint();
        }
        println!("{:7.1}s  agent {:?} {:?}", now, event.kind, event.source_id);
        app.pet.handle_activity_event(event, now);
    }

    // The core decides whether the caret is worth a synchronous round trip;
    // the shell decides whether the user allowed one at all.
    // A finished update check, and the next one if it is due. Both are cheap
    // when there is nothing to do, which is almost always.
    for report in app.update_events.try_iter().collect::<Vec<_>>() {
        app.checking = false;
        match report.outcome {
            update::Outcome::UpToDate => {
                println!(
                    "update check: already on {}",
                    roamling_update::Version::current()
                );
                if report.asked {
                    shell::report(
                        hwnd,
                        localized("result.update.upToDate"),
                        &strings::localized_format(
                            "result.update.upToDate.detail",
                            &[&roamling_update::Version::current().to_string()],
                        ),
                    );
                }
            }
            update::Outcome::Staged(version) => {
                // No alert: the pet blinking back as the new version is the
                // news. Someone who asked does not wait for a quiet moment.
                app.staged = Some(version);
                println!("update {version} staged");
                if report.asked && restart_into_update(hwnd, app) {
                    return;
                }
            }
            update::Outcome::Failed(error) => {
                println!("update check failed: {error}");
                if report.asked {
                    shell::warn(hwnd, localized("error.update.failed"), &error);
                }
            }
        }
    }
    if app.staged.is_some() && is_quiet_for_restart(app, now) && restart_into_update(hwnd, app) {
        return;
    }
    // One already staged is not fetched again.
    if app.auto_update && !app.checking && app.staged.is_none() && now >= app.update_at {
        app.update_at = now + update::INTERVAL;
        app.checking = true;
        update::check(app.update_sender.clone(), false);
    }

    // Anything the tuning panel changed. It runs in this thread's message
    // loop but never reaches into the runtime -- see `tuning.rs`.
    remember_guide(&mut app.settings);
    if let Some(tuning) = tuning::take_pending() {
        app.pet.apply_tuning(tuning, now);
        remember_tuning(&mut app.settings, tuning);
    }

    let wants_focus = app.pet.begin_tick(now) && app.cursor_aware;
    let queried = if wants_focus { focus::focus() } else { None };

    let pointer = platform::pointer();
    let position = app.pet.position();
    let scale = render_scale(app, position);
    // World units, matching the size the core was given -- the pointer and the
    // position are both world, so the half-extents must be too.
    let half_width = BASE_WIDTH * app.scale / 2.0;
    let half_height = BASE_HEIGHT * app.scale / 2.0;

    let output = app.pet.finish_tick(&TickInput {
        now,
        pointer,
        primary_button_down: platform::primary_button_down(),
        user_idle_duration: platform::user_idle_duration(),
        // Neither provider exists yet; the core stays on the MVP 3 path.
        capture_authorized: app.visual,
        focus_authorized: app.cursor_aware,
        did_query_focus: wants_focus,
        queried_focus: queried,
        // Only the shell knows how big the pet is once the panel has scaled it.
        pointer_is_over_pet: (pointer.x - position.x).abs() <= half_width
            && (pointer.y - position.y).abs() <= half_height,
        affection_held: platform::affection_held(),
    });

    if output.state != app.last_state {
        println!(
            "{:7.1}s  {:?} -> {:?}   {:?}   at ({:.0}, {:.0})",
            now,
            app.last_state,
            output.state,
            output.capability,
            output.position.x,
            output.position.y
        );
        app.last_state = output.state;
    }
    // The core clears these every tick and keeps nothing; whoever wants a
    // history keeps one. Only transitions survive -- see `diagnostics.rs`.
    for (category, message) in &output.diagnostics {
        app.log.record(category, message, now);
    }

    // The time since the last tick was spent on the picture that was up, so it
    // is spent before the new one goes on. The other way round every new track
    // began a tick in: a pet woken off its slow sleeping tick lost half of the
    // cell it opens its eyes in.
    app.player
        .update(output.delta_time * output.locomotion_rate);
    app.player.set_capability(&app.resolver, output.capability);
    // A sheet with fewer than eleven rows has no directional look row, and
    // mochi-v3 has nine -- its `gaze` track does the watching instead.
    let look = output
        .look_direction_degrees
        .and_then(|degrees| look_frame_index(degrees, app.asset.columns, app.asset.rows))
        .or_else(|| peeking_frame(&app.resolver, output.peeking_from?));
    app.player.set_look_frame(look);

    refresh_luminance(app, &output.luminance_requests, now);

    if output.persist_position {
        remember(&mut app.settings, output.position);
    }

    set_click_through(hwnd, !output.interaction_enabled);
    draw(hwnd, app, output.position, scale);

    // Let the tick fall back when the pet is resting. This is most of what the
    // app costs when nothing is happening -- see docs/battery.md.
    // A look that has begun is finished first: what is moving shows only in
    // short moments, and a resting pet's ticks are half a second apart.
    let mut wanted = (app.pet.preferred_tick_interval(now) * 1000.0).round() as u32;
    if app.is_look_pending {
        wanted = wanted.min(LOOKING_TICK_MS);
    }
    if wanted != app.tick_ms && wanted > 0 {
        app.tick_ms = wanted;
        unsafe { SetTimer(hwnd, 1, wanted, None) };
    }
}

/// Tells the core what can be told without looking at the screen.
fn note_playback(app: &mut App, is_playing: bool) {
    let position = app.pet.position();
    let is_full_screen = (is_playing || app.pet.is_away())
        && app
            .displays
            .iter()
            .min_by(|a, b| a.frame.distance(position).total_cmp(&b.frame.distance(position)))
            .is_some_and(platform::has_full_screen_window);
    app.pet.note_playback(is_playing, is_full_screen);
}

/// Service whatever the core asked to look at, if the user allowed it and the
/// interval it named has passed. The core sets that interval by situation --
/// three seconds while watching a window, six while wandering -- because on
/// macOS one capture costs 62 ms and the period is the latency. See
/// `docs/battery.md`: this is the most expensive thing the app does.
fn refresh_luminance(app: &mut App, requests: &[roamling_core::LuminanceRequest], now: f64) {
    app.is_look_pending = false;
    if !app.visual || !capture::screen_is_readable() {
        return;
    }
    let Some(request) = requests.first() else {
        return;
    };
    if now - app.luminance_at < request.interval {
        return;
    }
    let centre = request.region.center();
    let display = app
        .displays
        .iter()
        .find(|display| display.frame.contains(centre))
        .or_else(|| app.displays.first());
    let Some(display) = display.cloned() else {
        return;
    };
    let capture = app.capturer.luminance(&display);
    // The interval counts from a look, not from having asked for one.
    app.is_look_pending = capture.pending;
    if capture.pending {
        return;
    }
    app.luminance_at = now;
    // The cost that decides the interval, and the thing docs/battery.md calls
    // the dominant term. macOS pays 62 ms for the same answer.
    println!(
        "   capture  read {:.1} ms + shrink {:.1} ms  -> {}",
        capture.read_ms,
        capture.shrink_ms,
        if capture.unchanged {
            "unchanged".to_string()
        } else {
            capture.field.as_ref().map_or("nothing".to_string(), |f| {
                // 0.02 is the scorer's "fully busy" reference. Anything well
                // under it is a field too flat for the seat picker to tell
                // text from bare desktop.
                let min = f.samples.iter().cloned().fold(f64::INFINITY, f64::min);
                let max = f.samples.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
                let mean = f.samples.iter().sum::<f64>() / f.samples.len() as f64;
                format!(
                    "{}x{}  gradient {:.4}  min {:.3} max {:.3} mean {:.3}",
                    f.columns,
                    f.rows,
                    capture::mean_gradient(f),
                    min,
                    max,
                    mean
                )
            })
        }
    );
    // An unchanged screen still has the luminance it had, so the previous
    // field stays. Replacing it with `None` would throw away a good answer --
    // and a duplication error took that path too, so a moment's trouble with
    // the GPU used to cost the pet everything it knew about the screen.
    if let Some(field) = capture.field {
        app.pet.see_screen(field, &capture.motion, now);
    }
}

/// Swap the pet showing on screen.
///
/// Everything derived from the sheet has to go with it: the resolver reads the
/// tracks, the player holds a position inside one of them, and the surface is
/// sized for the old cell. Keeping any of them would draw the new sheet through
/// the old sheet's idea of where its frames are.
fn adopt(app: &mut App, mut asset: PetAsset, package: Option<PathBuf>) {
    app.ssal_source = package.as_deref().and_then(package::SsalPalette::load);
    if let Some(source) = &app.ssal_source {
        source.apply(&mut asset, app.settings.ssal_palette());
        asset.display_name = ssal_name(app.settings.ssal_palette()).into();
    }
    println!("pet: {}", asset.display_name);
    app.pet.clear_click_reaction(true);
    app.effects.hide();
    app.resolver = AnimationResolver::new(asset.tracks.clone(), asset.behavior_mappings.clone());
    announce_gestures(&mut app.pet, &app.resolver);
    app.player = PetAnimationPlayer::new(&app.resolver);
    app.asset = asset;
    app.surface = None;
    app.drawn = None;
    app.current_package = package.clone();
    if package.is_none() {
        app.settings.set(settings::BUILT_IN_PET, "mochi");
    }
    match package {
        Some(path) => app
            .settings
            .set(settings::PET_PACKAGE_PATH, &path.to_string_lossy()),
        // Empty rather than absent, so the choice of the built-in survives a
        // restart instead of falling back to whatever was selected before.
        None => app.settings.set(settings::PET_PACKAGE_PATH, ""),
    }
}

/// Brings a hook an earlier version installed up to what this one writes, so a
/// fix to it arrives with the update instead of waiting behind a menu item. An
/// agent the user never opted into keeps an untouched config.
/// `AgentIntegration.repairIfNeeded` on the macOS side.
fn repair_hooks(tokens: &[(Agent, String)]) {
    for (agent, token) in tokens {
        if installer::status(*agent, token) == installer::Status::NeedsRepair {
            match installer::install(*agent, token) {
                Ok(()) => println!("{} hook brought up to date", agent.display_name()),
                Err(error) => println!("{} hook not repaired: {error}", agent.display_name()),
            }
        }
    }
}

/// The program is being uninstalled. Hooks left behind would call a port nobody
/// answers on every tool use, with nothing left on the machine to remove them.
fn remove_hooks() {
    for agent in [Agent::ClaudeCode, Agent::Codex] {
        if let Err(error) = installer::remove(agent) {
            println!("{} hook not removed: {error}", agent.display_name());
        }
    }
}

/// Crossing onto a monitor with another scale sends the pet's window
/// `WM_DPICHANGED` with the desktop exactly as it was. Handling that as a
/// display change ended the stroll at the seam.
fn desktop_changed(known: &[DisplaySnapshot], fresh: &[DisplaySnapshot]) -> bool {
    known != fresh
}

/// How long a click holds before the pet lands: the grab once, capped because a
/// pet held for a whole second reads as stuck, then one scramble.
/// `RoamlingRuntime.caughtTransitionDuration` and `draggedCycleDuration`.
fn hold_durations(resolver: &AnimationResolver) -> (f64, f64) {
    let caught = resolver
        .resolve(roamling_core::PetCapability::Caught)
        .filter(|track| !track.loops)
        .map_or(0.0, |track| track.duration().min(0.8));
    let dragged = resolver
        .resolve(roamling_core::PetCapability::Dragged)
        .map_or(0.4, |track| track.duration().clamp(0.3, 0.8));
    (caught, dragged)
}

/// How long the grab, the cheer and the wave last depends on what this pet drew
/// for them.
fn announce_gestures(pet: &mut PetRuntime, resolver: &AnimationResolver) {
    let (caught, dragged) = hold_durations(resolver);
    pet.set_animation_durations(caught, dragged);
    if let Some(track) = resolver.resolve(roamling_core::PetCapability::Celebrate) {
        pet.set_celebrate_track(&track.name, track.duration());
    }
    if let Some(track) = resolver.resolve(roamling_core::PetCapability::Greet) {
        pet.set_greet_track(&track.name, track.duration());
    }
}

fn adopt_ssal(app: &mut App) {
    let (Ok(mut loaded), Some(source)) =
        (package::built_in_ssal(), package::SsalPalette::built_in())
    else { return };
    if !source.apply(&mut loaded.asset, app.settings.ssal_palette()) { return; }
    loaded.asset.display_name = ssal_name(app.settings.ssal_palette()).into();
    adopt(app, loaded.asset, None);
    app.ssal_source = Some(source);
    app.settings.set(settings::BUILT_IN_PET, "ssal");
}

/// "Test Reaction": a turn starting, then finishing three seconds later.
///
/// Ported from `RoamlingRuntime.testAgentReaction`, including the pause -- the
/// point is to show the whole arc, and an achievement on its own looks like a
/// twitch. macOS schedules the second half on the main queue; here it goes in
/// `deferred` and the tick picks it up, which keeps the runtime single-threaded.
fn test_reaction(app: &mut App, agent: Agent, now: f64) {
    use roamling_core::{CompanionEvent, CompanionEventKind, UserContext};

    let source = format!("{}:test", agent.id());
    let make = |kind, at: f64| {
        let mut event = CompanionEvent::new(
            format!("{source}:{kind:?}:{at}"),
            source.clone(),
            at,
            kind,
            0.55,
            None,
        );
        event.context = Some(UserContext::Working);
        event
    };
    let mut started = make(CompanionEventKind::ActivityStarted, now);
    started.location_hint = focus::activity_location_hint();
    let finished = make(CompanionEventKind::Achievement, now + 3.0);
    println!("{:7.1}s  test reaction for {}", now, agent.display_name());
    app.pet.handle_activity_event(started, now);
    app.deferred.push((now + 3.0, finished));
}

/// How big to draw: the display's own scale, times the user's choice.
///
/// The display half is what keeps the pet the same physical size across a
/// mixed-DPI seam; the user half is the Size menu.
fn render_scale(app: &App, position: WorldPoint) -> f64 {
    scale_under(&app.displays, position) * app.scale
}

/// The scale of whichever display the pet is standing on, so it stays the same
/// physical size as it crosses a mixed-DPI seam. Off the screen it is still the
/// size it was on the display it just left.
fn scale_under(displays: &[DisplaySnapshot], position: WorldPoint) -> f64 {
    let away = |display: &DisplaySnapshot| display.frame.distance(position);
    displays
        .iter()
        .min_by(|a, b| away(a).total_cmp(&away(b)))
        .map_or(1.0, |display| display.scale)
}

/// Standing still, turned to the screen from the edge it is looking in at: the
/// last frame of the walk away from there.
fn peeking_frame(resolver: &AnimationResolver, side: ScreenSide) -> Option<usize> {
    let facing = match side {
        ScreenSide::Left => PetCapability::MoveRight,
        ScreenSide::Right => PetCapability::MoveLeft,
    };
    resolver.resolve(facing)?.frames.last().map(|frame| frame.index)
}

fn draw(hwnd: HWND, app: &mut App, position: WorldPoint, scale: f64) {
    let width = (BASE_WIDTH * scale).round() as i32;
    let height = (BASE_HEIGHT * scale).round() as i32;
    let resize = app
        .surface
        .as_ref()
        .map_or(true, |s| s.width != width || s.height != height);
    if resize {
        app.surface = Surface::new(width, height);
        app.drawn = None;
        // The footprint changed, so where the pet may stand changed with it.
        // In world units: `scale` here is physical pixels, which is right for
        // the surface and wrong for the core.
        app.pet.set_scale(WorldSize::new(
            BASE_WIDTH * app.scale,
            BASE_HEIGHT * app.scale,
        ));
    }

    let frame = app.player.current_frame_index();
    let Some(surface) = app.surface.as_mut() else {
        return;
    };
    // Only touch pixels when the frame actually changed. Most ticks do not
    // change one -- the walk cycle advances every eighth of a second.
    if app.drawn != Some((frame, scale)) {
        if let Some(rect) = app.asset.frame_rect(frame) {
            if let Some(sheet) = app.asset.sheet(rect.sheet) {
                surface.draw_frame(sheet, rect, app.scale < 1.0);
                app.drawn = Some((frame, scale));
            }
        }
    }

    // The runtime reports a centre in world units; the window wants a top-left
    // corner in physical pixels.
    let world_scale = platform::world_scale();
    let corner = POINT {
        x: (position.x * world_scale - width as f64 / 2.0).round() as i32,
        y: (position.y * world_scale - height as f64 / 2.0).round() as i32,
    };
    surface.present(hwnd, corner);
    if app.hidden {
        app.effects.hide();
    } else {
        app.effects.draw(&app.pet.effect_frames(),
            (position.x * world_scale, position.y * world_scale), (width, height));
    }
}

fn set_click_through(hwnd: HWND, through: bool) {
    unsafe {
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        let want = if through {
            ex | WS_EX_TRANSPARENT.0
        } else {
            ex & !WS_EX_TRANSPARENT.0
        };
        if want != ex {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, want as isize);
        }
    }
}

/// Every interaction ends the same way: the runtime answers, and if it says the
/// picture changed, it goes up.
fn apply(hwnd: HWND, app: &mut App, output: InteractionOutput) {
    if output.persist_position {
        remember(&mut app.settings, output.position);
    }
    if let Some(enabled) = output.set_interaction_enabled {
        set_click_through(hwnd, !enabled);
    }
    if output.render {
        app.player.set_capability(&app.resolver, output.capability);
        let scale = render_scale(app, output.position);
        draw(hwnd, app, output.position, scale);
    }
}
fn make_work_app_items(
    mut names: Vec<String>,
    configured: &[String],
    labels: &HashMap<String, String>,
) -> Vec<(String, String, bool)> {
    for selected_exe in configured {
        if !names
            .iter()
            .any(|name| name.eq_ignore_ascii_case(selected_exe))
        {
            names.push(selected_exe.clone());
        }
    }
    names
        .into_iter()
        .map(|exe| {
            let selected = is_work_app(configured, &exe);
            let label = focus::application_label(labels, &exe).to_owned();
            (label, exe, selected)
        })
        .collect()
}

fn work_app_items(app: &App) -> Vec<(String, String, bool)> {
    make_work_app_items(
        app.focus_activity.recent_apps(),
        &app.work_apps,
        &app.work_app_labels,
    )
}

fn ssal_name(palette: roamling_core::Palette) -> &'static str {
    localized(
        roamling_core::pet_image::ssal::PRESETS
            .iter()
            .find(|(_, value)| *value == palette)
            .map_or("pet.name.ssal", |(key, _)| key),
    )
}

/// Wear a colour and remember it independently for the selected pet.
/// Clearing the original lets future authored defaults reach this machine.
fn apply_palette(app: &mut App, palette: roamling_core::Palette) {
    if let Some(source) = &app.ssal_source {
        if source.apply(&mut app.asset, palette) {
            app.asset.display_name = ssal_name(palette).into();
            app.settings.set_ssal_palette(palette);
            app.drawn = None;
            println!("palette: ssal changed live");
        }
        return;
    }
    app.palette = palette;
    app.settings.set_palette(palette);
    // Picking a colour under Mochi also selects Mochi. Adopt the built-in
    // before the next restart can bring back the previously selected package.
    if let Some(asset) = roamling_pet::built_in_mochi_recolored(palette) {
        if app.current_package.is_some() || app.ssal_source.is_some() {
            adopt(app, asset, None);
        } else {
            app.pet.clear_click_reaction(false);
            app.effects.hide();
            app.asset = asset;
            app.drawn = None;
        }
    }
}

/// What the tray menu should show, read off the app.
fn menu_state(app: &App) -> tray::MenuState {
    let coverage = app.resolver.coverage();
    let names = |set: &[roamling_core::PetCapability]| {
        let mut names: Vec<String> = set
            .iter()
            .map(|c| roamling_core::capability_name(*c).to_string())
            .collect();
        names.sort();
        names
    };
    let state = tray::MenuState {
        pet_name: app.asset.display_name.clone(),
        covered: coverage.covered(),
        total: coverage.total(),
        substituted: names(&coverage.substituted),
        placeholder: names(&coverage.placeholder),
        scale: app.scale,
        palette: roamling_pet::built_in_mochi_presets()
            .iter()
            .position(|(_, preset)| *preset == app.palette),
        ssal_package: app
            .catalog
            .iter()
            .position(|found| found.id == "ssal-white"),
        ssal_palette: roamling_core::pet_image::ssal::PRESETS
            .iter()
            .position(|(_, value)| *value == app.settings.ssal_palette()),
        ssal_selected: app.ssal_source.is_some(),
        pets: app
            .catalog
            .iter()
            .map(|found| {
                (
                    found.display_name.clone(),
                    app.current_package.as_deref() == Some(found.package.as_path()),
                )
            })
            .collect(),
        built_in: app.current_package.is_none() && app.ssal_source.is_none(),
        auto_update: app.auto_update,
        launch_at_login: autostart::is_enabled(),
        staged: app.staged.map(|version| version.to_string()),
        checking: app.checking,
        roaming: app.roaming,
        avoiding: app.avoiding,
        interactive: app.interactive,
        hidden: app.hidden,
        work_apps: work_app_items(app),
        visual: app.visual,
        cursor_aware: app.cursor_aware,
        nods_to_music: app.media.is_some(),
        agents: [
            (
                app.tokens[0].0,
                installer::status(app.tokens[0].0, &app.tokens[0].1),
                app.listening[0],
            ),
            (
                app.tokens[1].0,
                installer::status(app.tokens[1].0, &app.tokens[1].1),
                app.listening[1],
            ),
        ],
    };
    state
}

/// Carry out whatever was picked from the tray menu.
unsafe fn perform(hwnd: HWND, chosen: usize, app: &mut App, now: f64) {
    match chosen {
        tray::CMD_HIDE => {
            app.hidden = !app.hidden;
            app.pet.set_hidden(app.hidden);
            if app.hidden { app.effects.hide(); }
            let _ = ShowWindow(
                hwnd,
                if app.hidden {
                    SW_HIDE
                } else {
                    SW_SHOWNOACTIVATE
                },
            );
        }
        tray::CMD_ROAMING => {
            app.roaming = !app.roaming;
            app.pet.set_roaming_enabled(app.roaming, now);
            app.settings.set(settings::ROAMING, app.roaming);
        }
        tray::CMD_AVOID_POINTER => {
            app.avoiding = !app.avoiding;
            app.pet.set_pointer_avoidance_enabled(app.avoiding);
            app.settings.set(settings::AVOID_POINTER, app.avoiding);
        }
        tray::CMD_INTERACTIONS => {
            app.interactive = !app.interactive;
            app.pet.set_interactions_enabled(app.interactive);
            app.settings.set(settings::INTERACTIONS, app.interactive);
        }
        tray::CMD_VISUAL => {
            app.visual = !app.visual;
            app.settings.set(settings::VISUAL_PLACEMENT, app.visual);
            if !app.visual {
                // Drop what was captured, and the GPU resource
                // that reads it, the moment consent ends.
                app.capturer.release();
                app.pet.set_luminance(None);
                app.pet.note_playback(false, false);
            }
        }
        tray::CMD_CURSOR_AWARE => {
            app.cursor_aware = !app.cursor_aware;
            app.settings
                .set(settings::CURSOR_AWARENESS, app.cursor_aware);
        }
        tray::CMD_NOD_TO_MUSIC => {
            app.media = match app.media.take() {
                Some(_) => None,
                None => Some(media::MediaWatch::start()),
            };
            app.settings.set(settings::NOD_TO_MUSIC, app.media.is_some());
        }
        picked
            if (tray::CMD_SSAL_PALETTE_BASE
                ..tray::CMD_SSAL_PALETTE_BASE + roamling_core::pet_image::ssal::PRESETS.len())
                .contains(&picked) =>
        {
            if app.ssal_source.is_none() || app.current_package.is_some() {
                adopt_ssal(app);
            }
            if app.ssal_source.is_none() {
                return;
            }
            apply_palette(
                app,
                roamling_core::pet_image::ssal::PRESETS[picked - tray::CMD_SSAL_PALETTE_BASE].1,
            );
        }
        // The colour presets, in the order the menu shows them.
        picked
            if (tray::CMD_PALETTE_BASE
                ..tray::CMD_PALETTE_BASE + roamling_pet::built_in_mochi_presets().len())
                .contains(&picked) =>
        {
            let index = picked - tray::CMD_PALETTE_BASE;
            if let Some((_, chosen)) = roamling_pet::built_in_mochi_presets().get(index) {
                if roamling_pet::prepare_built_in_mochi_recolor() {
                    if app.current_package.is_some() || app.ssal_source.is_some() {
                        if let Some(asset) = roamling_pet::built_in_mochi() {
                            adopt(app, asset, None);
                        }
                    }
                    apply_palette(app, *chosen);
                }
            }
        }
        tray::CMD_TUNING => tuning::show(app.pet.tuning()),
        tray::CMD_UPDATE_CHECK => {
            if !app.checking {
                app.checking = true;
                app.update_at = now + update::INTERVAL;
                update::check(app.update_sender.clone(), true);
            }
        }
        tray::CMD_UPDATE_AUTO => {
            app.auto_update = !app.auto_update;
            app.settings.set(settings::AUTO_UPDATE, app.auto_update);
            // Turning it back on should not wait a day to matter.
            if app.auto_update {
                app.update_at = now;
            }
        }
        tray::CMD_LAUNCH_AT_LOGIN => {
            // The registry is the record, so read it again rather than trust a
            // field: the installer or the user may have changed it since.
            if let Err(error) = autostart::set(!autostart::is_enabled()) {
                eprintln!("start at login: {error}");
            }
        }
        tray::CMD_RELOAD_PETS => {
            app.catalog = package::discover(&package::default_roots());
            println!("{} pet package(s) found", app.catalog.len());
        }
        tray::CMD_PET_BUILT_IN => {
            let asset = if roamling_pet::prepare_built_in_mochi_recolor() {
                roamling_pet::built_in_mochi_recolored(app.palette)
            } else {
                roamling_pet::built_in_mochi()
            };
            if let Some(asset) = asset {
                adopt(app, asset, None);
            }
        }
        // The pet list, in the order the catalogue reports.
        picked if picked >= tray::CMD_PET_BASE => {
            let index = picked - tray::CMD_PET_BASE;
            if let Some(found) = app.catalog.get(index) {
                let path = found.package.clone();
                match package::load(&path) {
                    Ok(loaded) => {
                        for warning in &loaded.warnings {
                            println!("   pet  {warning}");
                        }
                        adopt(app, loaded.asset, Some(path));
                    }
                    Err(error) => shell::warn(hwnd, localized("error.pet.load"), &error),
                }
            }
        }
        picked
            if (tray::CMD_WORK_APP_BASE..tray::CMD_WORK_APP_BASE + work_app_items(app).len())
                .contains(&picked) =>
        {
            let index = picked - tray::CMD_WORK_APP_BASE;
            if let Some((_, chosen, _)) = work_app_items(app).get(index).cloned() {
                if let Some(selected) = app
                    .work_apps
                    .iter()
                    .position(|configured| configured.eq_ignore_ascii_case(&chosen))
                {
                    app.work_apps.remove(selected);
                } else {
                    app.work_apps.push(chosen);
                }
                // An empty value is meaningful: the user explicitly turned
                // every default off. Only an absent key restores defaults.
                app.settings
                    .set(settings::WORK_APPS, app.work_apps.join(","));
            }
        }
        tray::CMD_OPEN_PET_FOLDER => shell::open_pet_folder(),
        tray::CMD_COPY_DIAGNOSTICS => {
            let text = app.log.text(now);
            if !shell::copy_to_clipboard(hwnd, &text) {
                println!("could not put the diagnostics on the clipboard");
            }
        }
        tray::CMD_ABOUT => shell::about(hwnd),
        tray::CMD_USAGE_GUIDE => usage_guide::show(guide_seen(&app.settings), true),
        // Exactly two agent blocks live from 100 through 119. The work-app
        // ids start at 200, so claiming the whole gap would route every app
        // checkmark to the hook installer.
        picked
            if (tray::CMD_AGENT_BASE..tray::CMD_AGENT_BASE + 2 * tray::CMD_AGENT_STRIDE)
                .contains(&picked) =>
        {
            let index = (picked - tray::CMD_AGENT_BASE) / tray::CMD_AGENT_STRIDE;
            let action = (picked - tray::CMD_AGENT_BASE) % tray::CMD_AGENT_STRIDE;
            if let Some((agent, token)) = app.tokens.get(index) {
                let (agent, token) = (*agent, token.clone());
                if action == tray::CMD_AGENT_TEST {
                    test_reaction(app, agent, now);
                } else {
                    let removing = action == tray::CMD_AGENT_REMOVE;
                    let copy = shell::agent_copy(agent);
                    // It is the user's own config file, so they are
                    // told what is about to be written to it before
                    // anything is. `ShellPrompt.confirmation(for:)`.
                    let (title, body) = if removing {
                        (copy.remove_title, copy.remove_body)
                    } else {
                        (copy.install_title, copy.install_body)
                    };
                    if shell::confirm(hwnd, title, body) {
                        let outcome = if removing {
                            installer::remove(agent)
                        } else {
                            installer::install(agent, &token)
                        };
                        match outcome {
                            Ok(()) => shell::report(
                                hwnd,
                                localized(if removing {
                                    copy.removed
                                } else {
                                    copy.installed
                                }),
                                localized(if removing {
                                    copy.removed_detail
                                } else {
                                    copy.installed_detail
                                }),
                            ),
                            Err(error) => shell::warn(hwnd, localized(copy.failure), &error),
                        }
                    }
                }
            }
        }
        // The Size list, in the order `SCALE_CHOICES` declares.
        picked
            if picked >= tray::CMD_SCALE_BASE
                && picked < tray::CMD_SCALE_BASE + tray::SCALE_CHOICES.len() =>
        {
            app.scale = tray::SCALE_CHOICES[picked - tray::CMD_SCALE_BASE].1;
            app.settings.set(settings::SCALE, app.scale);
            // `draw` notices the footprint changed and tells the
            // core, which is what keeps the pet on screen when it
            // grows next to an edge.
        }
        tray::CMD_QUIT => {
            // Destroy the window rather than only posting the quit. The pet
            // then leaves the screen at once, instead of waiting for the
            // process to finish tidying up -- which is the difference between
            // "it closed" and "it is still there". `WM_DESTROY` posts the quit.
            let _ = DestroyWindow(hwnd);
        }
        _ => {}
    }
}

/// Windows re-enters this procedure from inside its own calls.
///
/// `SetWindowLongPtrW` on the ex-style sends a message straight back here,
/// synchronously, while the tick that called it is still running. Holding a
/// `RefCell` borrow across that panics -- and a panic cannot unwind out of an
/// `extern "system"` function, so it aborts the process rather than failing
/// something small. That is what "the pet crashes when the cursor comes near"
/// was: the cursor arriving is what flips `interaction_enabled` and makes the
/// call happen at all.
///
/// So the state is moved out for the duration instead of borrowed. A re-entrant
/// message finds nothing there and falls through to `DefWindowProc`, which for
/// the style-change notification is exactly right.
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_DESTROY {
        tray::remove(hwnd);
        PostQuitMessage(0);
        return LRESULT(0);
    }

    // The tray menu is handled here rather than in `dispatch`, and the reason is
    // the paragraph above. `TrackPopupMenu` runs a *nested message loop*: it
    // does not return until the menu closes, and it pumps messages while it
    // waits. Every timer tick during that arrives here -- and if the app were
    // out of its cell, as it is for the whole of `dispatch`, each one would find
    // nothing and fall through. The pet stood still for as long as the menu was
    // open. So the state is read, put back, and only then is the menu shown.
    if msg == tray::WM_TRAY && matches!(lp.0 as u32, WM_RBUTTONUP | WM_LBUTTONUP | WM_CONTEXTMENU) {
        let state = APP.with(|slot| slot.borrow().as_ref().map(menu_state));
        let Some(state) = state else {
            return LRESULT(0);
        };
        let chosen = tray::show_menu(hwnd, state);
        if chosen != 0 {
            if let Some(mut app) = APP.with(|slot| slot.borrow_mut().take()) {
                let now = app.started.elapsed().as_secs_f64();
                perform(hwnd, chosen, &mut app, now);
                APP.with(|slot| *slot.borrow_mut() = Some(app));
            }
        }
        return LRESULT(0);
    }

    // Explorer restarted, or came up after the pet did at sign-in. The new
    // taskbar knows no icons and asks everyone to add theirs again.
    if msg == tray::taskbar_created() {
        println!("taskbar created; tray icon registered: {}", tray::add(hwnd));
        return LRESULT(0);
    }

    let taken = APP.with(|slot| slot.borrow_mut().take());
    let Some(mut app) = taken else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    let handled = dispatch(hwnd, msg, wp, &mut app);
    APP.with(|slot| *slot.borrow_mut() = Some(app));
    if handled {
        LRESULT(0)
    } else {
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

unsafe fn dispatch(hwnd: HWND, msg: u32, wp: WPARAM, app: &mut App) -> bool {
    {
        let now = app.started.elapsed().as_secs_f64();
        match msg {
            WM_TIMER => {
                if wp.0 == SMOKE_TIMER {
                    KillTimer(hwnd, SMOKE_TIMER).ok();
                    println!("smoke.done");
                    PostQuitMessage(0);
                    return true;
                }
                tick(hwnd, app);
                true
            }
            WM_LBUTTONDOWN => {
                let point = platform::pointer();
                app.drag_from = Some(POINT {
                    x: point.x as i32,
                    y: point.y as i32,
                });
                app.dragged = false;
                let out = app.pet.pointer_down(point, now);
                apply(hwnd, app, out);
                SetCapture(hwnd);
                true
            }
            WM_MOUSEMOVE if app.drag_from.is_some() => {
                let point = platform::pointer();
                let from = app.drag_from.unwrap();
                let dx = point.x - from.x as f64;
                let dy = point.y - from.y as f64;
                let distance = (dx * dx + dy * dy).sqrt();
                if distance > 4.0 {
                    app.dragged = true;
                }
                let out = app.pet.pointer_dragged(point, distance, now);
                apply(hwnd, app, out);
                true
            }
            WM_LBUTTONUP => {
                let point = platform::pointer();
                let was_dragged = app.dragged;
                app.drag_from = None;
                app.dragged = false;
                let _ = ReleaseCapture();
                let out = app.pet.pointer_up(point, was_dragged, now);
                apply(hwnd, app, out);
                true
            }
            WM_DISPLAYCHANGE | WM_DPICHANGED => {
                let carried = app.pet.position();
                let fresh = platform::displays();
                if desktop_changed(&app.displays, &fresh) {
                    app.displays = fresh.clone();
                    app.pet.handle_display_change(fresh, carried, now);
                }
                true
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        create_window, desktop_changed, hold_durations, make_work_app_items, peeking_frame, scale_under,
    };
    use roamling_core::animation::standard_tracks;
    use roamling_core::{AnimationResolver, DisplaySnapshot, ScreenSide, WorldPoint, WorldRect};
    use std::collections::HashMap;

    fn display(id: &str, x: f64, scale: f64) -> DisplaySnapshot {
        let frame = WorldRect::new(x, 0.0, 1280.0, 800.0);
        DisplaySnapshot { id: id.into(), name: id.into(), frame, visible_frame: frame, scale }
    }

    #[test]
    fn the_pet_is_not_offered_as_a_window_to_share() {
        use windows::Win32::UI::WindowsAndMessaging::{DestroyWindow, GetWindowTextLengthW};
        unsafe {
            let window = create_window().expect("a window");
            let length = GetWindowTextLengthW(window);
            DestroyWindow(window).ok();
            assert_eq!(length, 0);
        }
    }

    #[test]
    fn off_the_screen_it_is_the_size_it_was_on_the_nearest_display() {
        let displays = [display("a", 0.0, 1.5), display("b", 1280.0, 1.0)];
        let at = |x: f64| scale_under(&displays, WorldPoint::new(x, 400.0));
        assert_eq!((at(100.0), at(2_000.0)), (1.5, 1.0));
        assert_eq!((at(-60.0), at(2_620.0)), (1.5, 1.0));
    }

    #[test]
    fn it_looks_in_standing_and_turned_to_the_screen() {
        let resolver = AnimationResolver::new(standard_tracks(8), Default::default());
        assert_eq!(peeking_frame(&resolver, ScreenSide::Left), Some(15));
        assert_eq!(peeking_frame(&resolver, ScreenSide::Right), Some(23));
    }

    #[test]
    fn crossing_a_seam_is_not_a_display_change() {
        let desktop = [display("laptop", 0.0, 1.5), display("desk", 1280.0, 1.0)];
        assert!(!desktop_changed(&desktop, &desktop.clone()));
        assert!(desktop_changed(&desktop, &desktop[..1]), "unplugged");
        assert!(desktop_changed(&desktop, &[display("laptop", 0.0, 1.25), desktop[1].clone()]), "rescaled");
        assert!(desktop_changed(&desktop, &[desktop[0].clone(), display("desk", -1280.0, 1.0)]), "moved");
    }

    /// The numbers the macOS shell works out for the same sheets. Bori's grab
    /// loops, so it plays once as the scramble; the nine-row contract answers
    /// with the longer `waiting`, which the cap cuts.
    #[test]
    fn a_click_lasts_as_long_as_the_pet_drew_for_it() {
        let bori = roamling_pet::built_in_mochi().unwrap();
        let resolver = AnimationResolver::new(bori.tracks.clone(), bori.behavior_mappings.clone());
        let (caught, dragged) = hold_durations(&resolver);
        assert!(caught == 0.0 && (dragged - 0.6).abs() < 1e-9, "caught {caught} dragged {dragged}");

        let plain = AnimationResolver::new(standard_tracks(8), Default::default());
        assert_eq!(hold_durations(&plain), (0.0, 0.8));
    }

    #[test]
    fn work_app_labels_do_not_replace_executable_identifiers() {
        let configured = vec!["WINWORD.EXE".to_string()];
        let labels = HashMap::from([("winword.exe".into(), "Microsoft Word".into())]);
        let items = make_work_app_items(vec!["WINWORD.EXE".into()], &configured, &labels);
        assert_eq!(
            items,
            vec![("Microsoft Word".into(), "WINWORD.EXE".into(), true)]
        );
    }

}
