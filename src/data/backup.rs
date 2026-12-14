// SPDX-License-Identifier: GPL-3.0-only
//! The settings file (SettingsBackup.kt): photo, viewfinder, video, night and interval settings
//! as JSON, the same format as the Android app's, so a file moves between the two. The app lock
//! and the privacy settings are never in it, so importing one can't turn them off.

use serde::{Deserialize, Serialize};

use crate::data::settings::{self, Settings};
use crate::i18n::t;

pub const FORMAT: &str = "cameractrl-settings";
pub const VERSION: u32 = 1;
/// Bigger files aren't settings files.
pub const MAX_BYTES: usize = 256 * 1024;
const AUTO_RAW: &str = "AUTO";

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct BackupSettings {
    pub format: Option<String>,
    pub raw_profile: Option<String>,
    pub max_res: Option<bool>,
    pub jpeg_quality: Option<u32>,
    pub shutter_sound: Option<bool>,
    pub grid: Option<bool>,
    pub timer: Option<u32>,
    pub volume_shutter: Option<bool>,
    pub flash: Option<String>,
    pub bracket: Option<String>,
    pub zsl: Option<bool>,
    pub ultra_hdr: Option<bool>,
    pub close_up_switch: Option<bool>,
    pub histogram: Option<bool>,
    pub peaking: Option<bool>,
    pub level: Option<bool>,
    pub video_uhd: Option<bool>,
    pub video_fps: Option<u32>,
    pub hevc: Option<bool>,
    pub stabilization: Option<bool>,
    pub hdr_video: Option<bool>,
    pub night_preset: Option<String>,
    pub interval_seconds: Option<u32>,
    pub interval_stop: Option<String>,
    pub interval_video: Option<bool>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Backup {
    #[serde(default)]
    pub format: String,
    #[serde(default)]
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub created_at: Option<String>,
    #[serde(default)]
    pub settings: BackupSettings,
}

#[derive(Debug, PartialEq)]
pub enum BackupError {
    NotValid,
    TooNew,
}

pub fn export(s: &Settings, now: &str) -> String {
    let b = Backup {
        format: FORMAT.into(),
        version: VERSION,
        app_version: Some(env!("CARGO_PKG_VERSION").into()),
        created_at: Some(now.into()),
        settings: BackupSettings {
            format: Some(s.format.clone()),
            raw_profile: Some(s.raw_profile.clone().unwrap_or_else(|| AUTO_RAW.into())),
            max_res: Some(s.max_res),
            jpeg_quality: Some(s.jpeg_quality),
            shutter_sound: Some(s.shutter_sound),
            grid: Some(s.grid),
            timer: Some(s.timer),
            volume_shutter: Some(s.volume_shutter),
            flash: Some(s.flash.clone()),
            bracket: Some(s.bracket.clone()),
            zsl: Some(s.zsl),
            ultra_hdr: Some(s.ultra_hdr),
            close_up_switch: Some(s.close_up_switch),
            histogram: Some(s.histogram),
            peaking: Some(s.peaking),
            level: Some(s.level),
            video_uhd: Some(s.video_uhd),
            video_fps: Some(s.video_fps),
            hevc: Some(s.hevc),
            stabilization: Some(s.stabilization),
            hdr_video: Some(s.hdr_video),
            night_preset: Some(s.night_preset.clone()),
            interval_seconds: Some(s.interval_seconds),
            interval_stop: Some(s.interval_stop.clone()),
            interval_video: Some(s.interval_video),
        },
    };
    serde_json::to_string_pretty(&b).unwrap_or_default()
}

pub fn parse(text: &str) -> Result<Backup, BackupError> {
    let b: Backup = serde_json::from_str(text).map_err(|_| BackupError::NotValid)?;
    if b.format != FORMAT {
        return Err(BackupError::NotValid);
    }
    if b.version > VERSION {
        return Err(BackupError::TooNew);
    }
    Ok(b)
}

/// [cur] with the file's settings; a missing or invalid value keeps the current one. The app lock
/// and privacy settings always stay as they are.
pub fn applied(cur: &Settings, b: &BackupSettings) -> Settings {
    let mut s = cur.clone();
    if let Some(v) = b.format.as_ref().filter(|v| settings::FORMATS.contains(&v.as_str())) {
        s.format = v.clone();
    }
    match b.raw_profile.as_deref() {
        None => {}
        Some(AUTO_RAW) => s.raw_profile = None,
        Some(r) if crate::camera::RawProfile::from_name(r).is_some() => s.raw_profile = Some(r.into()),
        _ => {}
    }
    s.max_res = b.max_res.unwrap_or(s.max_res);
    if let Some(q) = b.jpeg_quality.filter(|q| (80..=100).contains(q)) {
        s.jpeg_quality = q;
    }
    s.shutter_sound = b.shutter_sound.unwrap_or(s.shutter_sound);
    s.grid = b.grid.unwrap_or(s.grid);
    if let Some(v) = b.timer.filter(|v| [0, 3, 10].contains(v)) {
        s.timer = v;
    }
    s.volume_shutter = b.volume_shutter.unwrap_or(s.volume_shutter);
    if let Some(v) = b.flash.as_ref().filter(|v| settings::FLASH.contains(&v.as_str())) {
        s.flash = v.clone();
    }
    if let Some(v) = b.bracket.as_ref().filter(|v| settings::BRACKETS.contains(&v.as_str())) {
        s.bracket = v.clone();
    }
    s.zsl = b.zsl.unwrap_or(s.zsl);
    s.ultra_hdr = b.ultra_hdr.unwrap_or(s.ultra_hdr);
    s.close_up_switch = b.close_up_switch.unwrap_or(s.close_up_switch);
    s.histogram = b.histogram.unwrap_or(s.histogram);
    s.peaking = b.peaking.unwrap_or(s.peaking);
    s.level = b.level.unwrap_or(s.level);
    s.video_uhd = b.video_uhd.unwrap_or(s.video_uhd);
    if let Some(v) = b.video_fps.filter(|v| settings::VIDEO_FPS.contains(v)) {
        s.video_fps = v;
    }
    s.hevc = b.hevc.unwrap_or(s.hevc);
    s.stabilization = b.stabilization.unwrap_or(s.stabilization);
    s.hdr_video = b.hdr_video.unwrap_or(s.hdr_video);
    if let Some(v) = b.night_preset.as_ref().filter(|v| settings::NIGHT.contains(&v.as_str())) {
        s.night_preset = v.clone();
    }
    if let Some(v) = b.interval_seconds.filter(|v| settings::INTERVAL_CHOICES.contains(v)) {
        s.interval_seconds = v;
    }
    if let Some(v) = b.interval_stop.as_ref().filter(|v| crate::interval::StopRule::decode(v).is_some()) {
        s.interval_stop = v.clone();
    }
    s.interval_video = b.interval_video.unwrap_or(s.interval_video);
    s
}

/// The names of the settings that differ between [a] and [b], to show before an import.
pub fn changed(a: &Settings, b: &Settings) -> Vec<&'static str> {
    let list: [(bool, &'static str); 23] = [
        (a.format != b.format, t("Format")),
        (a.raw_profile != b.raw_profile, t("RAW profile")),
        (a.max_res != b.max_res, t("Maximum resolution")),
        (a.jpeg_quality != b.jpeg_quality, t("JPEG quality")),
        (a.shutter_sound != b.shutter_sound, t("Shutter sound")),
        (a.grid != b.grid, t("Grid")),
        (a.timer != b.timer, t("Self-timer")),
        (a.volume_shutter != b.volume_shutter, t("Volume keys take photos")),
        (a.flash != b.flash, t("Flash")),
        (a.bracket != b.bracket, t("Exposure bracketing")),
        (a.zsl != b.zsl, t("Zero shutter lag")),
        (a.ultra_hdr != b.ultra_hdr, t("Ultra HDR photos")),
        (a.close_up_switch != b.close_up_switch, t("Switch lens for close-ups")),
        (a.histogram != b.histogram, t("Histogram")),
        (a.peaking != b.peaking, t("Focus peaking")),
        (a.level != b.level, t("Level")),
        (a.video_uhd != b.video_uhd, t("Resolution")),
        (a.video_fps != b.video_fps, t("Frame rate")),
        (a.hevc != b.hevc, t("Codec")),
        (a.stabilization != b.stabilization, t("Stabilisation")),
        (a.hdr_video != b.hdr_video, t("10-bit HDR video")),
        (a.night_preset != b.night_preset, t("Night mode")),
        ((a.interval_seconds, &a.interval_stop, a.interval_video) != (b.interval_seconds, &b.interval_stop, b.interval_video), "Interval shooting"),
    ];
    list.into_iter().filter(|(c, _)| *c).map(|(_, n)| n).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip() {
        let mut s = Settings::default();
        s.grid = true;
        s.raw_profile = Some("RAW10".into());
        let text = export(&s, "2026-01-01T00:00:00Z");
        let b = parse(&text).unwrap();
        let back = applied(&Settings::default(), &b.settings);
        assert!(back.grid);
        assert_eq!(back.raw_profile.as_deref(), Some("RAW10"));
        assert_eq!(changed(&Settings::default(), &back).len(), 2);
    }
    #[test]
    fn android_file() {
        let text = r#"{"format":"cameractrl-settings","version":1,"appVersion":"0.9.0","settings":{"format":"JPEG","rawProfile":"AUTO","timer":10,"intervalStop":"time:600000","videoFps":60,"jpegQuality":42}}"#;
        let b = parse(text).unwrap();
        let s = applied(&Settings::default(), &b.settings);
        assert_eq!(s.format, "JPEG");
        assert_eq!(s.timer, 10);
        assert_eq!(s.interval_stop, "time:600000");
        assert_eq!(s.video_fps, 60);
        assert_eq!(s.jpeg_quality, 95);
        assert_eq!(parse(r#"{"format":"x"}"#).unwrap_err(), BackupError::NotValid);
        assert_eq!(parse(r#"{"format":"cameractrl-settings","version":9}"#).unwrap_err(), BackupError::TooNew);
    }
}
