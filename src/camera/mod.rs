// SPDX-License-Identifier: GPL-3.0-only
//! The lenses as libcamera reports them (Lenses.kt): what each one offers, read at start;
//! nothing here is specific to one phone model.

pub mod capture;
pub mod closeup;
pub mod controller;
pub mod dng;
pub mod exif;
pub mod ffi;
pub mod frames;
pub mod night;
pub mod mic;
pub mod recorder;
pub mod sensors;

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

/// The cameras are a test pattern (CAMERACTRL_TEST_SOURCE=videotestsrc): for checking screens
/// and the save path without a picture of anyone's surroundings.
pub fn test_source() -> bool {
    crate::test_env("CAMERACTRL_TEST_SOURCE").map(|v| !v.is_empty()).unwrap_or(false)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RawProfile {
    Raw16,
    Raw12,
    Raw10,
}

impl RawProfile {
    pub const ALL: [RawProfile; 3] = [RawProfile::Raw16, RawProfile::Raw12, RawProfile::Raw10];
    pub fn name(&self) -> &'static str {
        match self {
            RawProfile::Raw16 => "RAW16",
            RawProfile::Raw12 => "RAW12",
            RawProfile::Raw10 => "RAW10",
        }
    }
    pub fn from_name(n: &str) -> Option<RawProfile> {
        RawProfile::ALL.into_iter().find(|p| p.name() == n)
    }
}

/// A RAW format libcamera offers: its name (SBGGR10_CSI2P ...), profile and largest size.
#[derive(Clone, Debug)]
pub struct RawFormat {
    pub name: String,
    pub profile: RawProfile,
    pub size: (u32, u32),
}

#[derive(Clone, Debug)]
pub struct Lens {
    pub id: String,
    /// Position in libcamera's list (lens numbers on screen start at 1).
    pub index: usize,
    pub model: String,
    /// 0 front, 1 back, 2 external.
    pub location: i32,
    pub rotation: i32,
    pub cfa: i32,
    pub pixel_array: (u32, u32),
    pub unit_cell_nm: (u32, u32),
    pub pipeline: String,
    /// Sizes of the processed stream (the viewfinder, video and JPEG).
    pub processed: Vec<(u32, u32)>,
    /// The largest processed size: what a JPEG is saved at.
    pub still: (u32, u32),
    pub raws: Vec<RawFormat>,
    pub controls: HashMap<String, [f64; 3]>,
    pub has_af: bool,
    /// Manual exposure: ExposureTime and AnalogueGain can be set.
    pub manual: bool,
    /// ISO range (analogue gain × 100).
    pub iso: Option<(i32, i32)>,
    /// Exposure time range in µs, as far as the frame length allows (longer by stretching frames).
    pub exposure_us: Option<(i64, i64)>,
    pub min_frame_us: i64,
    pub ev: Option<(f32, f32)>,
    /// The lens position range (LensPosition); libcamera's soft ISP gives its own units.
    pub lens_max: f32,
    /// White balance presets can be set (manual colour gains and a gains-by-temperature curve).
    pub wb_curve: Vec<(f32, f32, f32)>,
}

