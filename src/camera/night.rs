// SPDX-License-Identifier: GPL-3.0-only
//! Night mode (NightMerge.kt, NightJob.kt): a burst of frames, lined up with the first by a global
//! shift found on a brightness pyramid, and averaged where they agree with it (where something
//! moved, the first frame is used), which lowers the noise by about √frames.

/// One 8-bit plane (brightness), row by row.
pub struct Plane {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    pub dx: i32,
    pub dy: i32,
    pub error: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Preset {
    Handheld,
    Tripod,
}

impl Preset {
    pub fn from_name(n: &str) -> Preset {
        if n == "TRIPOD" { Preset::Tripod } else { Preset::Handheld }
    }
    pub fn frames(&self) -> usize {
        match self {
            Preset::Handheld => 6,
            Preset::Tripod => 8,
        }
    }
    /// The longest exposure for each frame (µs).
    pub fn max_frame_us(&self) -> i64 {
        match self {
            Preset::Handheld => 66_000,
            Preset::Tripod => 500_000,
        }
    }
    pub fn max_shift(&self) -> f64 {
        match self {
            Preset::Handheld => 0.08,
            Preset::Tripod => 0.02,
        }
    }
    pub fn max_error(&self) -> f64 {
        match self {
            Preset::Handheld => 28.0,
            Preset::Tripod => 22.0,
        }
    }
}

/// Exposure and ISO for each frame, from what auto exposure chose (NightExposure.plan): the same
/// brightness; handheld never longer than auto exposure did, tripod trades ISO for time.
pub fn plan(ae_us: i64, ae_iso: i32, iso_min: i32, iso_max: i32, us_min: i64, us_max: i64, p: Preset) -> (i64, i32) {
    let total = ae_us as f64 * ae_iso as f64;
    let cap = p.max_frame_us().min(us_max);
    let t = match p {
        Preset::Handheld => ae_us.min(cap),
        Preset::Tripod => ((total / iso_min as f64).min((cap as f64).max(ae_us as f64)) as i64).min(us_max),
    }
    // max/min, not clamp: a camera reporting min > max must not panic.
    .max(us_min)
    .min(us_max);
    let iso = ((total / t as f64).round() as i32).max(iso_min).min(iso_max);
    (t, iso)
}

/// Brightness (BT.601) of an RGBX frame.
pub fn luma(rgbx: &[u8], w: usize, h: usize, stride: usize) -> Plane {
    let mut data = vec![0u8; w * h];
    for y in 0..h {
        let row = &rgbx[y * stride..];
        let out = &mut data[y * w..(y + 1) * w];
        for x in 0..w {
            let p = &row[x * 4..x * 4 + 3];
            out[x] = ((p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8) as u8;
        }
    }
    Plane { w, h, data }
}

pub fn downscale(src: &Plane, f: usize) -> Plane {
    let w = (src.w / f).max(1);
    let h = (src.h / f).max(1);
    let mut out = vec![0u8; w * h];
    let area = (f * f) as u32;
    for y in 0..h {
        for x in 0..w {
            let mut s = 0u32;
            for j in 0..f {
                let i = (y * f + j) * src.w + x * f;
                for k in 0..f {
                    s += src.data[i + k] as u32;
                }
            }
            out[y * w + x] = ((s + area / 2) / area) as u8;
        }
    }
    Plane { w, h, data: out }
}

pub fn pyramid(src: Plane, min_side: usize) -> Vec<Plane> {
    let mut levels = vec![src];
    loop {
        let l = levels.last().unwrap();
        if l.w.min(l.h) / 2 < min_side {
            break;
        }
        let next = downscale(l, 2);
        levels.push(next);
    }
    levels
}

pub fn mean_abs_diff(r: &Plane, i: &Plane, dx: i32, dy: i32, step: usize) -> f64 {
    let w = r.w.min(i.w) as i32;
    let h = r.h.min(i.h) as i32;
    let (xs, xe) = (0.max(-dx), w.min(w - dx));
    let (ys, ye) = (0.max(-dy), h.min(h - dy));
    if xe - xs < 2 || ye - ys < 2 {
        return f64::MAX;
    }
    if (xe - xs) as i64 * (ye - ys) as i64 * 4 < w as i64 * h as i64 {
        return f64::MAX;
    }
    let (mut sum, mut n) = (0u64, 0u64);
    let mut y = ys;
    while y < ye {
        let ro = (y as usize) * r.w;
        let io = ((y + dy) as usize) * i.w;
        let mut x = xs;
        while x < xe {
            sum += (r.data[ro + x as usize] as i32 - i.data[io + (x + dx) as usize] as i32).unsigned_abs() as u64;
            n += 1;
            x += step as i32;
        }
        y += step as i32;
    }
    if n == 0 { f64::MAX } else { sum as f64 / n as f64 }
}

/// Global shift of [img] against [r], coarse to fine (Align.estimate).
pub fn estimate(r: &[Plane], img: &[Plane], max_shift: f64, max_samples: usize) -> Shift {
    let top = r.len().min(img.len()) - 1;
    let (mut dx, mut dy, mut err) = (0i32, 0i32, f64::MAX);
    for level in (0..=top).rev() {
        let (a, b) = (&r[level], &img[level]);
        let radius = if level == top { ((a.w as f64 * max_shift).ceil() as i32).max(1) } else { 2 };
        if level != top {
            dx *= 2;
            dy *= 2;
        }
        let step = ((a.w as f64 * a.h as f64 / max_samples as f64).sqrt().ceil() as usize).max(1);
        let (mut best, mut bx, mut by) = (f64::MAX, dx, dy);
        for sy in -radius..=radius {
            for sx in -radius..=radius {
                let e = mean_abs_diff(a, b, dx + sx, dy + sy, step);
                if e < best || (e == best && (dx + sx).abs() + (dy + sy).abs() < bx.abs() + by.abs()) {
                    best = e;
                    bx = dx + sx;
                    by = dy + sy;
                }
            }
        }
        dx = bx;
        dy = by;
        err = best;
    }
    Shift { dx, dy, error: err }
}

/// The ghost threshold for a frame aligned with mean difference [error].
pub fn threshold_for(error: f64) -> i32 {
    ((error * 3.0).round() as i32).clamp(16, 80)
}

/// Reference-guided average of RGB frames (Merger).
pub struct Merger {
    w: usize,
    h: usize,
    reference: Vec<u8>,
    sum: Vec<u16>,
    pub count: u32,
}

impl Merger {
    pub fn new(rgbx: &[u8], w: usize, h: usize, stride: usize) -> Merger {
        let mut reference = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let s = y * stride + x * 4;
                let d = (y * w + x) * 3;
                reference[d..d + 3].copy_from_slice(&rgbx[s..s + 3]);
            }
        }
        let sum = reference.iter().map(|v| *v as u16).collect();
        Merger { w, h, reference, sum, count: 1 }
    }

