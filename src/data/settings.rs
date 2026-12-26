// SPDX-License-Identifier: GPL-3.0-only
//! CameraCtrl's settings (AppSettings.kt), in ~/.config/cameractrl/settings.json.

use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::intact::{self, State};
use crate::data::paths;

/// Seconds away before the app lock asks again; -1 = only when the app restarts (LockTimeout).
pub const LOCK_TIMEOUTS: [i64; 6] = [0, 60, 300, 900, 3600, -1];
/// Seconds between interval shots that can be chosen.
pub const INTERVAL_CHOICES: [u32; 11] = [1, 2, 3, 5, 10, 15, 30, 60, 120, 300, 600];
pub const VIDEO_FPS: [u32; 3] = [24, 30, 60];
pub const FORMATS: [&str; 3] = ["RAW_JPEG", "RAW", "JPEG"];
pub const FLASH: [&str; 3] = ["OFF", "AUTO", "ON"];
pub const BRACKETS: [&str; 4] = ["OFF", "THREE_1", "THREE_2", "FIVE_1"];
pub const NIGHT: [&str; 2] = ["HANDHELD", "TRIPOD"];

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// RAW_JPEG, RAW or JPEG.
    pub format: String,
    /// Preferred RAW profile (RAW16, RAW12, RAW10); None picks the best each lens offers.
    pub raw_profile: Option<String>,
    pub max_res: bool,
    pub jpeg_quality: u32,
    pub shutter_sound: bool,
    pub grid: bool,
    /// Self-timer in seconds (0, 3 or 10).
    pub timer: u32,
    pub video_uhd: bool,
    pub hevc: bool,
    pub lock_timeout: i64,
    /// Kept for settings files from Android (Phosh has no such switches; see the README).
    pub hide_screenshots: bool,
    pub hide_recents: bool,
    /// HANDHELD or TRIPOD.
    pub night_preset: String,
    pub interval_seconds: u32,
    /// "shots:100", "time:1800000" or "never".
    pub interval_stop: String,
    pub interval_video: bool,
    /// OFF, AUTO or ON.
    pub flash: String,
    pub volume_shutter: bool,
    pub video_fps: u32,
    pub stabilization: bool,
    pub hdr_video: bool,
    pub histogram: bool,
    pub peaking: bool,
    pub level: bool,
    /// OFF, THREE_1, THREE_2 or FIVE_1.
    pub bracket: String,
    pub zsl: bool,
    pub ultra_hdr: bool,
    pub close_up_switch: bool,
    /// System, Light, Dark or Black.
    pub theme: String,
    /// "Colour from wallpaper" (on by default since Ctrl Island): the tones come from the phone's
    /// accent colour instead of CameraCtrl's orange. A new key, so the old switch (off by default
    /// before) doesn't carry over.
    pub wallpaper_colour: bool,
    pub reduce_transparency: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            format: "RAW_JPEG".into(),
            raw_profile: None,
            max_res: false,
            jpeg_quality: 95,
            shutter_sound: true,
            grid: false,
            timer: 0,
            video_uhd: true,
            hevc: true,
            lock_timeout: 0,
            hide_screenshots: false,
            hide_recents: false,
            night_preset: "HANDHELD".into(),
            interval_seconds: 5,
            interval_stop: "shots:300".into(),
            interval_video: true,
            flash: "OFF".into(),
            volume_shutter: true,
            video_fps: 30,
            stabilization: true,
            hdr_video: false,
            histogram: false,
            peaking: false,
            level: false,
            bracket: "OFF".into(),
            zsl: true,
            ultra_hdr: false,
            close_up_switch: true,
            theme: "system".into(),
            wallpaper_colour: true,
            reduce_transparency: false,
        }
    }
}

static CACHE: Mutex<Option<Settings>> = Mutex::new(None);

pub fn path() -> std::path::PathBuf {
    paths::config_dir().join("settings.json")
}

pub fn clean(mut s: Settings) -> Settings {
    let d = Settings::default();
    if !FORMATS.contains(&s.format.as_str()) {
        s.format = d.format.clone();
    }
    if s.raw_profile.as_deref().and_then(crate::camera::RawProfile::from_name).is_none() {
        s.raw_profile = None;
    }
    s.jpeg_quality = s.jpeg_quality.clamp(80, 100);
    if ![0, 3, 10].contains(&s.timer) {
        s.timer = 0;
    }
    if !LOCK_TIMEOUTS.contains(&s.lock_timeout) {
        s.lock_timeout = 0;
    }
    if !NIGHT.contains(&s.night_preset.as_str()) {
        s.night_preset = d.night_preset.clone();
    }
    if !INTERVAL_CHOICES.contains(&s.interval_seconds) {
        s.interval_seconds = 5;
    }
    if crate::interval::StopRule::decode(&s.interval_stop).is_none() {
        s.interval_stop = d.interval_stop.clone();
    }
    if !FLASH.contains(&s.flash.as_str()) {
        s.flash = d.flash.clone();
    }
    if !VIDEO_FPS.contains(&s.video_fps) {
        s.video_fps = 30;
    }
    if !BRACKETS.contains(&s.bracket.as_str()) {
        s.bracket = d.bracket.clone();
    }
    if !["system", "light", "dark", "black"].contains(&s.theme.as_str()) {
        s.theme = d.theme;
    }
    s
}

/// What can't be read is as it was at first. A copy of the file as it
/// was is kept (intact.rs).
fn read_file() -> Settings {
    let (s, state) = intact::load_checked::<Settings>(&path());
    if state == State::Damaged {
        crate::saved::json(&s, |b| intact::write(&path(), b));
    }
    s
}

pub fn load() -> Settings {
    let mut c = CACHE.lock().unwrap();
    if let Some(s) = c.as_ref() {
        return s.clone();
    }
    let s: Settings = read_file();
    let s = clean(s);
    *c = Some(s.clone());
    s
}

/// Saves a change; returns the settings after it. A failing disk drops the change from the file (which is said,
/// saved.rs) but never closes the app.
pub fn update(f: impl FnOnce(&mut Settings)) -> Settings {
    change(f).0
}

/// As [update], and whether it was saved.
pub fn change(f: impl FnOnce(&mut Settings)) -> (Settings, bool) {
    let mut s = load();
    f(&mut s);
    let s = clean(s);
    *CACHE.lock().unwrap() = Some(s.clone());
    let ok = crate::saved::json(&s, |b| intact::write(&path(), b));
    (s, ok)
}

/// Back to the defaults ("Forgot PIN?").
pub fn reset() {
    // (Also one that couldn't be read.)
    let _ = std::fs::remove_file(path());
    intact::forget(&paths::config_dir());
    update(|s| *s = Settings::default());
}

/// Bracketing: (shots, EV step) for a setting name.
pub fn bracket_shape(name: &str) -> (u32, i32) {
    match name {
        "THREE_1" => (3, 1),
        "THREE_2" => (3, 2),
        "FIVE_1" => (5, 1),
        _ => (1, 0),
    }
}
