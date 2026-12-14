// SPDX-License-Identifier: GPL-3.0-only
//! A small little-endian TIFF writer (for EXIF in JPEGs and for DNG files), and the EXIF block
//! CameraCtrl puts in its JPEGs: orientation, camera, time, exposure. Never a location.

pub enum Val {
    Byte(Vec<u8>),
    Ascii(String),
    Short(Vec<u16>),
    Long(Vec<u32>),
    Rational(Vec<(u32, u32)>),
    SRational(Vec<(i32, i32)>),
    Undef(Vec<u8>),
}

impl Val {
    fn kind(&self) -> u16 {
        match self {
            Val::Byte(_) => 1,
            Val::Ascii(_) => 2,
            Val::Short(_) => 3,
            Val::Long(_) => 4,
            Val::Rational(_) => 5,
            Val::Undef(_) => 7,
            Val::SRational(_) => 10,
        }
    }
    fn bytes(&self) -> (u32, Vec<u8>) {
        let mut b = vec![];
        let count = match self {
            Val::Byte(v) | Val::Undef(v) => {
                b.extend_from_slice(v);
                v.len()
            }
            Val::Ascii(s) => {
                b.extend_from_slice(s.as_bytes());
                b.push(0);
                s.len() + 1
            }
            Val::Short(v) => {
                v.iter().for_each(|x| b.extend_from_slice(&x.to_le_bytes()));
                v.len()
            }
            Val::Long(v) => {
                v.iter().for_each(|x| b.extend_from_slice(&x.to_le_bytes()));
                v.len()
            }
            Val::Rational(v) => {
                v.iter().for_each(|(n, d)| {
                    b.extend_from_slice(&n.to_le_bytes());
                    b.extend_from_slice(&d.to_le_bytes());
                });
                v.len()
            }
            Val::SRational(v) => {
                v.iter().for_each(|(n, d)| {
                    b.extend_from_slice(&n.to_le_bytes());
                    b.extend_from_slice(&d.to_le_bytes());
                });
                v.len()
            }
        };
        (count as u32, b)
    }
}

/// One directory: (tag, value), written sorted by tag.
#[derive(Default)]
pub struct Ifd(pub Vec<(u16, Val)>);

impl Ifd {
    pub fn add(&mut self, tag: u16, v: Val) {
        self.0.retain(|(t, _)| *t != tag);
        self.0.push((tag, v));
    }
    /// Bytes this directory takes, its out-of-line values included.
    pub fn size(&self) -> u32 {
        let mut n = 2 + 12 * self.0.len() as u32 + 4;
        for (_, v) in &self.0 {
            let (_, b) = v.bytes();
            if b.len() > 4 {
                n += (b.len() as u32 + 1) & !1;
            }
        }
        n
    }
    /// Appends the directory, which starts at offset [at] from the TIFF header.
    pub fn write(&self, out: &mut Vec<u8>, at: u32, next: u32) {
        let mut entries: Vec<&(u16, Val)> = self.0.iter().collect();
        entries.sort_by_key(|(t, _)| *t);
        let mut data_at = at + 2 + 12 * entries.len() as u32 + 4;
        let mut data = vec![];
        out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
        for (tag, v) in entries {
            let (count, mut b) = v.bytes();
            out.extend_from_slice(&tag.to_le_bytes());
            out.extend_from_slice(&v.kind().to_le_bytes());
            out.extend_from_slice(&count.to_le_bytes());
            if b.len() <= 4 {
                b.resize(4, 0);
                out.extend_from_slice(&b);
            } else {
                out.extend_from_slice(&data_at.to_le_bytes());
                if b.len() % 2 == 1 {
                    b.push(0);
                }
                data_at += b.len() as u32;
                data.extend_from_slice(&b);
            }
        }
        out.extend_from_slice(&next.to_le_bytes());
        out.extend_from_slice(&data);
    }
}

pub fn header() -> Vec<u8> {
    vec![b'I', b'I', 42, 0, 8, 0, 0, 0]
}

/// What the EXIF block says about a photo.
#[derive(Clone, Default)]
pub struct PhotoInfo {
    pub orientation: u16,
    pub width: u32,
    pub height: u32,
    pub exposure_us: i64,
    pub iso: u32,
    pub flash: bool,
    /// Local time "YYYY:MM:DD HH:MM:SS" and its offset "+01:00".
    pub time: String,
    pub offset: String,
}

pub fn now_strings() -> (String, String) {
    let now = gtk::glib::DateTime::now_local().ok();
    let t = now.as_ref().and_then(|d| d.format("%Y:%m:%d %H:%M:%S").ok()).map(|s| s.to_string()).unwrap_or_default();
    let o = now.as_ref().and_then(|d| d.format("%:z").ok()).map(|s| s.to_string()).unwrap_or_default();
    (t, o)
}

/// The phone's make and model, from the device tree ("Fairphone 6"), as cameras write them.
pub fn make_model() -> (String, String) {
    let model = std::fs::read_to_string("/proc/device-tree/model").ok().map(|s| s.trim_matches(char::from(0)).trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "Linux phone".into());
    let make = model.split_whitespace().find(|w| !w.eq_ignore_ascii_case("the")).unwrap_or("").to_string();
    (make, model)
}

pub fn exposure_rational(us: i64) -> (u32, u32) {
    if us <= 0 {
        return (0, 1);
    }
    if us >= 1_000_000 { ((us / 1000) as u32, 1000) } else { (us as u32, 1_000_000) }
}

