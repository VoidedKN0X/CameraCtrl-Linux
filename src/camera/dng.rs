// SPDX-License-Identifier: GPL-3.0-only
//! RAW → DNG (Saver.kt's DngCreator): the sensor's own Bayer data, unpacked to 16 bits, with
//! what a RAW editor needs to develop it: the colour filter layout, black and white levels, the
//! white balance as shot and a colour matrix from the camera's tuning.

use crate::camera::exif::{self, Ifd, Val};

pub struct RawShot<'a> {
    pub data: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub fourcc: u32,
    /// MIPI CSI-2 packed (libcamera's *_CSI2P formats: the fourcc with a modifier).
    pub packed: bool,
    /// Black level on the 16-bit scale libcamera uses (4096 = 64 at 10 bits); 0 = unknown.
    pub black16: i32,
    pub orientation: u16,
    pub exposure_us: i64,
    pub iso: u32,
    /// The sensor model, for UniqueCameraModel.
    pub sensor: String,
    /// The camera→sRGB matrix from the tuning (after white balance), when there is one.
    pub ccm: Option<[f32; 9]>,
    /// The white balance gains (red, blue) that go with [ccm].
    pub ccm_gains: Option<[f32; 2]>,
}

/// (bits, CFA order as R=0 G=1 B=2, packed) for a DRM fourcc of a Bayer format; [packed] is
/// the CSI-2 modifier libcamera puts on its *_CSI2P formats.
pub fn layout(fourcc: u32, packed: bool) -> Option<(u32, [u8; 4], bool)> {
    let b = fourcc.to_le_bytes();
    let code = std::str::from_utf8(&b).ok()?;
    let cfa = |c: char| -> Option<[u8; 4]> {
        Some(match c {
            'B' => [2, 1, 1, 0],
            'G' => [1, 2, 0, 1],
            'g' => [1, 0, 2, 1],
            'R' => [0, 1, 1, 2],
            _ => return None,
        })
    };
    // MIPI packed fourccs (pBAA, pBCC) and the unpacked ones, which libcamera also uses for
    // packed data with a modifier.
    if let Some(rest) = code.strip_prefix('p') {
        let c = rest.chars().next()?;
        return match &rest[1..] {
            "AA" => Some((10, cfa(c)?, true)),
            "CC" => Some((12, cfa(c)?, true)),
            _ => None,
        };
    }
    let (o, bits) = match code {
        "BG10" => ('B', 10),
        "GB10" => ('G', 10),
        "BA10" => ('g', 10),
        "RG10" => ('R', 10),
        "BG12" => ('B', 12),
        "GB12" => ('G', 12),
        "BA12" => ('g', 12),
        "RG12" => ('R', 12),
        "BYR2" => ('B', 16),
        "GB16" => ('G', 16),
        "GR16" => ('g', 16),
        "RG16" => ('R', 16),
        _ => return None,
    };
    Some((bits, cfa(o)?, packed && bits < 16))
}

/// The raw values as 16-bit samples (not scaled), row by row.
pub fn unpack(r: &RawShot, bits: u32, packed: bool) -> Vec<u16> {
    let (w, h, stride) = (r.width as usize, r.height as usize, r.stride as usize);
    let mut out = vec![0u16; w * h];
    for y in 0..h {
        let need = match (bits, packed) {
            (10, true) => w * 5 / 4,
            (12, true) => w * 3 / 2,
            _ => w * 2,
        };
        let Some(row) = r.data.get(y * stride..y * stride + need) else { break };
        let dst = &mut out[y * w..(y + 1) * w];
        match (bits, packed) {
            (10, true) => {
                for g in 0..w / 4 {
                    let s = &row[g * 5..g * 5 + 5];
                    let lo = s[4] as u16;
                    dst[g * 4] = ((s[0] as u16) << 2) | (lo & 3);
                    dst[g * 4 + 1] = ((s[1] as u16) << 2) | ((lo >> 2) & 3);
                    dst[g * 4 + 2] = ((s[2] as u16) << 2) | ((lo >> 4) & 3);
                    dst[g * 4 + 3] = ((s[3] as u16) << 2) | ((lo >> 6) & 3);
                }
            }
            (12, true) => {
                for g in 0..w / 2 {
                    let s = &row[g * 3..g * 3 + 3];
                    dst[g * 2] = ((s[0] as u16) << 4) | (s[2] as u16 & 0xF);
                    dst[g * 2 + 1] = ((s[1] as u16) << 4) | (s[2] as u16 >> 4);
                }
            }
            _ => {
                for x in 0..w {
                    dst[x] = u16::from_le_bytes([row[x * 2], row[x * 2 + 1]]);
                }
            }
        }
    }
    out
}

