// SPDX-License-Identifier: GPL-3.0-only
//! The libcamera bridge (cpp/ccam.h), and a stand-in camera made of GStreamer's test patterns
//! (CAMERACTRL_TEST_SOURCE=videotestsrc) with the same shape, so every screen and the whole
//! save path can be tried without a camera picture of anyone's surroundings.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::{Arc, Mutex};

use gst::prelude::*;

#[repr(C)]
struct CImage {
    data: *const u8,
    len: usize,
    width: u32,
    height: u32,
    stride: u32,
    fourcc: u32,
    packed: u32,
}

pub const HAVE_EXPOSURE: u32 = 1 << 0;
pub const HAVE_GAIN: u32 = 1 << 1;
pub const HAVE_LENS: u32 = 1 << 2;
pub const HAVE_AF_STATE: u32 = 1 << 3;
pub const HAVE_CT: u32 = 1 << 4;
pub const HAVE_GAINS: u32 = 1 << 5;
pub const HAVE_BLACK: u32 = 1 << 9;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Meta {
    pub have: u32,
    pub sequence: u32,
    pub timestamp_ns: i64,
    pub exposure_us: i32,
    pub gain: f32,
    pub lens: f32,
    pub af_state: i32,
    pub colour_temp: i32,
    pub colour_gains: [f32; 2],
    pub ccm: [f32; 9],
    pub frame_duration_us: i64,
    pub lux: f32,
    pub black_levels: [i32; 4],
}

pub const SET_AE: u32 = 1 << 0;
pub const SET_EXPOSURE: u32 = 1 << 1;
pub const SET_GAIN: u32 = 1 << 2;
pub const SET_EV: u32 = 1 << 3;
pub const SET_AWB: u32 = 1 << 4;
pub const SET_GAINS: u32 = 1 << 5;
pub const SET_AF_MODE: u32 = 1 << 6;
pub const SET_LENS: u32 = 1 << 7;
pub const SET_AF_TRIGGER: u32 = 1 << 8;
pub const SET_DURATION: u32 = 1 << 9;

/// libcamera's AfState values.
pub const AF_IDLE: i32 = 0;
pub const AF_SCANNING: i32 = 1;
pub const AF_FOCUSED: i32 = 2;
pub const AF_FAILED: i32 = 3;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Controls {
    pub set: u32,
    pub ae: i32,
    pub exposure_us: i32,
    pub gain: f32,
    pub ev: f32,
    pub awb: i32,
    pub colour_gains: [f32; 2],
    pub af_mode: i32,
    pub lens: f32,
    pub af_trigger: i32,
    pub frame_duration_us: [i64; 2],
}

impl Controls {
    /// [other]'s values where it sets them.
    pub fn merge(&mut self, o: &Controls) {
        let s = o.set;
        if s & SET_AE != 0 {
            self.ae = o.ae;
        }
        if s & SET_EXPOSURE != 0 {
            self.exposure_us = o.exposure_us;
        }
        if s & SET_GAIN != 0 {
            self.gain = o.gain;
        }
        if s & SET_EV != 0 {
            self.ev = o.ev;
        }
        if s & SET_AWB != 0 {
            self.awb = o.awb;
        }
        if s & SET_GAINS != 0 {
            self.colour_gains = o.colour_gains;
        }
        if s & SET_AF_MODE != 0 {
            self.af_mode = o.af_mode;
        }
        if s & SET_LENS != 0 {
            self.lens = o.lens;
        }
        if s & SET_AF_TRIGGER != 0 {
            self.af_trigger = o.af_trigger;
        }
        if s & SET_DURATION != 0 {
            self.frame_duration_us = o.frame_duration_us;
        }
        self.set |= s & !SET_AF_TRIGGER;
    }
}

#[repr(C)]
struct CSession {
    _p: [u8; 0],
}

type FrameCb = extern "C" fn(*mut c_void, *const CImage, *const CImage, *const Meta);