/// The APP1 segment (with its marker) for [i].
pub fn app1(i: &PhotoInfo) -> Vec<u8> {
    let (make, model) = make_model();
    let mut ifd0 = Ifd::default();
    ifd0.add(0x010F, Val::Ascii(make));
    ifd0.add(0x0110, Val::Ascii(model));
    ifd0.add(0x0112, Val::Short(vec![i.orientation.max(1)]));
    ifd0.add(0x0131, Val::Ascii(format!("CameraCtrl {}", env!("CARGO_PKG_VERSION"))));
    ifd0.add(0x0132, Val::Ascii(i.time.clone()));
    ifd0.add(0x8769, Val::Long(vec![0]));
    let mut exif = Ifd::default();
    if i.exposure_us > 0 {
        exif.add(0x829A, Val::Rational(vec![exposure_rational(i.exposure_us)]));
    }
    if i.iso > 0 {
        exif.add(0x8827, Val::Short(vec![i.iso.min(65535) as u16]));
    }
    exif.add(0x9000, Val::Undef(b"0232".to_vec()));
    exif.add(0x9003, Val::Ascii(i.time.clone()));
    exif.add(0x9004, Val::Ascii(i.time.clone()));
    if !i.offset.is_empty() {
        exif.add(0x9011, Val::Ascii(i.offset.clone()));
    }
    exif.add(0x9209, Val::Short(vec![if i.flash { 1 } else { 0 }]));
    exif.add(0xA002, Val::Long(vec![i.width]));
    exif.add(0xA003, Val::Long(vec![i.height]));
    let exif_at = 8 + ifd0.size();
    ifd0.add(0x8769, Val::Long(vec![exif_at]));
    let mut tiff = header();
    ifd0.write(&mut tiff, 8, 0);
    exif.write(&mut tiff, exif_at, 0);
    let mut seg = vec![0xFF, 0xE1];
    let len = (2 + 6 + tiff.len()) as u16;
    seg.extend_from_slice(&len.to_be_bytes());
    seg.extend_from_slice(b"Exif\0\0");
    seg.extend_from_slice(&tiff);
    seg
}

/// [jpeg] with its JFIF/EXIF header replaced by [app1].
pub fn with_exif(jpeg: &[u8], app1: &[u8]) -> Vec<u8> {
    if jpeg.len() < 4 || jpeg[0] != 0xFF || jpeg[1] != 0xD8 {
        return jpeg.to_vec();
    }
    let mut p = 2;
    // Drop the APP0 (JFIF) and APP1 segments the encoder wrote.
    while p + 4 <= jpeg.len() && jpeg[p] == 0xFF && (jpeg[p + 1] == 0xE0 || jpeg[p + 1] == 0xE1) {
        let len = u16::from_be_bytes([jpeg[p + 2], jpeg[p + 3]]) as usize;
        p += 2 + len;
    }
    let mut out = Vec::with_capacity(jpeg.len() + app1.len());
    out.extend_from_slice(&jpeg[..2]);
    out.extend_from_slice(app1);
    out.extend_from_slice(&jpeg[p.min(jpeg.len())..]);
    out
}

/// The EXIF orientation of a JPEG (1 when it has none).
pub fn orientation_of(jpeg: &[u8]) -> u16 {
    let mut p = 2;
    while p + 4 <= jpeg.len() && jpeg[p] == 0xFF {
        let marker = jpeg[p + 1];
        let len = u16::from_be_bytes([jpeg[p + 2], jpeg[p + 3]]) as usize;
        if marker == 0xE1 && jpeg.get(p + 4..p + 10) == Some(b"Exif\0\0") {
            let t = &jpeg[p + 10..(p + 2 + len).min(jpeg.len())];
            if t.len() < 8 || &t[..2] != b"II" {
                return 1;
            }
            let ifd = u32::from_le_bytes([t[4], t[5], t[6], t[7]]) as usize;
            let n = t.get(ifd..ifd + 2).map(|b| u16::from_le_bytes([b[0], b[1]])).unwrap_or(0) as usize;
            for k in 0..n {
                let e = ifd + 2 + k * 12;
                let Some(b) = t.get(e..e + 12) else { break };
                if u16::from_le_bytes([b[0], b[1]]) == 0x0112 {
                    return u16::from_le_bytes([b[8], b[9]]);
                }
            }
            return 1;
        }
        if marker == 0xDA {
            break;
        }
        p += 2 + len;
    }
    1
}

/// EXIF orientation for an image that must be turned [cw] degrees clockwise to stand upright.
pub fn orientation_for(cw: i32) -> u16 {
    match cw.rem_euclid(360) {
        90 => 6,
        180 => 3,
        270 => 8,
        _ => 1,
    }
}

/// Degrees clockwise an image with EXIF orientation [o] must be turned to stand upright.
pub fn degrees_for(o: i32) -> i32 {
    match o {
        6 => 90,
        3 => 180,
        8 => 270,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exif_round_trip() {
        let i = PhotoInfo { orientation: 6, width: 4000, height: 3000, exposure_us: 10000, iso: 200, time: "2026:01:02 03:04:05".into(), ..Default::default() };
        let jpeg = [0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF, 0xDA, 0, 2, 0xFF, 0xD9];
        let out = with_exif(&jpeg, &app1(&i));
        assert_eq!(&out[..2], &[0xFF, 0xD8]);
        assert_eq!(orientation_of(&out), 6);
        assert!(out.ends_with(&[0xFF, 0xDA, 0, 2, 0xFF, 0xD9]));
    }
    #[test]
    fn rotations() {
        for d in [0, 90, 180, 270] {
            assert_eq!(degrees_for(orientation_for(d) as i32), d);
        }
    }
}
