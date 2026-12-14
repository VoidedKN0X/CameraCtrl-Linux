// SPDX-License-Identifier: GPL-3.0-only
//! Frame helpers and the viewfinder aids (Assist.kt): a smaller copy of a frame, a brightness
//! histogram and focus peaking, worked out from the viewfinder picture a few times a second.

/// A frame kept in memory: RGBX rows with no padding.
#[derive(Clone)]
pub struct Rgbx {
    pub data: Vec<u8>,
    pub w: u32,
    pub h: u32,
}

/// Every [f]th pixel of every [f]th row (nearest neighbour), as RGBX with no padding.
pub fn subsample(src: &[u8], w: u32, h: u32, stride: u32, f: u32) -> Rgbx {
    let f = f.max(1);
    let (ow, oh) = (w / f, h / f);
    let mut data = vec![0u8; (ow * oh * 4) as usize];
    for y in 0..oh as usize {
        let srow = y * f as usize * stride as usize;
        let drow = y * ow as usize * 4;
        if f == 1 {
            let n = (ow * 4) as usize;
            if let Some(s) = src.get(srow..srow + n) {
                data[drow..drow + n].copy_from_slice(s);
            }
            continue;
        }
        for x in 0..ow as usize {
            let s = srow + x * f as usize * 4;
            if let Some(p) = src.get(s..s + 4) {
                data[drow + x * 4..drow + x * 4 + 4].copy_from_slice(p);
            }
        }
    }
    Rgbx { data, w: ow, h: oh }
}

pub fn luma_px(p: &[u8]) -> u32 {
    (p[0] as u32 * 77 + p[1] as u32 * 150 + p[2] as u32 * 29) >> 8
}

/// Brightness of a frame at about [width] pixels wide (for scanning and the aids).
pub fn luma_small(f: &Rgbx, width: u32) -> (Vec<u8>, u32, u32) {
    let step = (f.w / width.max(1)).max(1);
    let (w, h) = (f.w / step, f.h / step);
    let mut out = vec![0u8; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let i = (((y * step) * f.w + x * step) * 4) as usize;
            out[(y * w + x) as usize] = luma_px(&f.data[i..i + 3]) as u8;
        }
    }
    (out, w, h)
}

/// A 64-bin brightness histogram, darkest first.
pub fn histogram(l: &[u8]) -> Vec<u32> {
    let mut out = vec![0u32; 64];
    for v in l {
        out[(*v as usize) * 64 / 256] += 1;
    }
    out
}

/// Edges weaker than this are never marked.
pub const MIN_EDGE: i32 = 48;

/// Focus peaking: an RGBA mask of [w]×[h] with the sharpest edges (the top 4 %, and never weak
/// ones) in [color], everything else transparent.
pub fn peaking(l: &[u8], w: usize, h: usize, color: [u8; 3]) -> Vec<u8> {
    let mut out = vec![0u8; w * h * 4];
    if w < 3 || h < 3 {
        return out;
    }
    let mut mag = vec![0i32; w * h];
    let mut counts = vec![0u32; 511];
    for y in 1..h - 1 {
        for x in 1..w - 1 {
            let i = y * w + x;
            let m = (l[i + 1] as i32 - l[i - 1] as i32).abs() + (l[i + w] as i32 - l[i - w] as i32).abs();
            mag[i] = m;
            counts[m as usize] += 1;
        }
    }
    let total = ((w - 2) * (h - 2)) as i64;
    let mut left = total * 4 / 100;
    let mut threshold = 510i32;
    while threshold > 0 && left > 0 {
        left -= counts[threshold as usize] as i64;
        threshold -= 1;
    }
    let threshold = (threshold + 1).max(MIN_EDGE);
    for (i, m) in mag.iter().enumerate() {
        if *m >= threshold {
            out[i * 4..i * 4 + 4].copy_from_slice(&[color[0], color[1], color[2], 255]);
        }
    }
    out
}