unsafe extern "C" {
    fn ccam_info_json() -> *mut c_char;
    fn ccam_free(s: *mut c_char);
    fn ccam_open(id: *const c_char, w: u32, h: u32, raw: c_int, initial: *const Controls, cb: FrameCb, user: *mut c_void, orientation: *mut c_int, err: *mut c_char, errlen: usize) -> *mut CSession;
    fn ccam_set(s: *mut CSession, c: *const Controls);
    fn ccam_close(s: *mut CSession);
    /// The bridge's rule for how much of a frame is read (cpp/ccam_bounds.h).
    #[cfg(test)]
    fn ccam_frame_len_checked(plane_offset: u64, plane_length: u64, map_len: u64, used: u64) -> usize;
}

/// One frame, lent to the frame handler for the length of the call.
pub struct Image<'a> {
    pub data: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub fourcc: u32,
    /// MIPI CSI-2 packed samples.
    pub packed: bool,
}

pub struct Frame<'a> {
    pub main: Option<Image<'a>>,
    pub raw: Option<Image<'a>>,
    pub meta: Meta,
}

pub type Handler = Box<dyn FnMut(&Frame) + Send>;

/// The cameras as libcamera describes them (JSON, see ccam_info_json); None without libcamera.
pub fn info_json() -> Option<String> {
    unsafe {
        let p = ccam_info_json();
        if p.is_null() {
            return None;
        }
        let s = CStr::from_ptr(p).to_string_lossy().to_string();
        ccam_free(p);
        Some(s)
    }
}

/// The bytes one row of pixels takes: 4 a pixel for the processed picture, and for the sensor's
/// Bayer data what its layout says (dng.rs). None for a format CameraCtrl doesn't read.
fn row_bytes(width: u32, fourcc: u32, packed: bool) -> Option<usize> {
    let w = width as usize;
    match crate::camera::dng::layout(fourcc, packed) {
        Some((10, _, true)) => Some(w.div_ceil(4) * 5),
        Some((12, _, true)) => Some(w.div_ceil(2) * 3),
        Some((bits, _, _)) => Some(w * if bits <= 8 { 1 } else { 2 }),
        // XBGR8888 and its kin.
        None => Some(w * 4),
    }
}

/// Whether [len] bytes hold [height] rows of [row] bytes, [stride] apart (the last row needn't
/// be padded to the stride).
fn holds(len: usize, width: u32, height: u32, stride: u32, row: usize) -> bool {
    let (h, stride) = (height as usize, stride as usize);
    if width == 0 || h == 0 || row == 0 || stride < row {
        return false;
    }
    stride.checked_mul(h - 1).and_then(|n| n.checked_add(row)).is_some_and(|need| len >= need)
}

extern "C" fn trampoline(user: *mut c_void, main: *const CImage, raw: *const CImage, meta: *const Meta) {
    unsafe {
        let h = &mut *(user as *mut Handler);
        let img = |p: *const CImage| -> Option<Image> {
            if p.is_null() {
                return None;
            }
            let c = &*p;
            if c.data.is_null() {
                return None;
            }
            // A frame shorter than its rows is never handed on (readers index by row).
            if !holds(c.len, c.width, c.height, c.stride, row_bytes(c.width, c.fourcc, c.packed != 0)?) {
                return None;
            }
            Some(Image { data: std::slice::from_raw_parts(c.data, c.len), width: c.width, height: c.height, stride: c.stride, fourcc: c.fourcc, packed: c.packed != 0 })
        };
        let f = Frame { main: img(main), raw: img(raw), meta: *meta };
        h(&f);
    }
}

enum Inner {
    Real(*mut CSession, *mut Handler),
    Test(Arc<Mutex<Controls>>, gst::Pipeline),
}

/// An open camera: frames go to the handler (on libcamera's thread) until it's dropped.
pub struct Session {
    inner: Inner,
    /// EXIF orientation (1..8) of the frames as they come.
    pub orientation: i32,
}

unsafe impl Send for Session {}