fn mul(a: &[f64; 9], b: &[f64; 9]) -> [f64; 9] {
    let mut o = [0.0; 9];
    for r in 0..3 {
        for c in 0..3 {
            o[r * 3 + c] = (0..3).map(|k| a[r * 3 + k] * b[k * 3 + c]).sum();
        }
    }
    o
}

fn inverse(m: &[f64; 9]) -> Option<[f64; 9]> {
    let det = m[0] * (m[4] * m[8] - m[5] * m[7]) - m[1] * (m[3] * m[8] - m[5] * m[6]) + m[2] * (m[3] * m[7] - m[4] * m[6]);
    if det.abs() < 1e-12 {
        return None;
    }
    let d = 1.0 / det;
    Some([
        (m[4] * m[8] - m[5] * m[7]) * d,
        (m[2] * m[7] - m[1] * m[8]) * d,
        (m[1] * m[5] - m[2] * m[4]) * d,
        (m[5] * m[6] - m[3] * m[8]) * d,
        (m[0] * m[8] - m[2] * m[6]) * d,
        (m[2] * m[3] - m[0] * m[5]) * d,
        (m[3] * m[7] - m[4] * m[6]) * d,
        (m[1] * m[6] - m[0] * m[7]) * d,
        (m[0] * m[4] - m[1] * m[3]) * d,
    ])
}

/// linear sRGB (D65) → XYZ.
const SRGB_TO_XYZ: [f64; 9] = [0.4124, 0.3576, 0.1805, 0.2126, 0.7152, 0.0722, 0.0193, 0.1192, 0.9505];

/// DNG ColorMatrix1 (XYZ → camera), from camera→sRGB [ccm] used after white balance [gains].
fn color_matrix(ccm: Option<[f32; 9]>, gains: Option<[f32; 2]>) -> [f64; 9] {
    let c: [f64; 9] = ccm.map(|m| m.map(|v| v as f64)).unwrap_or([1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0]);
    let g = gains.unwrap_or([1.0, 1.0]);
    let d = [g[0] as f64, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, g[1] as f64];
    let cam_to_xyz = mul(&SRGB_TO_XYZ, &mul(&c, &d));
    let mut m = inverse(&cam_to_xyz).unwrap_or_else(|| inverse(&SRGB_TO_XYZ).unwrap());
    // Scaled so that D65 white maps to a camera value of at most 1.
    let white = [0.9505, 1.0, 1.089];
    let cam: Vec<f64> = (0..3).map(|r| (0..3).map(|k| m[r * 3 + k] * white[k]).sum()).collect();
    let mx = cam.iter().cloned().fold(0.0, f64::max);
    if mx > 0.0 {
        m.iter_mut().for_each(|v| *v /= mx);
    }
    m
}

