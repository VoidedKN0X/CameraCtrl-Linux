// SPDX-License-Identifier: GPL-3.0-only
//! Video files (CameraController.kt's MediaRecorder, TimelapseEncoder.kt) with GStreamer: the
//! camera's frames go in through appsrc, the phone's hardware encoder (V4L2, else x264/x265)
//! makes HEVC or H.264, the microphone (mic.rs; a test tone in test runs) adds AAC sound, and
//! mp4mux writes the file. The rotation is a tag in the file, not a turned picture.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use gst::prelude::*;

/// No sound for this long while pictures keep coming: the sound track ends there, and the video goes on without it
/// (mp4mux would wait for it, and the video with it).
const NO_SOUND: Duration = Duration::from_secs(5);
/// The sound service's clock stands still for this long: the pictures are timed without it from there on.
const NO_CLOCK: Duration = Duration::from_secs(1);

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

/// The sound track of a video being recorded.
struct Sound {
    /// Where the sound comes in: the end of the track can be put in here when the microphone doesn't send it.
    pad: gst::Pad,
    source: gst::Element,
    /// Sound that waits for its pictures.
    held: gst::Element,
    /// Pieces of sound that came so far.
    heard: Arc<AtomicU64>,
    /// It ended before the video did.
    cut: Arc<AtomicBool>,
    ending: Arc<AtomicBool>,
    /// It ended with the video, as it should.
    over: Arc<AtomicBool>,
}

impl Sound {
    fn new(pipe: &gst::Pipeline) -> Option<Sound> {
        let pad = pipe.by_name("sound")?.static_pad("sink")?;
        let source = pad.peer()?.parent_element()?;
        let held = pipe.by_name("held")?;
        let (heard, [cut, ending, over]) = (Arc::new(AtomicU64::new(0)), std::array::from_fn(|_| Arc::new(AtomicBool::new(false))));
        let (h, c, e, o) = (heard.clone(), cut.clone(), ending.clone(), over.clone());
        pad.add_probe(gst::PadProbeType::BUFFER | gst::PadProbeType::EVENT_DOWNSTREAM, move |_, info| {
            match &info.data {
                Some(gst::PadProbeData::Buffer(_)) => {
                    h.fetch_add(1, Ordering::Relaxed);
                }
                Some(gst::PadProbeData::Event(ev)) if ev.type_() == gst::EventType::Eos => {
                    if e.load(Ordering::SeqCst) { &o } else { &c }.store(true, Ordering::SeqCst);
                }
                _ => {}
            }
            gst::PadProbeReturn::Ok
        });
        Some(Sound { pad, source, held, heard, cut, ending, over })
    }

    /// The sound is all there; only the encoder is behind.
    fn there(&self) -> bool {
        self.over.load(Ordering::SeqCst) || self.held.property::<u32>("current-level-buffers") > 0
    }

    /// Ends the track here, for good.
    fn cut(&self) {
        if !self.cut.swap(true, Ordering::SeqCst) {
            let pad = self.pad.clone();
            std::thread::spawn(move || pad.send_event(gst::event::Eos::new()));
        }
    }
}

/// When the pictures come, and for how long no sound came with them.
struct Pace {
    at: Instant,
    heard: u64,
    silent: Duration,
    /// What the pipeline's clock said last, and when.
    clock: Option<(gst::ClockTime, Instant)>,
    /// The clock stopped: counted from here.
    own: Option<(gst::ClockTime, Instant)>,
    last: Option<gst::ClockTime>,
}

impl Pace {
    fn new(now: Instant) -> Pace {
        Pace { at: now, heard: 0, silent: Duration::ZERO, clock: None, own: None, last: None }
    }

    /// A picture came at `now`, with `heard` pieces of sound so far: whether the sound has been away too long. Only time
    /// with pictures counts (not while the phone slept or the app was held up).
    fn too_silent(&mut self, now: Instant, heard: u64) -> bool {
        let step = now.duration_since(self.at).min(Duration::from_millis(200));
        self.at = now;
        self.silent = if heard != self.heard { Duration::ZERO } else { self.silent + step };
        self.heard = heard;
        self.silent >= NO_SOUND
    }