impl Session {
    pub fn open(id: &str, width: u32, height: u32, raw: bool, initial: &Controls, handler: Handler) -> Result<Session, String> {
        if crate::camera::test_source() {
            return open_test(id, width, height, raw, initial, handler);
        }
        let cid = CString::new(id).map_err(|_| "id".to_string())?;
        let user = Box::into_raw(Box::new(handler));
        let mut err = [0 as c_char; 256];
        let mut orientation: c_int = 1;
        let p = unsafe { ccam_open(cid.as_ptr(), width, height, raw as c_int, initial, trampoline, user as *mut c_void, &mut orientation, err.as_mut_ptr(), err.len()) };
        if p.is_null() {
            unsafe { drop(Box::from_raw(user)) };
            let msg = unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy().to_string();
            return Err(msg);
        }
        Ok(Session { inner: Inner::Real(p, user), orientation })
    }

    pub fn set(&self, c: &Controls) {
        match &self.inner {
            Inner::Real(p, _) => unsafe { ccam_set(*p, c) },
            Inner::Test(state, _) => {
                let mut s = state.lock().unwrap();
                s.merge(c);
                if c.set & SET_AF_TRIGGER != 0 {
                    s.af_trigger = 10 + c.af_trigger;
                }
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        match &self.inner {
            Inner::Real(p, user) => unsafe {
                ccam_close(*p);
                drop(Box::from_raw(*user));
            },
            Inner::Test(_, pipe) => {
                let _ = pipe.set_state(gst::State::Null);
            }
        }
    }
}

// ---------- The test pattern camera ----------

fn open_test(id: &str, width: u32, height: u32, raw: bool, initial: &Controls, mut handler: Handler) -> Result<Session, String> {
    let lens = crate::camera::lenses().into_iter().find(|l| l.id == id).ok_or("no such camera")?;
    let (w, h) = if width > 0 { (width, height) } else { (1280, 960) };
    let pattern = if lens.index == 0 { "smpte" } else { "ball" };
    // Big frames come slowly (as stills would); the viewfinder runs at 30 fps.
    let fps = if (w as u64) * (h as u64) > 4_000_000 { 5 } else { 30 };
    // CAMERACTRL_TEST_SOURCE=<picture file>: that (made-up) picture instead of the pattern, for screenshots.
    let still = crate::test_env("CAMERACTRL_TEST_SOURCE").ok().filter(|p| std::path::Path::new(p).is_file());
    let src = match &still {
        Some(p) => format!("filesrc location=\"{}\" ! decodebin ! videoconvert ! videoscale ! imagefreeze is-live=true", p.replace('"', "")),
        None => format!("videotestsrc pattern={pattern} is-live=true"),
    };
    let desc = format!("{src} ! videoconvert ! video/x-raw,format=RGBx,width={w},height={h},framerate={fps}/1 ! appsink name=sink max-buffers=2 drop=true sync=false");
    let pipe = gst::parse::launch(&desc).map_err(|e| e.to_string())?.downcast::<gst::Pipeline>().map_err(|_| "pipeline")?;
    let sink = pipe.by_name("sink").ok_or("sink")?.downcast::<gst_app::AppSink>().map_err(|_| "appsink")?;
    let mut st = Controls { ae: 1, awb: 1, af_mode: 2, lens: 0.0, gain: 1.0, exposure_us: 10_000, colour_gains: [2.0, 1.8], ..Default::default() };
    st.merge(initial);
    let state = Arc::new(Mutex::new(st));
    let raw_size = lens.raw_size().filter(|_| raw);
    let state2 = state.clone();
    let mut seq = 0u32;
    let mut rawbuf: Vec<u8> = vec![];
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |s| {
                let sample = s.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                let buf = sample.buffer().ok_or(gst::FlowError::Error)?;
                let map = buf.map_readable().map_err(|_| gst::FlowError::Error)?;
                let mut c = state2.lock().unwrap();
                let mut meta = Meta { have: HAVE_EXPOSURE | HAVE_GAIN | HAVE_AF_STATE | HAVE_CT | HAVE_GAINS | HAVE_BLACK, sequence: seq, timestamp_ns: gtk::glib::monotonic_time() * 1000, ..Default::default() };
                seq += 1;
                if c.ae != 0 {
                    meta.exposure_us = (10_000.0 * 2f32.powf(c.ev)) as i32;
                    meta.gain = 2.0;
                } else {
                    meta.exposure_us = c.exposure_us;
                    meta.gain = c.gain;
                }
                meta.colour_gains = if c.awb != 0 { [2.0, 1.8] } else { c.colour_gains };
                meta.colour_temp = 5000;
                meta.black_levels = [4096; 4];
                if lens.has_af {
                    meta.have |= HAVE_LENS;
                    // A trigger scans for a moment, then the lens settles in the middle.
                    if c.af_trigger >= 10 {
                        c.af_trigger -= 1;
                        meta.af_state = AF_SCANNING;
                        if c.af_trigger == 9 {
                            c.af_trigger = 0;
                        }
                    } else {
                        meta.af_state = if c.af_mode == 0 { AF_IDLE } else { AF_FOCUSED };
                    }
                    meta.lens = if c.af_mode == 0 { c.lens } else { 2.0 };
                }
                drop(c);
                let main = Image { data: &map, width: w, height: h, stride: w * 4, fourcc: u32::from_le_bytes(*b"XB24"), packed: false };
                let raw_img;
                let mut f = Frame { main: Some(main), raw: None, meta };
                if let Some((rw, rh)) = raw_size {
                    synth_raw(&map, w, h, rw, rh, &mut rawbuf);
                    raw_img = Image { data: &rawbuf, width: rw, height: rh, stride: rw * 5 / 4, fourcc: u32::from_le_bytes(*b"BG10"), packed: true };
                    f.raw = Some(raw_img);
                }
                handler(&f);
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );
    pipe.set_state(gst::State::Playing).map_err(|e| e.to_string())?;
    Ok(Session { inner: Inner::Test(state, pipe), orientation: lens.orientation() })
}

/// A BGGR 10-bit packed (CSI-2) mosaic from the test picture, scaled to the sensor's size.
fn synth_raw(rgbx: &[u8], w: u32, h: u32, rw: u32, rh: u32, out: &mut Vec<u8>) {
    let stride = (rw * 5 / 4) as usize;
    out.resize(stride * rh as usize, 0);
    for y in 0..rh as usize {
        let sy = (y * h as usize / rh as usize).min(h as usize - 1);
        let row = &mut out[y * stride..(y + 1) * stride];
        for xg in 0..(rw as usize / 4) {
            let mut v = [0u16; 4];
            for (k, vk) in v.iter_mut().enumerate() {
                let x = xg * 4 + k;
                let sx = (x * w as usize / rw as usize).min(w as usize - 1);
                let p = &rgbx[(sy * w as usize + sx) * 4..];
                // B G / G R
                let c = match (y & 1, x & 1) {
                    (0, 0) => p[2],
                    (1, 1) => p[0],
                    _ => p[1],
                };
                *vk = 64 + (c as u16) * 3;
            }
            let o = xg * 5;
            row[o] = (v[0] >> 2) as u8;
            row[o + 1] = (v[1] >> 2) as u8;
            row[o + 2] = (v[2] >> 2) as u8;
            row[o + 3] = (v[3] >> 2) as u8;
            row[o + 4] = ((v[0] & 3) | ((v[1] & 3) << 2) | ((v[2] & 3) << 4) | ((v[3] & 3) << 6)) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn len(offset: u64, length: u64, map: u64, used: u64) -> usize {
        unsafe { ccam_frame_len_checked(offset, length, map, used) }
    }

    /// The frame size rule with the layouts real cameras report (a Fairphone 6 through libcamera's
    /// simple pipeline and software ISP, and the usual others): a real frame is always handed on
    /// whole, and nothing is ever read past the plane or its mapping.
    #[test]
    fn frame_len_real_layouts() {
        let xbgr = u32::from_le_bytes(*b"XB24");
        let grbg10 = u32::from_le_bytes(*b"BA10");
        // Processed 4200x3120 XBGR8888, stride 16800: the plane is the picture, all of it used.
        let main = 16800u64 * 3120;
        assert_eq!(len(0, main, main, main), main as usize);
        assert!(holds(main as usize, 4200, 3120, 16800, row_bytes(4200, xbgr, false).unwrap()));
        // Sensor data 4208x3120 SGRBG10_CSI2P, stride 5264 (the driver's, not the 5376 asked for):
        // the plane is rounded up to whole pages, the driver fills stride x height.
        let used = 5264u64 * 3120;
        let plane = used.div_ceil(4096) * 4096;
        assert_eq!(len(0, plane, plane, used), used as usize);
        assert!(holds(used as usize, 4208, 3120, 5264, row_bytes(4208, grbg10, true).unwrap()));
        // The viewfinder 1600x1200, and the main sensor 4096x3072 with stride 5120.
        assert_eq!(len(0, 6400 * 1200, 6400 * 1200, 6400 * 1200), 7_680_000);
        assert_eq!(len(0, 5120 * 3072, 5120 * 3072, 5120 * 3072), 15_728_640);
        assert!(holds(15_728_640, 4096, 3072, 5120, row_bytes(4096, grbg10, true).unwrap()));
        // Drivers that report nothing filled (0) for every frame: the whole plane.
        assert_eq!(len(0, main, main, 0), main as usize);
        // The last row without its padding (bytes used = stride x (h-1) + row).
        let tight = 5264u64 * 3119 + 5260;
        assert_eq!(len(0, plane, plane, tight), tight as usize);
        assert!(holds(tight as usize, 4208, 3120, 5264, row_bytes(4208, grbg10, true).unwrap()));
        // Planes of one buffer one after the other (NV12 1920x1080: luma, then chroma at an
        // offset): the first plane from the start, a later one from its offset, each whole.
        let (y, uv) = (1920u64 * 1080, 1920 * 540);
        assert_eq!(len(0, y, y + uv, y), y as usize);
        assert_eq!(len(y, uv, y + uv, uv), uv as usize);
        // A plane at an offset inside a larger mapping (page-aligned allocations).
        assert_eq!(len(4096, main, main + 8192, main), main as usize);
    }

    /// What a faulty driver could say: never more than the plane, never outside the mapping.
    #[test]
    fn frame_len_hostile() {
        let plane = 16800u64 * 3120;
        // More filled than the plane holds: the plane.
        assert_eq!(len(0, plane, plane, plane + 1), plane as usize);
        assert_eq!(len(0, plane, plane, u64::MAX), plane as usize);
        // A plane that doesn't lie inside its mapping: nothing is read.
        assert_eq!(len(0, plane, plane - 1, plane), 0);
        assert_eq!(len(1, plane, plane, plane), 0);
        assert_eq!(len(plane + 1, 16, plane, 16), 0);
        assert_eq!(len(u64::MAX, 16, plane, 16), 0);
        assert_eq!(len(16, u64::MAX, plane, 16), 0);
        assert_eq!(len(u64::MAX - 4, u64::MAX - 4, u64::MAX, 1), 0);
        assert_eq!(len(0, 0, plane, 0), 0);
        // Fewer bytes than the rows need: the frame is dropped, not read short.
        let xbgr = u32::from_le_bytes(*b"XB24");
        let row = row_bytes(4200, xbgr, false).unwrap();
        assert!(!holds(16800 * 3119 + 16799, 4200, 3120, 16800, row));
        assert!(holds(16800 * 3119 + 16800, 4200, 3120, 16800, row));
        assert!(!holds(1 << 20, 4200, 3120, 100, row));
        assert!(!holds(usize::MAX, 0, 3120, 16800, row));
        assert!(!holds(usize::MAX, u32::MAX, u32::MAX, u32::MAX, usize::MAX));
        assert!(!holds(100, 4, u32::MAX, u32::MAX, 16));
    }
}