/// The white balance as shot, from the picture itself (grey world on the Bayer data):
/// the camera's response to neutral grey, green = 1.
fn neutral(px: &[u16], w: usize, h: usize, cfa: [u8; 4], black: f64) -> [f64; 3] {
    let mut sum = [0f64; 3];
    let mut n = [0f64; 3];
    let step = 4;
    for y in (0..h).step_by(step) {
        for x in (0..w).step_by(step) {
            for (dy, dx) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
                let (yy, xx) = (y + dy, x + dx);
                if yy >= h || xx >= w {
                    continue;
                }
                let c = cfa[((yy & 1) << 1) | (xx & 1)] as usize;
                sum[c] += (px[yy * w + xx] as f64 - black).max(0.0);
                n[c] += 1.0;
            }
        }
    }
    let avg: Vec<f64> = (0..3).map(|c| if n[c] > 0.0 { sum[c] / n[c] } else { 0.0 }).collect();
    if avg[1] <= 0.0 || avg[0] <= 0.0 || avg[2] <= 0.0 {
        return [1.0, 1.0, 1.0];
    }
    [avg[0] / avg[1], 1.0, avg[2] / avg[1]]
}

fn srational(v: f64) -> (i32, i32) {
    ((v * 10000.0).round() as i32, 10000)
}

fn rational(v: f64) -> (u32, u32) {
    ((v.max(0.0) * 10000.0).round() as u32, 10000)
}

/// The DNG file for [r]; None for a layout CameraCtrl can't read.
pub fn encode(r: &RawShot) -> Option<Vec<u8>> {
    let (bits, cfa, packed) = layout(r.fourcc, r.packed)?;
    let px = unpack(r, bits, packed);
    let (w, h) = (r.width, r.height);
    let black = if r.black16 > 0 { (r.black16 as f64) / (1 << (16 - bits.min(16))) as f64 } else { 0.0 };
    let white = ((1u32 << bits) - 1) as f64;
    let n = neutral(&px, w as usize, h as usize, cfa, black);
    let cm = color_matrix(r.ccm, r.ccm_gains);
    let (make, model) = exif::make_model();
    let (time, _) = exif::now_strings();
    let mut ifd = Ifd::default();
    ifd.add(0x00FE, Val::Long(vec![0]));
    ifd.add(0x0100, Val::Long(vec![w]));
    ifd.add(0x0101, Val::Long(vec![h]));
    ifd.add(0x0102, Val::Short(vec![16]));
    ifd.add(0x0103, Val::Short(vec![1]));
    ifd.add(0x0106, Val::Short(vec![32803]));
    ifd.add(0x010F, Val::Ascii(make));
    ifd.add(0x0110, Val::Ascii(model.clone()));
    ifd.add(0x0111, Val::Long(vec![0]));
    ifd.add(0x0112, Val::Short(vec![r.orientation.max(1)]));
    ifd.add(0x0115, Val::Short(vec![1]));
    ifd.add(0x0116, Val::Long(vec![h]));
    ifd.add(0x0117, Val::Long(vec![w * h * 2]));
    ifd.add(0x011C, Val::Short(vec![1]));
    ifd.add(0x0131, Val::Ascii(format!("CameraCtrl {}", env!("CARGO_PKG_VERSION"))));
    ifd.add(0x0132, Val::Ascii(time.clone()));
    ifd.add(0x828D, Val::Short(vec![2, 2]));
    ifd.add(0x828E, Val::Byte(cfa.to_vec()));
    if r.exposure_us > 0 {
        ifd.add(0x829A, Val::Rational(vec![exif::exposure_rational(r.exposure_us)]));
    }
    if r.iso > 0 {
        ifd.add(0x8827, Val::Short(vec![r.iso.min(65535) as u16]));
    }
    ifd.add(0x9003, Val::Ascii(time));
    ifd.add(0xC612, Val::Byte(vec![1, 4, 0, 0]));
    ifd.add(0xC613, Val::Byte(vec![1, 1, 0, 0]));
    ifd.add(0xC614, Val::Ascii(format!("{model} {}", r.sensor)));
    ifd.add(0xC61A, Val::Rational(vec![rational(black)]));
    ifd.add(0xC61D, Val::Long(vec![white as u32]));
    ifd.add(0xC621, Val::SRational(cm.iter().map(|v| srational(*v)).collect()));
    ifd.add(0xC628, Val::Rational(n.iter().map(|v| rational(*v)).collect()));
    ifd.add(0xC65A, Val::Short(vec![21]));
    let strip_at = 8 + ifd.size();
    ifd.add(0x0111, Val::Long(vec![strip_at]));
    let mut out = exif::header();
    out.reserve((w * h * 2) as usize + 4096);
    ifd.write(&mut out, 8, 0);
    for v in px {
        out.extend_from_slice(&v.to_le_bytes());
    }
    Some(out)
}