impl Lens {
    /// The short label in the lens row: its number.
    pub fn label(&self) -> String {
        (self.index + 1).to_string()
    }
    pub fn resolve_raw(&self, preferred: Option<RawProfile>) -> Option<&RawFormat> {
        if let Some(p) = preferred {
            if let Some(r) = self.raws.iter().find(|r| r.profile == p) {
                return Some(r);
            }
        }
        RawProfile::ALL.iter().find_map(|p| self.raws.iter().find(|r| r.profile == *p))
    }
    pub fn raw_size(&self) -> Option<(u32, u32)> {
        self.resolve_raw(None).map(|r| r.size)
    }
    /// EXIF orientation of the frames as they come (libcamera's orientation for the mounting).
    pub fn orientation(&self) -> i32 {
        match self.rotation.rem_euclid(360) {
            90 => 8,
            180 => 3,
            270 => 6,
            _ => 1,
        }
    }
    pub fn video_sizes(&self) -> Vec<(u32, u32)> {
        self.processed.iter().copied().filter(|(w, h)| (*w as f32 / *h as f32 - 16.0 / 9.0).abs() < 0.02).collect()
    }
    /// The viewfinder: a 4:3 size near 1280 wide (the sensor's shape), cheap to show.
    pub fn preview_size(&self, aspect: f32) -> (u32, u32) {
        let mut best = None;
        for &(w, h) in &self.processed {
            if ((w as f32 / h as f32) - aspect).abs() > 0.02 || w > 1600 {
                continue;
            }
            if best.map(|(bw, _): (u32, u32)| w > bw).unwrap_or(true) {
                best = Some((w, h));
            }
        }
        best.unwrap_or((1280, (1280.0 / aspect) as u32 & !1))
    }
    pub fn sensor_aspect(&self) -> f32 {
        let (w, h) = if self.pixel_array.0 > 0 { self.pixel_array } else { self.still };
        if h == 0 { 4.0 / 3.0 } else { w.max(h) as f32 / w.min(h) as f32 }
    }
    /// Closest focus in the lens's own units (0 for fixed focus).
    pub fn min_focus(&self) -> f32 {
        if self.has_af { self.lens_max } else { 0.0 }
    }
    /// Frame rates a video can be recorded at. libcamera's simple pipeline has no frame-rate
    /// control that works (FrameDurationLimits is listed but ignored), so it gives the sensor's own.
    pub fn video_rates(&self) -> Vec<u32> {
        if self.pipeline == "simple" {
            return vec![30];
        }
        let mut v = vec![24, 30];
        if self.min_frame_us > 0 && self.min_frame_us <= 16_700 {
            v.push(60);
        }
        v
    }
    pub fn flash(&self) -> bool {
        self.location == 1 && crate::camera::sensors::flash_available()
    }
    /// Colour gains (red, blue) for a colour temperature, from the tuning's curve.
    pub fn gains_for(&self, ct: f32) -> Option<[f32; 2]> {
        let c = &self.wb_curve;
        if c.is_empty() {
            return None;
        }
        if ct <= c[0].0 {
            return Some([c[0].1, c[0].2]);
        }
        for w in c.windows(2) {
            let (a, b) = (w[0], w[1]);
            if ct <= b.0 {
                let t = (ct - a.0) / (b.0 - a.0);
                return Some([a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t]);
            }
        }
        let l = c[c.len() - 1];
        Some([l.1, l.2])
    }
}

#[derive(Deserialize)]
struct InfoJson {
    id: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    location: i32,
    #[serde(default)]
    rotation: i32,
    #[serde(default)]
    cfa: i32,
    #[serde(default)]
    pixel_array: (u32, u32),
    #[serde(default)]
    unit_cell_nm: (u32, u32),
    #[serde(default)]
    pipeline: String,
    #[serde(default)]
    processed: HashMap<String, Vec<(u32, u32)>>,
    #[serde(default)]
    still: (u32, u32),
    #[serde(default)]
    raw: HashMap<String, Vec<(u32, u32)>>,
    #[serde(default)]
    controls: HashMap<String, [f64; 3]>,
}

fn raw_format(name: &str, sizes: &[(u32, u32)]) -> Option<RawFormat> {
    // S<cfa><bits>[_CSI2P]
    let rest = name.strip_prefix('S')?;
    let cfa: String = rest.chars().take(4).collect();
    if !["BGGR", "RGGB", "GRBG", "GBRG"].contains(&cfa.as_str()) {
        return None;
    }
    let tail = &rest[4..];
    let packed = tail.ends_with("_CSI2P");
    let bits: u32 = tail.trim_end_matches("_CSI2P").parse().ok()?;
    let profile = match bits {
        16 => RawProfile::Raw16,
        12 => RawProfile::Raw12,
        10 => RawProfile::Raw10,
        _ => return None,
    };
    // Only layouts CameraCtrl can turn into a DNG.
    if packed && bits == 16 {
        return None;
    }
    let size = sizes.iter().copied().max_by_key(|(w, h)| *w as u64 * *h as u64)?;
    let _ = cfa;
    Some(RawFormat { name: name.to_string(), profile, size })
}

