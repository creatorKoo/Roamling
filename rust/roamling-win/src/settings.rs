// SPDX-FileCopyrightText: 2026 GooBeom Jeoung
// SPDX-License-Identifier: GPL-3.0-only

//! What survives a restart.
//!
//! macOS uses `UserDefaults`. Windows has no equivalent worth reaching for, so
//! this is a flat `key=value` file under `%APPDATA%\Roamling`.
//!
//! **The keys are the ones `RoamlingRuntime` already uses** -- `roamling.roaming`,
//! `roamling.position.x` and the rest. Same vocabulary on both platforms, so a
//! question like "is roaming off?" has one answer to look up rather than two.
//! The defaults match `register(defaults:)` there: roaming, pointer avoidance
//! and interactions all start on.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

pub const ROAMING: &str = "roamling.roaming";
pub const AVOID_POINTER: &str = "roamling.avoidPointer";
pub const INTERACTIONS: &str = "roamling.interactions";
/// Windows-only so far. On from the start: it asks for nothing and reads no
/// more than "playing" (`media.rs`).
pub const NOD_TO_MUSIC: &str = "roamling.nodToMusic";
pub const POSITION_X: &str = "roamling.position.x";
pub const POSITION_Y: &str = "roamling.position.y";
pub const HAS_POSITION: &str = "roamling.position.exists";
/// Windows-only. macOS gates these on TCC permission; there is no equivalent
/// here, so the setting *is* the consent. Both default off.
pub const VISUAL_PLACEMENT: &str = "roamling.visualPlacement";
pub const CURSOR_AWARENESS: &str = "roamling.cursorAwareness";
pub const SCALE: &str = "roamling.scale";
pub const PET_PACKAGE_PATH: &str = "roamling.petPackagePath";
pub const BUILT_IN_PET: &str = "roamling.builtInPet";
pub const AUTO_UPDATE: &str = "roamling.autoUpdate";
/// The chosen colour, as the fifteen numbers of a `Palette`. Absent means the
/// sheet as drawn, so picking the original clears the key rather than writing
/// the defaults back -- the same rule the tuning panel follows, and for the
/// same reason: a stored default freezes and stops following the code.
pub const PALETTE: &str = "roamling.palette";
pub const SSAL_PALETTE: &str = "roamling.ssalPalette";
pub const WORK_APPS: &str = "roamling.workApps";
pub const DEFAULT_WORK_APPS: [&str; 6] = [
    "Hwp.exe",
    "HShow.exe",
    "HCell.exe",
    "WINWORD.EXE",
    "POWERPNT.EXE",
    "EXCEL.EXE",
];
pub const WORK_APP_LABEL_PREFIX: &str = "roamling.workAppLabel.";
/// macOS keeps the whole tuning as one JSON blob under `roamling.runtimeTuning`,
/// because `UserDefaults` can hold data. This file is flat text, so the eleven
/// values get eleven sub-keys under the same name -- which also means the file
/// stays something a person can read and edit.
pub const TUNING_PREFIX: &str = "roamling.runtimeTuning.";

pub struct Settings {
    values: BTreeMap<String, String>,
    path: Option<PathBuf>,
    /// The file is there and some of it did not make it into `values`. The
    /// first write puts a copy aside, or does not happen.
    unread: bool,
}

impl Settings {
    pub fn load() -> Self {
        let path = std::env::var_os("APPDATA").map(|base| {
            let mut path = PathBuf::from(base);
            path.push("Roamling");
            path.push("settings.txt");
            path
        });
        Self::load_from(path)
    }

    pub(crate) fn load_from(path: Option<PathBuf>) -> Self {
        let read = path.as_deref().map_or(Ok(None), read);
        let (values, unread) = match read {
            Ok(None) => (BTreeMap::new(), false),
            Ok(Some((text, whole))) => (parse(&text), !whole),
            Err(error) => {
                println!("settings: {error}");
                (BTreeMap::new(), true)
            }
        };
        Self { values, path, unread }
    }

    pub fn bool(&self, key: &str, default: bool) -> bool {
        match self.values.get(key).map(String::as_str) {
            Some("true") => true,
            Some("false") => false,
            _ => default,
        }
    }

    pub fn text(&self, key: &str) -> Option<String> {
        self.values.get(key).cloned()
    }