    /// Adds [rgbx] moved by [s]; channels further than [threshold] from the reference count as the reference.
    pub fn add(&mut self, rgbx: &[u8], stride: usize, s: Shift, threshold: i32) {
        let (w, h) = (self.w, self.h);
        for y in 0..h {
            let sy = (y as i32 + s.dy).clamp(0, h as i32 - 1) as usize;
            let src = &rgbx[sy * stride..];
            for x in 0..w {
                let sx = (x as i32 + s.dx).clamp(0, w as i32 - 1) as usize;
                let d = (y * w + x) * 3;
                for c in 0..3 {
                    let r = self.reference[d + c] as i32;
                    let v = src[sx * 4 + c] as i32;
                    self.sum[d + c] += if (v - r).abs() > threshold { r as u16 } else { v as u16 };
                }
            }
        }
        self.count += 1;
    }

    /// The merged picture as RGB.
    pub fn rgb(&self) -> Vec<u8> {
        let n = self.count as u32;
        self.sum.iter().map(|v| ((*v as u32 + n / 2) / n) as u8).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn noise_plane(w: usize, h: usize, seed: u32) -> Plane {
        // Random blocks of a few sizes: structure at every pyramid level, nothing periodic.
        let hash = |a: u32, b: u32, k: u32| {
            let mut v = a.wrapping_mul(73856093) ^ b.wrapping_mul(19349663) ^ k.wrapping_mul(83492791) ^ seed;
            v ^= v >> 13;
            v = v.wrapping_mul(0x5bd1e995);
            (v ^ (v >> 15)) % 256
        };
        let data = (0..w * h)
            .map(|i| {
                let (x, y) = ((i % w) as u32, (i / w) as u32);
                ((hash(x / 16, y / 16, 1) + hash(x / 5, y / 5, 2) + hash(x, y, 3) / 4) / 3) as u8
            })
            .collect();
        Plane { w, h, data }
    }
    /// A camera that reports nonsense limits (min above max, zero) gets an exposure, not a panic.
    #[test]
    fn nonsense_limits_never_panic() {
        for p in [Preset::Handheld, Preset::Tripod] {
            let _ = plan(10_000, 100, 800, 100, 1_000_000, 10, p);
            let _ = plan(0, 0, 0, 0, 0, 0, p);
        }
        let _ = crate::camera::capture::bracket_plan(10_000, 100, 800, 100, 1_000_000, 10, &[-2, 0, 2]);
        let _ = crate::camera::capture::bracket_plan(0, 0, 0, 0, 0, 0, &[-2, 0, 2]);
    }

    #[test]
    fn finds_shift() {
        let base = noise_plane(300, 200, 1);
        let mut moved = vec![0u8; 300 * 200];
        for y in 0..200 {
            for x in 0..300 {
                let sx = (x as i32 - 5).clamp(0, 299) as usize;
                let sy = (y as i32 - 3).clamp(0, 199) as usize;
                moved[y * 300 + x] = base.data[sy * 300 + sx];
            }
        }
        let r = pyramid(base, 24);
        let i = pyramid(Plane { w: 300, h: 200, data: moved }, 24);
        let s = estimate(&r, &i, 0.06, 200_000);
        assert_eq!((s.dx, s.dy), (5, 3));
    }
    #[test]
    fn exposure_plan() {
        assert_eq!(plan(30_000, 800, 100, 6400, 40, 600_000, Preset::Handheld), (30_000, 800));
        let (t, iso) = plan(30_000, 800, 100, 6400, 40, 600_000, Preset::Tripod);
        assert_eq!(t, 240_000);
        assert_eq!(iso, 100);
    }
    #[test]
    fn merge_averages() {
        let a = vec![100u8, 100, 100, 0];
        let b = vec![110u8, 90, 100, 0];
        let mut m = Merger::new(&a, 1, 1, 4);
        m.add(&b, 4, Shift { dx: 0, dy: 0, error: 0.0 }, 20);
        assert_eq!(m.rgb(), vec![105, 95, 100]);
    }
}
