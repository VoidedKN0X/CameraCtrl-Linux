// SPDX-License-Identifier: GPL-3.0-only
//! Taking pictures apart from the camera (Saver.kt, Bracket.kt): the exposure plan for
//! bracketing, and turning a captured frame into a JPEG (with EXIF) and a DNG in Pictures/CameraCtrl.

use std::path::PathBuf;

use crate::camera::{dng, exif, ffi, frames};
use crate::data::paths;

/// A frame copied out of the camera for saving.
pub struct Grabbed {
    pub rgbx: Vec<u8>,
    pub w: u32,
    pub h: u32,
    pub stride: u32,
    pub raw: Option<RawCopy>,
    pub meta: ffi::Meta,
}

pub struct RawCopy {
    pub data: Vec<u8>,
    pub w: u32,
    pub h: u32,
    pub stride: u32,
    pub fourcc: u32,
    pub packed: bool,
}

/// The longest exposure a bracketed shot gets by itself before ISO is raised instead.
pub const MAX_HANDHELD_US: i64 = 250_000;

/// The EV offsets in the order they're taken: normal first, then darker and lighter in turn.
pub fn bracket_evs(shots: u32, step: i32) -> Vec<i32> {
    let mut v = vec![0];
    for k in 1..=(shots / 2) as i32 {
        v.push(-k * step);
        v.push(k * step);
    }
    v
}

/// Exposure (µs) and ISO for each EV offset (Bracket.plan): the shutter changes first, ISO makes
/// up the rest.
pub fn bracket_plan(base_us: i64, base_iso: i32, iso_min: i32, iso_max: i32, us_min: i64, us_max: i64, evs: &[i32]) -> Vec<(i64, i32)> {
    let cap = us_max.min(base_us.max(MAX_HANDHELD_US));
    evs.iter()
        .map(|ev| {
            let factor = 2f64.powi(*ev);
            let target = base_us as f64 * base_iso as f64 * factor;
            let ns = ((base_us as f64 * factor).round() as i64).max(us_min).min(cap);
            let iso = ((target / ns as f64).round() as i32).max(iso_min).min(iso_max);
            let ns = ((target / iso as f64).round() as i64).max(us_min).min(cap);
            (ns, iso)
        })
        .collect()
}

/// What to save of one frame.
pub struct SaveSpec {
    pub jpeg: bool,
    pub raw: bool,
    pub quality: u32,
    pub zoom: f32,
    /// EXIF orientation for the files.
    pub orientation: u16,
    pub flash: bool,
    pub name: String,
    pub sensor: String,
    pub ccm: Option<[f32; 9]>,
    pub ccm_gains: Option<[f32; 2]>,
}

pub fn info(spec: &SaveSpec, w: u32, h: u32, meta: &ffi::Meta) -> exif::PhotoInfo {
    let (time, offset) = exif::now_strings();
    exif::PhotoInfo {
        orientation: spec.orientation,
        width: w,
        height: h,
        exposure_us: meta.exposure_us as i64,
        iso: (meta.gain * 100.0).round().max(0.0) as u32,
        flash: spec.flash,
        time,
        offset,
    }
}

/// A finished JPEG of [g] (cropped for the zoom), with EXIF.
pub fn jpeg_bytes(g: &Grabbed, spec: &SaveSpec) -> Option<Vec<u8>> {
    let (rgb, w, h) = frames::rgb_of(&g.rgbx, g.w, g.h, g.stride, spec.zoom);
    let jpeg = frames::encode_jpeg(rgb, w, h, spec.quality)?;
    Some(exif::with_exif(&jpeg, &exif::app1(&info(spec, w, h, &g.meta))))
}

/// Saves [g] as asked; returns the files written (the JPEG first).
pub fn save(g: &Grabbed, spec: &SaveSpec) -> Vec<PathBuf> {
    let dir = paths::photos_dir();
    let mut out = vec![];
    if spec.jpeg {
        if let Some(bytes) = jpeg_bytes(g, spec) {
            let p = paths::unique(&dir, &spec.name, ".jpg");
            if paths::write_atomic(&p, &bytes).is_ok() {
                out.push(p);
            }
        }
    }
    if spec.raw {
        if let Some(r) = &g.raw {
            let shot = dng::RawShot {
                data: &r.data,
                width: r.w,
                height: r.h,
                stride: r.stride,
                fourcc: r.fourcc,
                packed: r.packed,
                black16: if g.meta.have & ffi::HAVE_BLACK != 0 { g.meta.black_levels[0] } else { 0 },
                orientation: spec.orientation,
                exposure_us: g.meta.exposure_us as i64,
                iso: (g.meta.gain * 100.0).round().max(0.0) as u32,
                sensor: spec.sensor.clone(),
                ccm: spec.ccm,
                ccm_gains: spec.ccm_gains,
                preview: dng::preview_of(&g.rgbx, g.w, g.h, g.stride),
            };
            if let Some(bytes) = dng::encode(&shot) {
                let p = paths::unique(&dir, &spec.name, ".dng");
                if paths::write_atomic(&p, &bytes).is_ok() {
                    out.push(p);
                }
            }
        }
    }
    out
}

/// Saves a merged night picture (RGB) as a JPEG.
pub fn save_rgb(rgb: Vec<u8>, w: u32, h: u32, spec: &SaveSpec, meta: &ffi::Meta) -> Option<PathBuf> {
    let jpeg = frames::encode_jpeg(rgb, w, h, spec.quality)?;
    let bytes = exif::with_exif(&jpeg, &exif::app1(&info(spec, w, h, meta)));
    let p = paths::unique(&paths::photos_dir(), &spec.name, ".jpg");
    paths::write_atomic(&p, &bytes).ok().map(|_| p)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bracket() {
        assert_eq!(bracket_evs(3, 1), vec![0, -1, 1]);
        assert_eq!(bracket_evs(5, 1), vec![0, -1, 1, -2, 2]);
        let p = bracket_plan(10_000, 100, 100, 6400, 50, 600_000, &[0, -1, 1]);
        assert_eq!(p, vec![(10_000, 100), (5_000, 100), (20_000, 100)]);
        // Past a quarter second ISO takes over.
        let p = bracket_plan(200_000, 100, 100, 6400, 50, 600_000, &[2]);
        assert_eq!(p[0], (250_000, 320));
    }
}