    /// The time of a picture that came at `now`, when the pipeline's clock says `clock`.
    fn stamp(&mut self, now: Instant, clock: gst::ClockTime) -> gst::ClockTime {
        let since = |(t, at): (gst::ClockTime, Instant)| t + gst::ClockTime::from_nseconds(now.duration_since(at).as_nanos() as u64);
        let t = match (self.own, self.clock) {
            (Some(own), _) => since(own),
            (None, Some(last)) if clock <= last.0 => {
                if now.duration_since(last.1) >= NO_CLOCK {
                    self.own = Some(last);
                }
                since(last)
            }
            _ => {
                self.clock = Some((clock, now));
                clock
            }
        };
        // (Never back in time.)
        let t = self.last.map_or(t, |l| t.max(l + gst::ClockTime::from_mseconds(1)));
        self.last = Some(t);
        t
    }
}

/// Films at work on threads of their own, which the app waits for when it ends.
struct Count(Mutex<usize>, Condvar);

static SAVING: Count = Count(Mutex::new(0), Condvar::new());
static STARTING: Count = Count(Mutex::new(0), Condvar::new());

struct Working(&'static Count);

impl Count {
    fn one(&'static self) -> Working {
        *self.0.lock().unwrap() += 1;
        Working(self)
    }

    /// Waits until there are none left. False: not within `patience`.
    fn none_left(&self, patience: Duration) -> bool {
        !self.1.wait_timeout_while(self.0.lock().unwrap(), patience, |n| *n > 0).unwrap().1.timed_out()
    }
}

impl Drop for Working {
    fn drop(&mut self) {
        *self.0.0.lock().unwrap() -= 1;
        self.0.1.notify_all();
    }
}

/// The app is ending: the films still being saved are completed first (finish() has an end of its own), and what was
/// starting is gone.
pub fn wait_for_all() {
    if !SAVING.none_left(Duration::from_secs(35)) || !STARTING.none_left(Duration::from_secs(5)) {
        eprintln!("recording: ended before a film was finished");
    }
}

/// Completes a film and then does `then` with what finish() gave, on a thread of its own.
pub fn complete<T: Send + 'static>(film: Arc<Recorder>, then: impl FnOnce(bool, Option<&'static str>) -> T + Send + 'static) -> async_channel::Receiver<T> {
    let (tx, rx) = async_channel::bounded(1);
    let working = SAVING.one();
    std::thread::spawn(move || {
        // The camera's thread may still hold the other reference for a moment.
        for _ in 0..100 {
            if Arc::strong_count(&film) == 1 {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let (whole, no_sound) = Arc::try_unwrap(film).map(Recorder::finish).unwrap_or((false, None));
        let _ = tx.send_blocking(then(whole, no_sound));
        drop(working);
    });
    rx
}

/// A film that is starting on a thread of its own: the microphone or the encoder may take its time. Dropped before
/// [Start::film] gave it: it is ended and its file deleted.
pub struct Start {
    slot: Arc<Mutex<Slot>>,
    path: PathBuf,
    given: bool,
}

#[derive(Default)]
struct Slot {
    dropped: bool,
    made: Option<Result<Recorder, String>>,
}

impl Start {
    /// The receiver says when it's there.
    pub fn new(path: &Path, make: impl FnOnce(&Path) -> Result<Recorder, String> + Send + 'static) -> (Start, async_channel::Receiver<()>) {
        let (tx, rx) = async_channel::bounded(1);
        // (Taken from now on: no other film gets this name.)
        let _ = std::fs::File::create(path);
        let start = Start { slot: Default::default(), path: path.to_path_buf(), given: false };
        let (slot, path, working) = (start.slot.clone(), start.path.clone(), STARTING.one());
        std::thread::spawn(move || {
            let made = make(&path);
            let mut s = slot.lock().unwrap();
            if s.dropped {
                drop(s);
                match made {
                    Ok(film) => film.discard(),
                    Err(_) => _ = std::fs::remove_file(&path),
                }
            } else {
                s.made = Some(made);
                let _ = tx.send_blocking(());
            }
            drop(working);
        });
        (start, rx)
    }

    /// The running film, or why there is none. (Not there yet: as when dropped.)
    pub fn film(mut self) -> Result<Recorder, String> {
        let made = self.slot.lock().unwrap().made.take().unwrap_or_else(|| Err("no answer".into()));
        self.given = made.is_ok();
        made
    }
}

impl Drop for Start {
    fn drop(&mut self) {
        if self.given {
            return;
        }
        let mut s = self.slot.lock().unwrap();
        s.dropped = true;
        let _ = std::fs::remove_file(&self.path);
        if let Some(Ok(film)) = s.made.take() {
            let working = STARTING.one();
            std::thread::spawn(move || {
                film.discard();
                drop(working);
            });
        }
    }
}

pub struct Recorder {
    pipe: gst::Pipeline,
    src: gst_app::AppSrc,
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    frames: AtomicU64,
    live: bool,
    sound: Option<Sound>,
    pace: std::sync::Mutex<Pace>,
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
             ! {enc} ! {} queue max-size-buffers=0 max-size-bytes=0 max-size-time=10000000000 ! mp4mux name=mux ! filesink location=\"{loc}\"",
            orientation_tag(cw)
        );
        let mic = if crate::app::test_mode() || crate::camera::test_source() {
            // Never the microphone in tests: a quiet test tone (CAMERACTRL_TEST_NO_MIC=1: none, as without a microphone).
            Some("audiotestsrc is-live=true wave=sine volume=0.05").filter(|_| crate::test_env_os("CAMERACTRL_TEST_NO_MIC").is_none())
        } else {
            super::mic::source()
        };
        let with_audio = aac().filter(|_| audio).zip(mic).map(|(a, mic)| format!("{video} {mic} ! audioconvert name=sound ! audioresample ! audio/x-raw,rate=48000,channels=2 ! queue name=held ! {a} bitrate=256000 ! queue ! mux."));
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
        let sound = Sound::new(&pipe);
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
        Ok(Recorder { pipe, src, path: path.to_path_buf(), width: w, height: h, frames: Default::default(), live, sound, pace: std::sync::Mutex::new(Pace::new(Instant::now())) })
    }

    /// What is wrong with the sound of this video, if anything.
    pub fn no_sound(&self) -> Option<&'static str> {
        match &self.sound {
            None => Some("This video has no sound: the microphone couldn't be used"),
            Some(s) if !s.cut.load(Ordering::SeqCst) => None,
            Some(s) if s.heard.load(Ordering::Relaxed) == 0 => Some("This video has no sound: the microphone couldn't be used"),
            Some(_) => Some("The sound of this video stops partway: the microphone no longer answered"),
        }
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
            let n = self.frames.fetch_add(1, Ordering::Relaxed);
            let fps = crate::interval::FPS as u64;
            let bm = b.get_mut().unwrap();
            bm.set_pts(gst::ClockTime::from_nseconds(n * 1_000_000_000 / fps));
            bm.set_duration(gst::ClockTime::from_nseconds(1_000_000_000 / fps));
        } else if let Ok(mut pace) = self.pace.lock() {
            let now = Instant::now();
            if let Some(s) = self.sound.as_ref().filter(|s| !s.cut.load(Ordering::SeqCst)) && pace.too_silent(now, s.heard.load(Ordering::Relaxed)) {
                eprintln!("recording: no more sound");
                s.cut();
            }
            // (The clock is the sound service's: it stands still when that no longer answers.)
            if let Some(clock) = self.pipe.current_running_time() {
                b.get_mut().unwrap().set_pts(pace.stamp(now, clock));
            }
        }
        let _ = self.src.push_buffer(b);
    }

    pub fn frames(&self) -> u64 {
        self.frames.load(Ordering::Relaxed)
    }

    /// Ends it and deletes its file; call off the main thread.
    pub fn discard(self) {
        super::mic::finish(&self.pipe, false);
        let _ = std::fs::remove_file(&self.path);
    }

    /// Finishes the file (waits for the muxer); call off the main thread. Whether it worked, and what is wrong with its sound.
    pub fn finish(self) -> (bool, Option<&'static str>) {
        let began = Instant::now();
        if let Some(s) = &self.sound {
            s.ending.store(true, Ordering::SeqCst);
        }
        let _ = self.src.end_of_stream();
        if self.live {
            // The sound source ends too. (On its own thread: it doesn't come back when the sound service is stuck.)
            let pipe = self.pipe.clone();
            std::thread::spawn(move || {
                // Not before the file runs: a video stopped before its first picture was encoded never came to its end.
                while pipe.current_state() != gst::State::Playing && began.elapsed() < Duration::from_secs(30) {
                    std::thread::sleep(Duration::from_millis(10));
                }
                pipe.send_event(gst::event::Eos::new())
            });
        }
        let mut ok = false;
        if let Some(bus) = self.pipe.bus() {
            while began.elapsed() < Duration::from_secs(30) {
                match bus.timed_pop_filtered(gst::ClockTime::from_mseconds(500), &[gst::MessageType::Eos, gst::MessageType::Error]) {
                    Some(m) if matches!(m.view(), gst::MessageView::Eos(_)) => {
                        ok = true;
                        break;
                    }
                    // (The sound service went away: the video itself is whole.)
                    Some(m) if self.sound.as_ref().is_some_and(|s| m.src() == Some(s.source.upcast_ref())) => {
                        if let Some(s) = &self.sound {
                            s.cut();
                        }
                    }
                    Some(_) => break,
                    None => {
                        if let Some(s) = self.sound.as_ref().filter(|s| began.elapsed() >= Duration::from_secs(4) && !s.there()) {
                            s.cut();
                        }
                    }
                }
            }
        }
        if self.sound.as_ref().is_some_and(|s| s.cut.load(Ordering::SeqCst)) {
            // (The file is complete. Leaving a stuck sound service can take as long as it likes.)
            let pipe = self.pipe.clone();
            std::thread::spawn(move || pipe.set_state(gst::State::Null));
        } else {
            super::mic::finish(&self.pipe, false);
        }
        (ok && std::fs::metadata(&self.path).map(|m| m.len() > 0).unwrap_or(false), self.no_sound())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    /// A film without an encoder that takes `wait` ms to start.
    fn slow(path: &Path, wait: u64) -> Result<Recorder, String> {
        std::thread::sleep(ms(wait));
        let line = format!("appsrc name=src is-live=true format=time caps=video/x-raw,format=RGBx,width=16,height=16,framerate=30/1 ! filesink location=\"{}\"", path.display());
        Recorder::build(&line, path, 16, 16, true)
    }

    #[test]
    fn a_start_given_up_leaves_no_file() {
        gst::init().unwrap();
        let p = |n: &str| std::env::temp_dir().join(format!("start-{n}-{}.mp4", std::process::id()));
        // Given up before it runs, and when it already runs.
        let (a, b, c, d) = (p("a"), p("b"), p("c"), p("d"));
        let (early, rx) = Start::new(&a, |p| slow(p, 200));
        assert!(a.exists());
        drop(early);
        assert!(rx.recv_blocking().is_err() && !a.exists());
        let (late, rx) = Start::new(&b, |p| slow(p, 0));
        rx.recv_blocking().unwrap();
        assert!(b.exists());
        drop(late);
        // One that takes too long, and one that can't start.
        let (stuck, _rx) = Start::new(&c, |p| slow(p, 300));
        assert!(stuck.film().is_err() && !c.exists());
        let (bad, rx) = Start::new(&d, |_| Err("no".into()));
        rx.recv_blocking().unwrap();
        assert!(bad.film().is_err() && !d.exists());
        assert!(STARTING.none_left(Duration::from_secs(60)));
        assert!(!a.exists() && !b.exists() && !c.exists());
        // One that is wanted.
        let (good, rx) = Start::new(&a, |p| slow(p, 0));
        rx.recv_blocking().unwrap();
        let film = good.film().unwrap();
        assert!(a.exists());
        film.discard();
        assert!(!a.exists());
    }

    #[test]
    fn a_slow_encoder_loses_no_sound() {
        gst::init().unwrap();
        let p = std::env::temp_dir().join(format!("slow-{}.mkv", std::process::id()));
        // An encoder that takes 1.5 s for a picture: the end of the sound comes later than usual, and nothing is missing.
        let line = format!(
            "appsrc name=src is-live=true format=time do-timestamp=true caps=video/x-raw,format=RGBx,width=16,height=16,framerate=30/1 ! identity sleep-time=1500000 ! videoconvert ! video/x-raw,format=I420 ! queue \
             ! matroskamux name=mux ! filesink location=\"{}\" audiotestsrc is-live=true ! audioconvert name=sound ! queue name=held max-size-buffers=2 ! mux.",
            p.display()
        );
        // (Not every system that builds this has that muxer.)
        let Ok(film) = Recorder::build(&line, &p, 16, 16, true) else { return };
        for _ in 0..4 {
            film.push_owned(vec![0; 16 * 16 * 4]);
        }
        assert_eq!(film.finish(), (true, None));
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn the_end_of_the_app_waits_for_a_film() {
        gst::init().unwrap();
        let p = std::env::temp_dir().join(format!("wait-{}.mp4", std::process::id()));
        let film = Arc::new(slow(&p, 0).unwrap());
        film.push_owned(vec![0; 16 * 16 * 4]);
        let (held, done) = (film.clone(), Arc::new(AtomicBool::new(false)));
        let d = done.clone();
        let rx = complete(film, move |whole, _| {
            d.store(true, Ordering::SeqCst);
            whole
        });
        assert!(!SAVING.none_left(ms(1)));
        drop(held);
        assert!(SAVING.none_left(Duration::from_secs(60)));
        assert!(done.load(Ordering::SeqCst) && rx.recv_blocking().unwrap());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn only_time_with_pictures_counts_as_silent() {
        let t = Instant::now();
        let mut p = Pace::new(t);
        // A minute without a picture (asleep), then sound again: nothing is cut.
        assert!(!p.too_silent(t + ms(60_000), 0) && !p.too_silent(t + ms(60_033), 1));
        // Sound in large pieces, four seconds apart.
        assert!((0..600u64).all(|n| !p.too_silent(t + ms(61_000 + n * 33), 1 + n / 120)));
        // None at all: after five seconds of pictures.
        let mut p = Pace::new(t);
        let first = (0..600u64).find(|n| p.too_silent(t + ms(n * 33), 0)).unwrap();
        assert!((150..=153).contains(&first), "{first}");
    }

    #[test]
    fn pictures_go_on_in_time_when_the_clock_stops() {
        let t = Instant::now();
        let mut p = Pace::new(t);
        let c = gst::ClockTime::from_mseconds;
        for n in 0..100u64 {
            assert_eq!(p.stamp(t + ms(n * 33), c(n * 33)), c(n * 33));
        }
        // It stands still at 99 * 33 ms, and comes back much later, behind.
        for n in 100..200u64 {
            assert_eq!(p.stamp(t + ms(n * 33), c(if n < 150 { 99 * 33 } else { n * 33 - 1600 })), c(n * 33));
        }
        // Never back in time.
        let mut p = Pace::new(t);
        assert_eq!([p.stamp(t, c(50)), p.stamp(t + ms(500), c(50)), p.stamp(t + ms(510), c(60))], [c(50), c(550), c(551)]);
    }
}