/// RGB (3 bytes per pixel) turned [cw] degrees clockwise, and cropped to the middle 1/[zoom].
pub fn crop_rotate_rgb(src: &[u8], w: usize, h: usize, zoom: f32, cw: i32) -> (Vec<u8>, usize, usize) {
    let z = zoom.max(1.0);
    let cwid = ((w as f32 / z) as usize).max(1) & !1;
    let chei = ((h as f32 / z) as usize).max(1) & !1;
    let (x0, y0) = ((w - cwid) / 2, (h - chei) / 2);
    let (ow, oh) = if cw % 180 == 0 { (cwid, chei) } else { (chei, cwid) };
    let mut out = vec![0u8; ow * oh * 3];
    for y in 0..chei {
        let srow = (y0 + y) * w;
        for x in 0..cwid {
            let s = (srow + x0 + x) * 3;
            let (dx, dy) = match cw.rem_euclid(360) {
                90 => (chei - 1 - y, x),
                180 => (cwid - 1 - x, chei - 1 - y),
                270 => (y, cwid - 1 - x),
                _ => (x, y),
            };
            let d = (dy * ow + dx) * 3;
            out[d..d + 3].copy_from_slice(&src[s..s + 3]);
        }
    }
    (out, ow, oh)
}

/// RGBX rows (with [stride]) as tightly packed RGB, cropped to the middle 1/[zoom].
pub fn rgb_of(src: &[u8], w: u32, h: u32, stride: u32, zoom: f32) -> (Vec<u8>, u32, u32) {
    let z = zoom.max(1.0);
    let cw = (((w as f32 / z) as u32).max(2)) & !1;
    let ch = (((h as f32 / z) as u32).max(2)) & !1;
    let (x0, y0) = ((w - cw) / 2, (h - ch) / 2);
    let mut out = vec![0u8; (cw * ch * 3) as usize];
    for y in 0..ch as usize {
        let s = (y0 as usize + y) * stride as usize + x0 as usize * 4;
        let row = &src[s..s + cw as usize * 4];
        let d = &mut out[y * cw as usize * 3..(y + 1) * cw as usize * 3];
        for (o, p) in d.chunks_exact_mut(3).zip(row.chunks_exact(4)) {
            o.copy_from_slice(&p[..3]);
        }
    }
    (out, cw, ch)
}

/// JPEG bytes for RGB pixels (gdk-pixbuf's encoder).
pub fn encode_jpeg(rgb: Vec<u8>, w: u32, h: u32, quality: u32) -> Option<Vec<u8>> {
    let bytes = gtk::glib::Bytes::from_owned(rgb);
    let pb = gtk::gdk_pixbuf::Pixbuf::from_bytes(&bytes, gtk::gdk_pixbuf::Colorspace::Rgb, false, 8, w as i32, h as i32, (w * 3) as i32);
    pb.save_to_bufferv("jpeg", &[("quality", &quality.to_string())]).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hist_and_peaking() {
        let l: Vec<u8> = (0..100).map(|i| if i % 10 < 5 { 0 } else { 255 }).collect();
        let h = histogram(&l);
        assert_eq!(h[0], 50);
        assert_eq!(h[63], 50);
        let p = peaking(&l, 10, 10, [1, 2, 3]);
        assert!(p.chunks(4).any(|px| px[3] == 255));
    }
    #[test]
    fn rotate() {
        // 2x1 RGB: A B -> turned 90° clockwise it stands as A over B.
        let src = vec![1, 1, 1, 2, 2, 2, 3, 3, 3, 4, 4, 4];
        let (o, w, h) = crop_rotate_rgb(&src, 2, 2, 1.0, 90);
        assert_eq!((w, h), (2, 2));
        assert_eq!(o, vec![3, 3, 3, 1, 1, 1, 4, 4, 4, 2, 2, 2]);
    }
}