    pub fn number(&self, key: &str) -> Option<f64> {
        self.values.get(key)?.parse().ok()
    }

    pub fn palette(&self) -> roamling_core::Palette {
        self.text(PALETTE)
            .and_then(|text| roamling_core::pet_image::palette_from_text(&text))
            .unwrap_or_else(roamling_pet::built_in_mochi_palette)
    }

    pub fn ssal_palette(&self) -> roamling_core::Palette {
        self.text(SSAL_PALETTE)
            .and_then(|text| roamling_core::pet_image::palette_from_text(&text))
            .unwrap_or(roamling_core::pet_image::ssal::DEFAULT)
    }

    pub fn set_ssal_palette(&mut self, palette: roamling_core::Palette) {
        if palette == roamling_core::pet_image::ssal::DEFAULT {
            self.clear(SSAL_PALETTE);
        } else {
            self.set(
                SSAL_PALETTE,
                roamling_core::pet_image::palette_to_text(palette),
            );
        }
    }

    /// The last colour is remembered immediately. Original follows the
    /// authored default, so it is represented by an absent key.
    pub fn set_palette(&mut self, palette: roamling_core::Palette) {
        if palette == roamling_pet::built_in_mochi_palette() {
            self.clear(PALETTE);
        } else {
            self.set(PALETTE, roamling_core::pet_image::palette_to_text(palette));
        }
    }

    /// Missing means the authored defaults; a present empty value is the
    /// user's explicit choice to watch nothing.
    pub fn work_apps(&self) -> Vec<String> {
        match self.values.get(WORK_APPS) {
            Some(stored) => stored
                .split(',')
                .map(str::trim)
                .filter(|app| !app.is_empty())
                .map(str::to_owned)
                .collect(),
            None => DEFAULT_WORK_APPS
                .iter()
                .map(|app| (*app).to_owned())
                .collect(),
        }
    }

    pub fn work_app_labels(&self) -> HashMap<String, String> {
        self.values
            .iter()
            .filter_map(|(key, label)| {
                let exe = key.strip_prefix(WORK_APP_LABEL_PREFIX)?;
                if exe.is_empty() || label.is_empty() || label.eq_ignore_ascii_case(exe) {
                    return None;
                }
                Some((exe.to_ascii_lowercase(), label.clone()))
            })
            .collect()
    }

    pub fn clear_work_app_labels_except(&mut self, work_apps: &[String]) {
        let stale_keys: Vec<String> = self
            .values
            .keys()
            .filter_map(|key| {
                let exe = key.strip_prefix(WORK_APP_LABEL_PREFIX)?;
                let selected = work_apps
                    .iter()
                    .any(|work_app| work_app.eq_ignore_ascii_case(exe));
                (!selected).then(|| key.clone())
            })
            .collect();
        for key in stale_keys {
            self.clear(&key);
        }
    }

    /// Writes only when something actually changed, so the drop-and-persist
    /// path does not touch the disk once per tick while the pet sits still.
    pub fn set(&mut self, key: &str, value: impl ToString) {
        let value = value.to_string();
        if self.values.get(key) == Some(&value) {
            return;
        }
        self.values.insert(key.to_string(), value);
        self.write();
    }

    /// Forgets a key, so whatever supplies the fallback gets to answer again.
    ///
    /// This is what keeps a settings file from freezing the defaults that
    /// happened to be current when it was written -- see `remember_tuning`.
    pub fn clear(&mut self, key: &str) {
        if self.values.remove(key).is_some() {
            self.write();
        }
    }

    fn write(&mut self) {
        let Some(path) = self.path.as_ref() else {
            return;
        };
        // Starting from nothing and saving over a file nobody could read threw
        // away every choice in it.
        if self.unread {
            if path.exists() && std::fs::copy(path, path.with_extension("unread")).is_err() {
                return;
            }
            self.unread = false;
        }
        let Some(parent) = path.parent() else { return };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        let mut text = String::from("# Roamling settings. Keys match the macOS UserDefaults.\n");
        for (key, value) in &self.values {
            text.push_str(key);
            text.push('=');
            text.push_str(value);
            text.push('\n');
        }
        // Through a temporary so a crash mid-write cannot leave a truncated
        // file that reads as "no saved position".
        let temporary = path.with_extension("tmp");
        if std::fs::write(&temporary, text).is_ok() {
            let _ = std::fs::rename(&temporary, path);
        }
    }
}

