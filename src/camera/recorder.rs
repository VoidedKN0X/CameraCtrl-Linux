// SPDX-License-Identifier: GPL-3.0-only
//! Video files (CameraController.kt's MediaRecorder, TimelapseEncoder.kt) with GStreamer: the
//! camera's frames go in through appsrc, the phone's hardware encoder (V4L2, else x264/x265)
//! makes HEVC or H.264, the microphone (pulsesrc; a test tone in test runs) adds AAC sound, and
//! mp4mux writes the file. The rotation is a tag in the file, not a turned picture.

use std::path::{Path, PathBuf};

use gst::prelude::*;

fn have(e: &str) -> bool {
    gst::ElementFactory::find(e).is_some()
}

/// The value for the phone encoder's bitrate control that gives about [bitrate] bits per second
/// at [w]×[h] for detailed (noisy) pictures; simpler ones come out smaller. The Qualcomm iris
/// driver doesn't take the control as bits per second: this was measured on the phone.
fn v4l2_bitrate(bitrate: u64, w: u32, h: u32) -> u64 {
    let px = (w as f64 * h as f64) / (1920.0 * 1080.0);
    ((bitrate as f64) / (66.0 * px.max(0.1).powf(0.69))).round().max(50_000.0) as u64
}

/// The encoder chain for HEVC or H.264 at [bitrate] bits per second for [w]×[h].
fn encoder(hevc: bool, bitrate: u64, w: u32, h: u32) -> Option<String> {
    let kbps = bitrate / 1000;
    let hw_ctrl = format!("extra-controls=\"controls,video_bitrate={}\"", v4l2_bitrate(bitrate, w, h));
    if hevc {
        if have("v4l2h265enc") {
            return Some(format!("v4l2h265enc {hw_ctrl} ! h265parse"));
        }
        if have("x265enc") {
            // (It takes I420 only; the camera gives NV12.)
            return Some(format!("videoconvert ! video/x-raw,format=I420 ! x265enc speed-preset=ultrafast bitrate={kbps} ! h265parse"));
        }
    }
    if have("v4l2h264enc") {
        return Some(format!("v4l2h264enc {hw_ctrl} ! h264parse"));
    }
    if have("x264enc") {
        return Some(format!("x264enc speed-preset=ultrafast tune=zerolatency bitrate={kbps} ! h264parse"));
    }
    if have("openh264enc") {
        return Some(format!("openh264enc bitrate={bitrate} ! h264parse"));
    }
    None
}

/// Whether CameraCtrl can encode HEVC on this phone.
pub fn hevc_available() -> bool {
    have("v4l2h265enc") || have("x265enc")
}

fn orientation_tag(cw: i32) -> String {
    let r = cw.rem_euclid(360);
    if r == 0 { String::new() } else { format!("taginject tags=\"image-orientation=rotate-{r}\" ! ") }
}

fn aac() -> Option<&'static str> {
    ["fdkaacenc", "voaacenc", "avenc_aac"].into_iter().find(|e| have(e))
}

pub struct Recorder {
    pipe: gst::Pipeline,
    src: gst_app::AppSrc,
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    frames: std::sync::atomic::AtomicU64,
    live: bool,
}