/// The tuning's colour gains by temperature (libcamera's soft ISP: Awb colourGains).
fn wb_curve(pipeline: &str, model: &str) -> Vec<(f32, f32, f32)> {
    if pipeline != "simple" || model.is_empty() {
        return vec![];
    }
    let mut dirs = vec![];
    if let Ok(d) = std::env::var("LIBCAMERA_IPA_CONFIG_PATH") {
        dirs.extend(d.split(':').map(|s| format!("{s}/softisp")));
    }
    dirs.push("/etc/libcamera/ipa/softisp".into());
    dirs.push("/usr/share/libcamera/ipa/softisp".into());
    let text = dirs.iter().find_map(|d| std::fs::read_to_string(format!("{d}/{model}.yaml")).ok()).unwrap_or_default();
    let mut out = vec![];
    for line in text.lines() {
        let l = line.trim();
        // - { ct: 2856, gains: [ 1.377957, 2.769483 ] }
        let Some(rest) = l.strip_prefix("- { ct:") else { continue };
        let Some((ct, g)) = rest.split_once(", gains:") else { continue };
        let nums: Vec<f32> = g.trim().trim_start_matches('[').trim_end_matches('}').trim().trim_end_matches(']').split(',').filter_map(|x| x.trim().parse().ok()).collect();
        if let (Ok(ct), [r, b]) = (ct.trim().parse::<f32>(), nums.as_slice()) {
            out.push((ct, *r, *b));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

fn from_info(i: InfoJson, index: usize) -> Lens {
    let processed = i.processed.get("XBGR8888").or_else(|| i.processed.values().next()).cloned().unwrap_or_default();
    let mut raws: Vec<RawFormat> = i.raw.iter().filter_map(|(n, s)| raw_format(n, s)).collect();
    raws.sort_by_key(|r| r.profile as u8);
    let c = &i.controls;
    let has_af = c.contains_key("LensPosition") && c.contains_key("AfMode");
    let manual = c.contains_key("ExposureTime") && c.contains_key("AnalogueGain");
    let iso = c.get("AnalogueGain").map(|g| ((g[0].max(1.0) * 100.0).round() as i32, (g[1] * 100.0).round() as i32));
    let fd = c.get("FrameDurationLimits").copied();
    // The exposure control's own range: libcamera's simple pipeline doesn't stretch frames for
    // longer ones (FrameDurationLimits is listed but has no effect there).
    // On it the exposure also stops at the frame time (30 fps), whatever the control's range says.
    let simple = i.pipeline == "simple";
    let exposure_us = c.get("ExposureTime").map(|e| (e[0].max(1.0) as i64, if simple { (e[1] as i64).min(33_333) } else { e[1] as i64 }));
    let ev = c.get("ExposureValue").map(|e| (e[0] as f32, e[1] as f32));
    let lens_max = c.get("LensPosition").map(|l| l[1] as f32).unwrap_or(0.0);
    let still = if i.still.0 > 0 { i.still } else { processed.iter().copied().max_by_key(|(w, h)| *w as u64 * *h as u64).unwrap_or((0, 0)) };
    Lens {
        wb_curve: if c.contains_key("ColourGains") { wb_curve(&i.pipeline, &i.model) } else { vec![] },
        id: i.id,
        index,
        model: i.model,
        location: i.location,
        rotation: i.rotation,
        cfa: i.cfa,
        pixel_array: i.pixel_array,
        unit_cell_nm: i.unit_cell_nm,
        pipeline: i.pipeline,
        processed,
        still,
        raws,
        has_af,
        manual,
        iso,
        exposure_us,
        min_frame_us: fd.map(|f| f[0] as i64).unwrap_or(33_333),
        ev,
        lens_max,
        controls: i.controls,
    }
}

/// Two made-up lenses for computers without a camera (test runs only).
fn test_lenses() -> Vec<Lens> {
    let sizes: Vec<(u32, u32)> = vec![(640, 480), (1280, 720), (1280, 960), (1920, 1080), (2560, 1440), (3840, 2160), (4000, 3000)];
    let controls: HashMap<String, [f64; 3]> = [
        ("ExposureTime", [40.0, 66000.0, 0.0]),
        ("AnalogueGain", [1.0, 16.0, 1.0]),
        ("ExposureValue", [-8.0, 8.0, 0.0]),
        ("LensPosition", [0.0, 100.0, 50.0]),
        ("AfMode", [0.0, 2.0, 2.0]),
        ("ColourGains", [1.0, 4.0, 1.0]),
        ("FrameDurationLimits", [33333.0, 500000.0, 33333.0]),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect();
    let mk = |id: &str, idx: usize, model: &str, rot: i32, af: bool| {
        let mut c = controls.clone();
        if !af {
            c.remove("LensPosition");
            c.remove("AfMode");
        }
        let mut raw = HashMap::new();
        raw.insert("SBGGR10_CSI2P".to_string(), vec![(4000, 3000)]);
        from_info(InfoJson { id: id.into(), model: model.into(), location: 1, rotation: rot, cfa: 3, pixel_array: (4000, 3000), unit_cell_nm: (1000, 1000), pipeline: "test".into(), processed: [("XBGR8888".to_string(), sizes.clone())].into_iter().collect(), still: (4000, 3000), raw, controls: c }, idx)
    };
    vec![mk("/test/main", 0, "testpattern", 90, true), mk("/test/wide", 1, "testpattern", 270, false)]
}

static LENSES: OnceLock<Vec<Lens>> = OnceLock::new();

/// The lenses' order: the cameras on the back first and of those the one with the largest sensor
/// (the main camera), then the others the same way. libcamera lists cameras in the order their
/// drivers happened to load, which differs from start to start: without this the camera opened
/// first, and the lens numbers, changed with it (the wide-angle lens instead of the main one).
fn lens_order(j: &InfoJson) -> (u8, std::cmp::Reverse<u64>, String) {
    let side = match j.location {
        1 => 0,
        0 => 1,
        _ => 2,
    };
    (side, std::cmp::Reverse(j.pixel_array.0 as u64 * j.pixel_array.1 as u64), j.id.clone())
}

/// Every lens, read once (libcamera's camera list). With the test source, two made-up lenses:
/// libcamera isn't asked at all, so a test never touches the phone's cameras.
pub fn lenses() -> Vec<Lens> {
    LENSES
        .get_or_init(|| {
            if test_source() {
                return test_lenses();
            }
            let mut list: Vec<InfoJson> = ffi::info_json().and_then(|j| serde_json::from_str(&j).ok()).unwrap_or_default();
            list.sort_by_key(lens_order);
            let lenses: Vec<Lens> = list.into_iter().enumerate().map(|(i, j)| from_info(j, i)).collect();
            lenses
        })
        .clone()
}

pub fn mp(w: u32, h: u32) -> String {
    let m = w as f64 * h as f64 / 1e6;
    if m >= 10.0 { format!("{:.0} MP", m) } else { format!("{} MP", crate::i18n::one_decimal(m)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A phone's three cameras in each order libcamera may list them: always the main camera
    /// first (largest sensor on the back), then the wide-angle one, then the front camera.
    #[test]
    fn lens_order_is_stable() {
        let cams = [
            r#"{"id":"/base/soc@0/cci@ac16000/i2c-bus@1/camera@3d","model":"s5kkd1","location":0,"pixel_array":[6528,4896]}"#,
            r#"{"id":"/base/soc@0/cci@ac15000/i2c-bus@1/camera@36","model":"ov13b10","location":1,"pixel_array":[4208,3120]}"#,
            r#"{"id":"/base/soc@0/cci@ac15000/i2c-bus@0/camera@1a","model":"imx896","location":1,"pixel_array":[8192,6144]}"#,
        ];
        for order in [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]] {
            let mut list: Vec<InfoJson> = order.iter().map(|i| serde_json::from_str(cams[*i]).unwrap()).collect();
            list.sort_by_key(lens_order);
            let models: Vec<&str> = list.iter().map(|j| j.model.as_str()).collect();
            assert_eq!(models, ["imx896", "ov13b10", "s5kkd1"]);
        }
        // Without a known place (a USB camera) it comes last; equal sensors keep the order of their ids.
        let mut list: Vec<InfoJson> = [r#"{"id":"b","location":-1}"#, r#"{"id":"c","location":1}"#, r#"{"id":"a","location":1}"#].iter().map(|c| serde_json::from_str(c).unwrap()).collect();
        list.sort_by_key(lens_order);
        assert_eq!(list.iter().map(|j| j.id.as_str()).collect::<Vec<_>>(), ["a", "c", "b"]);
    }
}