/// The file's text, and whether that is all of it. `None` is no file at all,
/// which is a first run rather than a failure.
///
/// Another program can hold the file for a moment -- a backup, a scanner -- so
/// a refusal is asked again before it is believed.
fn read(path: &Path) -> std::io::Result<Option<(String, bool)>> {
    let mut attempts = 0;
    let bytes = loop {
        match std::fs::read(path) {
            Ok(bytes) => break bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) if attempts < 10 => {
                attempts += 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(error) => return Err(error),
        }
    };
    Ok(Some(decode(&bytes)))
}

/// Ours is UTF-8. Someone's editor may have saved it back as UTF-16 (Notepad's
/// "Unicode", PowerShell's `Out-File`) or in the machine's own code page, where
/// only the lines written in plain ASCII still mean what they say.
fn decode(bytes: &[u8]) -> (String, bool) {
    let wide = |unit: fn([u8; 2]) -> u16| {
        let units: Vec<u16> = bytes[2..].chunks_exact(2).map(|pair| unit([pair[0], pair[1]])).collect();
        match String::from_utf16(&units) {
            Ok(text) => (text, true),
            Err(_) => (String::from_utf16_lossy(&units), false),
        }
    };
    let (text, whole) = match bytes {
        [0xFF, 0xFE, ..] => wide(u16::from_le_bytes),
        [0xFE, 0xFF, ..] => wide(u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(text) => (text.to_string(), true),
            Err(_) => (String::from_utf8_lossy(bytes).into_owned(), false),
        },
    };
    if whole {
        return (text, true);
    }
    let kept: Vec<&str> = text.lines().filter(|line| !line.contains('\u{fffd}')).collect();
    (kept.join("\n"), false)
}