impl Recorder {
    /// A video from the camera's frames ([w]×[h] RGBX at [fps]), with sound when [audio].
    pub fn video(path: &Path, w: u32, h: u32, fps: u32, hevc: bool, cw: i32, audio: bool) -> Result<Recorder, String> {
        let uhd = w as u64 * h as u64 >= 3840 * 2160;
        let base: u64 = if uhd { 48_000_000 } else { 18_000_000 };
        let enc = encoder(hevc, base * fps as u64 / 30, w, h).ok_or("no video encoder")?;
        let loc = path.to_string_lossy().replace('"', "");
        let video = format!(
            "appsrc name=src is-live=true format=time do-timestamp=true caps=video/x-raw,format=RGBx,width={w},height={h},framerate={fps}/1 \
             ! queue max-size-buffers=6 max-size-time=0 max-size-bytes=0 leaky=downstream ! videoconvert n-threads=4 ! video/x-raw,format=NV12 \
             ! {enc} ! {} queue ! mp4mux name=mux ! filesink location=\"{loc}\"",
            orientation_tag(cw)
        );
        let mic = if crate::app::test_mode() || crate::camera::test_source() {
            // Never the microphone in tests: a quiet test tone.
            "audiotestsrc is-live=true wave=sine volume=0.05".to_string()
        } else {
            "pulsesrc".to_string()
        };
        let with_audio = aac().filter(|_| audio).map(|a| format!("{video} {mic} ! audioconvert ! audioresample ! audio/x-raw,rate=48000,channels=2 ! queue ! {a} bitrate=256000 ! queue ! mux."));
        let tries: Vec<String> = with_audio.into_iter().chain(std::iter::once(video)).collect();
        let mut last = String::new();
        for desc in tries {
            match Self::build(&desc, path, w, h, true) {
                Ok(r) => return Ok(r),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    /// A timelapse: frames of [w]×[h] RGBX scaled into a [vw]×[vh] video at 30 fps.
    pub fn timelapse(path: &Path, w: u32, h: u32, vw: u32, vh: u32, hevc: bool, cw: i32) -> Result<Recorder, String> {
        let base: u64 = if vw.max(vh) >= 3840 { 40_000_000 } else { 16_000_000 };
        let enc = encoder(hevc, base, vw, vh).ok_or("no video encoder")?;
        let loc = path.to_string_lossy().replace('"', "");
        let fps = crate::interval::FPS;
        let desc = format!(
            "appsrc name=src is-live=false format=time block=true max-bytes=200000000 caps=video/x-raw,format=RGBx,width={w},height={h},framerate={fps}/1 \
             ! videoconvert n-threads=4 ! videoscale n-threads=4 ! video/x-raw,format=NV12,width={vw},height={vh} \
             ! {enc} ! {} queue ! mp4mux ! filesink location=\"{loc}\"",
            orientation_tag(cw)
        );
        Self::build(&desc, path, w, h, false)
    }

    fn build(desc: &str, path: &Path, w: u32, h: u32, live: bool) -> Result<Recorder, String> {
        let pipe = gst::parse::launch(desc).map_err(|e| e.to_string())?.downcast::<gst::Pipeline>().map_err(|_| "pipeline".to_string())?;
        let src = pipe.by_name("src").and_then(|s| s.downcast::<gst_app::AppSrc>().ok()).ok_or("appsrc")?;
        if pipe.set_state(gst::State::Playing).is_err() {
            let _ = pipe.set_state(gst::State::Null);
            let _ = std::fs::remove_file(path);
            return Err("couldn't start".into());
        }
        // A source that can't start (no microphone) shows up as an error right away.
        if let Some(bus) = pipe.bus() {
            if let Some(m) = bus.timed_pop_filtered(gst::ClockTime::from_mseconds(if live { 300 } else { 50 }), &[gst::MessageType::Error]) {
                let _ = pipe.set_state(gst::State::Null);
                let _ = std::fs::remove_file(path);
                if let gst::MessageView::Error(e) = m.view() {
                    return Err(e.error().to_string());
                }
                return Err("error".into());
            }
        }
        Ok(Recorder { pipe, src, path: path.to_path_buf(), width: w, height: h, frames: Default::default(), live })
    }

    /// One frame (RGBX rows with [stride]); from any thread.
    pub fn push(&self, data: &[u8], stride: u32) {
        let row = (self.width * 4) as usize;
        let mut buf = vec![0u8; row * self.height as usize];
        for y in 0..self.height as usize {
            let s = y * stride as usize;
            if let Some(r) = data.get(s..s + row) {
                buf[y * row..(y + 1) * row].copy_from_slice(r);
            }
        }
        self.push_owned(buf);
    }

    pub fn push_owned(&self, buf: Vec<u8>) {
        let mut b = gst::Buffer::from_mut_slice(buf);
        if !self.live {
            let n = self.frames.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let fps = crate::interval::FPS as u64;
            let bm = b.get_mut().unwrap();
            bm.set_pts(gst::ClockTime::from_nseconds(n * 1_000_000_000 / fps));
            bm.set_duration(gst::ClockTime::from_nseconds(1_000_000_000 / fps));
        }
        let _ = self.src.push_buffer(b);
    }

    pub fn frames(&self) -> u64 {
        self.frames.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Finishes the file (waits for the muxer); call off the main thread. False when it failed.
    pub fn finish(self) -> bool {
        let _ = self.src.end_of_stream();
        if self.live {
            // The sound source ends too.
            self.pipe.send_event(gst::event::Eos::new());
        }
        let mut ok = true;
        if let Some(bus) = self.pipe.bus() {
            match bus.timed_pop_filtered(gst::ClockTime::from_seconds(30), &[gst::MessageType::Eos, gst::MessageType::Error]) {
                Some(m) if matches!(m.view(), gst::MessageView::Eos(_)) => {}
                _ => ok = false,
            }
        }
        let _ = self.pipe.set_state(gst::State::Null);
        ok && std::fs::metadata(&self.path).map(|m| m.len() > 0).unwrap_or(false)
    }
}