/// The tuning's colour matrices by temperature (libcamera soft ISP: Ccm ccms), for the DNG.
pub fn tuning_ccm(model: &str) -> Vec<(f32, [f32; 9])> {
    let mut dirs = vec![];
    if let Ok(d) = std::env::var("LIBCAMERA_IPA_CONFIG_PATH") {
        dirs.extend(d.split(':').map(|s| format!("{s}/softisp")));
    }
    dirs.push("/etc/libcamera/ipa/softisp".into());
    dirs.push("/usr/share/libcamera/ipa/softisp".into());
    let Some(text) = dirs.iter().find_map(|d| std::fs::read_to_string(format!("{d}/{model}.yaml")).ok()) else { return vec![] };
    let mut out = vec![];
    let mut ct: Option<f32> = None;
    let mut nums: Vec<f32> = vec![];
    let mut in_ccm = false;
    for line in text.lines() {
        let l = line.split('#').next().unwrap_or("").trim();
        if let Some(v) = l.strip_prefix("- ct:") {
            ct = v.trim().parse().ok();
            in_ccm = false;
            nums.clear();
            continue;
        }
        if let Some(v) = l.strip_prefix("ccm:") {
            in_ccm = true;
            nums.clear();
            let v = v.trim().trim_start_matches('[');
            nums.extend(v.trim_end_matches(']').split(',').filter_map(|x| x.trim().parse::<f32>().ok()));
            if v.contains(']') {
                in_ccm = false;
            }
        } else if in_ccm {
            nums.extend(l.trim_end_matches(']').split(',').filter_map(|x| x.trim().parse::<f32>().ok()));
            if l.contains(']') {
                in_ccm = false;
            }
        }
        if !in_ccm && nums.len() == 9 {
            if let Some(c) = ct {
                let mut m = [0f32; 9];
                m.copy_from_slice(&nums);
                out.push((c, m));
            }
            nums.clear();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unpack_raw10() {
        // 4 pixels: 0x3FF, 0x000, 0x155, 0x2AA
        let data = [0xFF, 0x00, 0x55, 0xAA, 0b10_01_00_11];
        let r = RawShot { data: &data, width: 4, height: 1, stride: 5, fourcc: u32::from_le_bytes(*b"BG10"), packed: true, black16: 0, orientation: 1, exposure_us: 0, iso: 0, sensor: String::new(), ccm: None, ccm_gains: None };
        assert_eq!(unpack(&r, 10, true), vec![0x3FF, 0x000, 0x155, 0x2AA]);
        assert_eq!(layout(u32::from_le_bytes(*b"pBAA"), false), Some((10, [2, 1, 1, 0], true)));
        assert_eq!(layout(u32::from_le_bytes(*b"BA10"), true), Some((10, [1, 0, 2, 1], true)));
        assert_eq!(layout(u32::from_le_bytes(*b"BG10"), false), Some((10, [2, 1, 1, 0], false)));
    }
    #[test]
    fn dng_header() {
        let data = vec![0u8; 5 * 2];
        let r = RawShot { data: &data, width: 4, height: 2, stride: 5, fourcc: u32::from_le_bytes(*b"BG10"), packed: true, black16: 4096, orientation: 8, exposure_us: 10000, iso: 100, sensor: "x".into(), ccm: None, ccm_gains: None };
        let d = encode(&r).unwrap();
        assert_eq!(&d[..4], b"II*\0");
        assert!(d.len() > 16);
    }
}