/// `key=value` a line at a time.
///
/// Notepad and PowerShell's `Set-Content -Encoding utf8` both put a byte-order
/// mark at the front of the file. Left on, it becomes part of the first key and
/// that key silently stops resolving -- the pet forgets one setting and nothing
/// says why. Found because a test run wrote the file that way.
fn parse(text: &str) -> BTreeMap<String, String> {
    text.trim_start_matches('\u{feff}')
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| {
            (
                key.trim().trim_start_matches('\u{feff}').to_string(),
                value.trim().to_string(),
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> (PathBuf, PathBuf) {
        let directory = std::env::temp_dir().join(format!("roamling-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("settings.txt");
        (directory, path)
    }

    #[test]
    fn a_file_another_program_holds_is_not_replaced_by_an_empty_one() {
        use std::os::windows::fs::OpenOptionsExt;
        let (directory, path) = scratch("held-settings");
        let original = "roamling.scale=0.75\nroamling.roaming=false\n";
        std::fs::write(&path, original).unwrap();

        // Held past every retry, and still held when something is saved.
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        let mut settings = Settings::load_from(Some(path.clone()));
        settings.set(AVOID_POINTER, false);
        drop(held);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);

        // Let go: what is saved now goes in, and what was there is kept beside.
        settings.set(INTERACTIONS, false);
        assert_eq!(std::fs::read_to_string(path.with_extension("unread")).unwrap(), original);
        assert!(!Settings::load_from(Some(path)).bool(INTERACTIONS, true));
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_file_held_for_a_moment_is_read_once_it_is_let_go() {
        use std::os::windows::fs::OpenOptionsExt;
        let (directory, path) = scratch("briefly-held-settings");
        std::fs::write(&path, "roamling.scale=0.75\n").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        let release = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(120));
            drop(held);
        });
        let mut settings = Settings::load_from(Some(path.clone()));
        release.join().unwrap();
        assert_eq!(settings.number(SCALE), Some(0.75));
        settings.set(ROAMING, false);
        assert!(!path.with_extension("unread").exists(), "nothing was missed");
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn a_file_saved_by_another_editor_keeps_its_choices() {
        let (directory, path) = scratch("reencoded-settings");
        let text = "roamling.scale=0.75\nroamling.workAppLabel.Hwp.exe=한글\n";
        let mut utf16 = vec![0xFF, 0xFE];
        utf16.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        std::fs::write(&path, utf16).unwrap();
        let settings = Settings::load_from(Some(path.clone()));
        assert_eq!(settings.number(SCALE), Some(0.75));
        assert_eq!(settings.work_app_labels()["hwp.exe"], "한글");

        // The Korean code page: the label is gone, the rest is not, and the
        // original is kept before anything is written.
        let mut ansi = b"roamling.scale=0.75\nroamling.workAppLabel.Hwp.exe=".to_vec();
        ansi.extend([0xC7, 0xD1, 0xB1, 0xDB, b'\n']);
        std::fs::write(&path, &ansi).unwrap();
        let mut settings = Settings::load_from(Some(path.clone()));
        assert_eq!(settings.number(SCALE), Some(0.75));
        assert!(settings.work_app_labels().is_empty());
        settings.set(ROAMING, false);
        assert_eq!(std::fs::read(path.with_extension("unread")).unwrap(), ansi);
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn ssal_and_bori_remember_separate_colours_and_white_clears_only_ssal() {
        let directory = std::env::temp_dir().join(format!("ssal-settings-{}", std::process::id()));
        let path = directory.join("settings.txt");
        let mut settings = Settings::load_from(Some(path.clone()));
        let bori = roamling_pet::built_in_mochi_presets()[1].1;
        settings.set_palette(bori);
        settings.set(PET_PACKAGE_PATH, "ssal-white");
        settings.set_ssal_palette(roamling_core::pet_image::ssal::BLACK);
        let mut loaded = Settings::load_from(Some(path.clone()));
        assert_eq!(loaded.ssal_palette(), roamling_core::pet_image::ssal::BLACK);
        assert_eq!(loaded.palette(), bori);
        let custom = roamling_core::Palette {
            eye: roamling_core::PaletteTargets::new(205.0, 15.0, 45.0, 80.0),
            ..roamling_core::pet_image::ssal::BLACK
        };
        loaded.set_ssal_palette(custom);
        let mut loaded = Settings::load_from(Some(path.clone()));
        assert_eq!(loaded.ssal_palette(), custom);
        assert_eq!(loaded.palette(), bori);
        for (_, palette) in roamling_core::pet_image::ssal::PRESETS {
            loaded.set_ssal_palette(*palette);
            let restored = Settings::load_from(Some(path.clone()));
            assert_eq!(restored.ssal_palette(), *palette);
            assert_eq!(restored.palette(), bori);
        }
        loaded.set_ssal_palette(roamling_core::pet_image::ssal::DEFAULT);
        let loaded = Settings::load_from(Some(path.clone()));
        assert_eq!(loaded.text(SSAL_PALETTE), None);
        assert_eq!(loaded.palette(), bori);
        assert_eq!(loaded.text(PET_PACKAGE_PATH).as_deref(), Some("ssal-white"));
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn the_selected_colour_survives_restart_without_a_save_button() {
        let directory = std::env::temp_dir().join(format!(
            "roamling-palette-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let path = directory.join("settings.txt");
        let mut settings = Settings::load_from(Some(path.clone()));
        settings.set(PET_PACKAGE_PATH, "");
        settings.set(ROAMING, false);
        for (_, preset) in roamling_pet::built_in_mochi_presets() {
            settings.set_palette(*preset);
            settings = Settings::load_from(Some(path.clone()));
            assert_eq!(settings.palette(), *preset);
            assert_eq!(settings.text(PET_PACKAGE_PATH).as_deref(), Some(""));
        }
        let mut custom = settings.palette();
        custom.eye = custom.eye.aimed_at([35, 95, 210]);
        settings.set_palette(custom);
        settings = Settings::load_from(Some(path.clone()));
        assert_eq!(settings.palette(), custom);
        settings.set_palette(roamling_pet::built_in_mochi_palette());
        settings = Settings::load_from(Some(path.clone()));
        assert_eq!(settings.palette(), roamling_pet::built_in_mochi_palette());
        assert_eq!(settings.text(PALETTE), None);
        assert!(!settings.bool(ROAMING, true));
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    /// A cleared key has to actually go, or whatever supplies the fallback --
    /// for the tuning values, the authored default -- never gets to answer.
    #[test]
    fn clearing_a_key_removes_it() {
        let mut settings = Settings {
            values: parse(
                "a=1
b=2
",
            ),
            path: None,
            unread: false,
        };
        assert_eq!(settings.number("a"), Some(1.0));
        settings.clear("a");
        assert_eq!(settings.number("a"), None);
        assert_eq!(settings.number("b"), Some(2.0), "it took the wrong one");
        // Clearing something that was never there is not an error.
        settings.clear("nothing");
    }

    #[test]
    fn a_byte_order_mark_does_not_eat_the_first_key() {
        let values = parse("\u{feff}roamling.roaming=false\nroamling.avoidPointer=true\n");
        assert_eq!(
            values.get(ROAMING).map(String::as_str),
            Some("false"),
            "the mark became part of the key: {values:?}"
        );
        assert_eq!(values.len(), 2, "a mangled key survived: {values:?}");
    }

    /// The comment the writer puts at the top has no `=`, and neither do blank
    /// lines. Neither should turn into an entry.
    #[test]
    fn comments_and_blanks_are_skipped() {
        let values = parse("# a comment\n\nroamling.roaming=true\n");
        assert_eq!(values.len(), 1);
    }

    #[test]
    fn work_apps_distinguish_missing_from_empty() {
        let missing = Settings {
            values: BTreeMap::new(),
            path: None,
            unread: false,
        };
        assert_eq!(
            missing.work_apps(),
            DEFAULT_WORK_APPS.map(str::to_owned).to_vec()
        );

        let empty = Settings {
            values: parse("roamling.workApps=\n"),
            path: None,
            unread: false,
        };
        assert!(empty.work_apps().is_empty());
    }

    #[test]
    fn work_app_labels_survive_a_restart_one_key_per_app() {
        let directory = std::env::temp_dir().join(format!(
            "roamling-settings-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("the test clock is before Unix time")
                .as_nanos()
        ));
        let path = directory.join("settings.txt");
        let mut first = Settings::load_from(Some(path.clone()));
        first.set(WORK_APPS, "Hwp.exe");
        first.set(
            &format!("{WORK_APP_LABEL_PREFIX}hwp.exe"),
            "HWP 2024, Hancom Office",
        );
        drop(first);

        let restarted = Settings::load_from(Some(path.clone()));
        assert_eq!(
            restarted.work_app_labels(),
            HashMap::from([("hwp.exe".into(), "HWP 2024, Hancom Office".into())])
        );
        assert_eq!(
            restarted.text(&format!("{WORK_APP_LABEL_PREFIX}hwp.exe")),
            Some("HWP 2024, Hancom Office".into()),
            "the comma was treated as another app or setting"
        );

        std::fs::remove_file(path).expect("the throwaway settings file was not removed");
        std::fs::remove_dir(directory).expect("the throwaway settings directory was not removed");
    }

    #[test]
    fn unconfigured_work_app_labels_are_cleared_from_disk() {
        let directory = std::env::temp_dir().join(format!(
            "roamling-settings-cleanup-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("the test clock is before Unix time")
                .as_nanos()
        ));
        let path = directory.join("settings.txt");
        let selected_key = format!("{WORK_APP_LABEL_PREFIX}hwp.exe");
        let stale_key = format!("{WORK_APP_LABEL_PREFIX}windowsterminal.exe");
        let mut settings = Settings::load_from(Some(path.clone()));
        settings.set(WORK_APPS, "Hwp.exe");
        settings.set(&selected_key, "HWP 2024");
        settings.set(&stale_key, "Windows Terminal Host");

        let work_apps = settings.work_apps();
        settings.clear_work_app_labels_except(&work_apps);
        drop(settings);

        let restarted = Settings::load_from(Some(path.clone()));
        assert_eq!(restarted.text(&selected_key), Some("HWP 2024".into()));
        assert_eq!(restarted.text(&stale_key), None);

        std::fs::remove_file(path).expect("the throwaway settings file was not removed");
        std::fs::remove_dir(directory).expect("the throwaway settings directory was not removed");
    }

    #[test]
    fn executable_names_are_not_loaded_as_labels() {
        let settings = Settings {
            values: parse(
                "roamling.workAppLabel.WINWORD.EXE=winword.exe\n\
                 roamling.workAppLabel.hwp.exe=HWP 2024\n",
            ),
            path: None,
            unread: false,
        };
        assert_eq!(
            settings.work_app_labels(),
            HashMap::from([("hwp.exe".into(), "HWP 2024".into())])
        );
    }
}
