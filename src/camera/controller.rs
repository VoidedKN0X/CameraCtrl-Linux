// SPDX-License-Identifier: GPL-3.0-only
//! The camera (CameraController.kt): opens a lens for the viewfinder, shows its frames, takes
//! photos (with the flash, bracketing, night mode or for another app), records video and reads
//! codes. Frames arrive on libcamera's thread; everything the screen sees happens on the main
//! thread.
//!
//! A photo is taken by opening the lens again at its full size (and with its RAW stream), with
//! the exposure, focus and white balance the viewfinder had, then going back to the viewfinder:
//! the soft ISP makes one processed stream, so a small viewfinder and a full-size picture can't
//! run side by side.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use gtk::glib;

use crate::camera::capture::{self, Grabbed, RawCopy, SaveSpec};
use crate::camera::ffi::{self, Controls, Meta, Session};
use crate::camera::frames::{self, Rgbx};
use crate::camera::recorder::{self, Recorder, Start};
use crate::camera::{Lens, night, sensors};
use crate::rt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Photo,
    Night,
    Video,
    Interval,
    Scan,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wb {
    Auto,
    Daylight,
    Cloudy,
    Shade,
    Twilight,
    Fluorescent,
    WarmFluorescent,
    Incandescent,
}

impl Wb {
    pub const ALL: [Wb; 8] = [Wb::Auto, Wb::Daylight, Wb::Cloudy, Wb::Shade, Wb::Twilight, Wb::Fluorescent, Wb::WarmFluorescent, Wb::Incandescent];
    /// The colour temperature a preset stands for.
    pub fn kelvin(&self) -> Option<f32> {
        Some(match self {
            Wb::Auto => return None,
            Wb::Daylight => 5500.0,
            Wb::Cloudy => 6500.0,
            Wb::Shade => 7500.0,
            Wb::Twilight => 9000.0,
            Wb::Fluorescent => 4000.0,
            Wb::WarmFluorescent => 3000.0,
            Wb::Incandescent => 2856.0,
        })
    }
}

/// Pro settings (Manual in CameraScreen.kt).
#[derive(Clone, Debug, PartialEq)]
pub struct Manual {
    /// Exposure and ISO by the camera.
    pub auto: bool,
    pub iso: i32,
    pub exposure_us: i64,
    /// Lens position by hand; None = autofocus.
    pub focus: Option<f32>,
    pub wb: Wb,
    /// Exposure compensation in thirds of a stop.
    pub ev: i32,
    pub zoom: f32,
    pub torch: bool,
}

impl Default for Manual {
    fn default() -> Self {
        Manual { auto: true, iso: 400, exposure_us: 16_666, focus: None, wb: Wb::Auto, ev: 0, zoom: 1.0, torch: false }
    }
}

/// Exposure compensation: steps of a third of a stop, up to ±2 stops.
pub const EV_STEP: f32 = 1.0 / 3.0;
pub const EV_STEPS: i32 = 6;
/// Pinch zoom (digital, a crop of the picture) goes up to this.
pub const MAX_ZOOM: f32 = 8.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Setup {
    pub lens: String,
    pub mode: Mode,
    /// The processed stream: the viewfinder, or the video size.
    pub size: (u32, u32),
    /// Video frame rate (0: the camera's own).
    pub fps: u32,
}

/// What the screen shows of the camera.
#[derive(Clone, Default)]
pub struct State {
    pub ready: bool,
    pub busy: bool,
    pub recording: bool,
    /// When recording started (monotonic µs).
    pub record_start: i64,
    pub error: Option<&'static str>,
    /// The video being recorded, or recorded last, has no (whole) sound.
    pub no_sound: Option<&'static str>,
    pub saving: String,
    pub night_frames: usize,
    pub night_total: usize,
    pub last_night_merged: u32,
    pub bracket_done: usize,
    pub bracket_total: usize,
    pub last: Option<(PathBuf, bool)>,
    pub scanned: Option<crate::scan::Scanned>,
    pub open_key: Option<String>,
    pub video_extras: String,
    /// EXIF orientation of the frames (how to turn them to stand upright).
    pub orientation: i32,
}

/// What the frame handler shares with the main thread.
struct Shared {
    preview: Mutex<Option<Arc<Rgbx>>>,
    meta: Mutex<Meta>,
    grab: Mutex<Option<Grab>>,
    record: Mutex<Option<Arc<Recorder>>>,
    /// Make viewfinder copies (off while a full-size picture is being taken).
    show: std::sync::atomic::AtomicBool,
    factor: std::sync::atomic::AtomicU32,
    /// The measured frame rate × 100 (from the sensor's timestamps), and the last timestamp.
    fps: std::sync::atomic::AtomicU32,
    last_ts: std::sync::atomic::AtomicI64,
    notify: async_channel::Sender<()>,
}

struct Grab {
    /// Frames before this sequence number are passed over (the new settings take a few frames).
    from_seq: u32,
    /// Exposure (µs) and gain wanted; frames off by more than 12 % are passed over.
    target: Option<(i32, f32)>,
    /// From this sequence number on, any frame will do.
    give_up_seq: u32,
    raw: bool,
    tx: async_channel::Sender<Grabbed>,
    left: usize,
}

fn handler(shared: Arc<Shared>) -> ffi::Handler {
    Box::new(move |f| {
        let m = &f.meta;
        if m.timestamp_ns > 0 {
            use std::sync::atomic::Ordering::Relaxed;
            let prev = shared.last_ts.swap(m.timestamp_ns, Relaxed);
            let d = m.timestamp_ns - prev;
            if prev > 0 && d > 1_000_000 && d < 2_000_000_000 {
                let now = 100.0 * 1e9 / d as f64;
                let old = shared.fps.load(Relaxed) as f64;
                let avg = if old <= 0.0 { now } else { old * 0.9 + now * 0.1 };
                shared.fps.store(avg as u32, Relaxed);
            }
        }
        if m.have & ffi::HAVE_EXPOSURE != 0 {
            *shared.meta.lock().unwrap() = *m;
        }
        let Some(main) = &f.main else { return };
        {
            let mut g = shared.grab.lock().unwrap();
            let mut done = false;
            if let Some(gr) = g.as_mut() {
                let matches = gr.target.map(|(e, gain)| {
                    m.have & ffi::HAVE_EXPOSURE != 0 && ((m.exposure_us - e).abs() as f32) <= e as f32 * 0.12 + 50.0 && (m.gain - gain).abs() <= gain * 0.12 + 0.05
                });
                let ok = m.sequence >= gr.from_seq && (matches.unwrap_or(true) || m.sequence >= gr.give_up_seq);
                if ok && (!gr.raw || f.raw.is_some()) {
                    let raw = f.raw.as_ref().map(|r| RawCopy { data: r.data.to_vec(), w: r.width, h: r.height, stride: r.stride, fourcc: r.fourcc, packed: r.packed });
                    let _ = gr.tx.try_send(Grabbed { rgbx: main.data.to_vec(), w: main.width, h: main.height, stride: main.stride, raw, meta: *m });
                    gr.left = gr.left.saturating_sub(1);
                    done = gr.left == 0;
                }
            }
            if done {
                *g = None;
            }
        }
        if let Some(r) = shared.record.lock().unwrap().as_ref() {
            r.push(main.data, main.stride);
        }
        if shared.show.load(std::sync::atomic::Ordering::Relaxed) {
            let factor = shared.factor.load(std::sync::atomic::Ordering::Relaxed);
            let p = frames::subsample(main.data, main.width, main.height, main.stride, factor);
            *shared.preview.lock().unwrap() = Some(Arc::new(p));
            let _ = shared.notify.try_send(());
        }
    })
}

type SessionSlot = Arc<Mutex<Option<Session>>>;

thread_local! {
    static ALL: RefCell<Vec<std::rc::Weak<Inner>>> = const { RefCell::new(vec![]) };
    static SESSIONS: RefCell<Vec<std::sync::Weak<Mutex<Option<Session>>>>> = const { RefCell::new(vec![]) };
}

/// CameraCtrl quits: a film being recorded is completed, one that is starting is dropped.
pub fn finish_films() {
    for me in ALL.with(|a| std::mem::take(&mut *a.borrow_mut())).iter().filter_map(std::rc::Weak::upgrade) {
        me.starting.take();
        *me.shared.record.lock().unwrap() = None;
        if let Some(film) = me.recorder.take() {
            recorder::complete(film, |_, _| ());
        }
    }
}

/// Closes every camera now (when CameraCtrl quits: libcamera mustn't be running at exit).
pub fn close_all() {
    let list = SESSIONS.with(|s| std::mem::take(&mut *s.borrow_mut()));
    for w in list {
        if let Some(slot) = w.upgrade() {
            *slot.lock().unwrap() = None;
        }
    }
}

struct Inner {
    shared: Arc<Shared>,
    session: SessionSlot,
    setup: RefCell<Option<Setup>>,
    manual: RefCell<Manual>,
    state: RefCell<State>,
    listeners: RefCell<Vec<Rc<dyn Fn()>>>,
    frame_listeners: RefCell<Vec<Rc<dyn Fn(Arc<Rgbx>)>>>,
    /// Bumped by every open and close; a slower open that finds it changed closes again.
    generation: std::cell::Cell<u64>,
    long_frames: std::cell::Cell<bool>,
    recorder: RefCell<Option<Arc<Recorder>>>,
    /// A video that was asked for and doesn't run yet (`busy` meanwhile).
    starting: RefCell<Option<Start>>,
    starts: std::cell::Cell<u64>,
    /// Interval run, scanning and similar features take frames too.
    scan_on: std::cell::Cell<bool>,
    scan_busy: Arc<std::sync::atomic::AtomicBool>,
    pub shutter_sound: std::cell::Cell<bool>,
    af_reset: RefCell<Option<glib::SourceId>>,
}

#[derive(Clone)]
pub struct Controller(Rc<Inner>);

impl Controller {
    pub fn new() -> Controller {
        let (tx, rx) = async_channel::bounded::<()>(1);
        let shared = Arc::new(Shared {
            preview: Mutex::new(None),
            meta: Mutex::new(Meta::default()),
            grab: Mutex::new(None),
            record: Mutex::new(None),
            show: std::sync::atomic::AtomicBool::new(true),
            factor: std::sync::atomic::AtomicU32::new(1),
            fps: std::sync::atomic::AtomicU32::new(0),
            last_ts: std::sync::atomic::AtomicI64::new(0),
            notify: tx,
        });
        let session: SessionSlot = Arc::new(Mutex::new(None));
        SESSIONS.with(|s| s.borrow_mut().push(Arc::downgrade(&session)));
        let c = Controller(Rc::new(Inner {
            shared,
            session,
            setup: RefCell::new(None),
            manual: RefCell::new(Manual::default()),
            state: RefCell::new(State::default()),
            listeners: RefCell::new(vec![]),
            frame_listeners: RefCell::new(vec![]),
            generation: Default::default(),
            long_frames: Default::default(),
            recorder: RefCell::new(None),
            starting: RefCell::new(None),
            starts: Default::default(),
            scan_on: Default::default(),
            scan_busy: Default::default(),
            shutter_sound: std::cell::Cell::new(true),
            af_reset: RefCell::new(None),
        }));
        let weak = Rc::downgrade(&c.0);
        ALL.with(|a| {
            let mut a = a.borrow_mut();
            a.retain(|w| w.strong_count() > 0);
            a.push(weak.clone());
        });
        glib::MainContext::default().spawn_local(async move {
            while rx.recv().await.is_ok() {
                let Some(inner) = weak.upgrade() else { break };
                let c = Controller(inner);
                let frame = c.0.shared.preview.lock().unwrap().take();
                if let Some(f) = frame {
                    c.on_frame(f);
                }
            }
        });
        c
    }

    pub fn set_shutter_sound(&self, on: bool) {
        self.0.shutter_sound.set(on);
    }

    pub fn state(&self) -> State {
        self.0.state.borrow().clone()
    }

    pub fn manual(&self) -> Manual {
        self.0.manual.borrow().clone()
    }

    pub fn setup(&self) -> Option<Setup> {
        self.0.setup.borrow().clone()
    }

    pub fn lens(&self) -> Option<Lens> {
        let id = self.0.setup.borrow().as_ref()?.lens.clone();
        crate::camera::lenses().into_iter().find(|l| l.id == id)
    }

    /// The latest metadata from the camera.
    pub fn meta(&self) -> Meta {
        *self.0.shared.meta.lock().unwrap()
    }

    pub fn connect_changed(&self, f: impl Fn() + 'static) {
        self.0.listeners.borrow_mut().push(Rc::new(f));
    }

    pub fn connect_frame(&self, f: impl Fn(Arc<Rgbx>) + 'static) {
        self.0.frame_listeners.borrow_mut().push(Rc::new(f));
    }

    fn changed(&self) {
        let list = self.0.listeners.borrow().clone();
        for l in list {
            l();
        }
    }

    fn update(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.0.state.borrow_mut());
        self.changed();
    }

    fn on_frame(&self, f: Arc<Rgbx>) {
        if debug() {
            thread_local! { static STAT: std::cell::Cell<(i64, u32)> = const { std::cell::Cell::new((0, 0)) }; }
            STAT.with(|st| {
                let (t0, n) = st.get();
                let now = glib::monotonic_time();
                if now - t0 >= 2_000_000 {
                    let m = self.meta();
                    eprintln!("camera: {:.1} fps shown at {}x{} · exposure {} µs · gain {:.2} · lens {:.1} · af {}", n as f64 * 1e6 / (now - t0).max(1) as f64, f.w, f.h, m.exposure_us, m.gain, m.lens, m.af_state);
                    st.set((now, 0));
                } else {
                    st.set((t0, n + 1));
                }
            });
        }
        // The line under the viewfinder in Video mode: the frame rate the camera really gives.
        if self.0.setup.borrow().as_ref().map(|s| s.mode == Mode::Video).unwrap_or(false) {
            let fps = (self.0.shared.fps.load(std::sync::atomic::Ordering::Relaxed) as f64 / 100.0).round() as u32;
            if fps > 0 {
                let text = format!("{fps} fps");
                if self.0.state.borrow().video_extras != text {
                    self.update(|s| s.video_extras = text);
                }
            }
        }
        {
            let mut s = self.0.state.borrow_mut();
            if !s.ready && !s.busy {
                s.ready = true;
                drop(s);
                self.changed();
            }
        }
        if self.0.scan_on.get() && !self.0.scan_busy.load(std::sync::atomic::Ordering::Relaxed) && self.0.state.borrow().scanned.is_none() {
            self.scan(f.clone());
        }
        let list = self.0.frame_listeners.borrow().clone();
        for l in list {
            l(f.clone());
        }
    }

    // ---------- Opening and closing ----------

    /// Opens [setup] (or keeps it when it's already open).
    pub fn open(&self, setup: Setup) {
        if self.0.setup.borrow().as_ref() == Some(&setup) && self.0.session.lock().unwrap().is_some() {
            return;
        }
        if self.0.state.borrow().recording || self.0.starting.borrow().is_some() {
            return;
        }
        self.0.setup.replace(Some(setup.clone()));
        self.reopen();
    }

    fn controls_for(&self, lens: &Lens, m: &Manual, setup: &Setup) -> Controls {
        let mut c = Controls { set: ffi::SET_AE | ffi::SET_EV, ae: m.auto as i32, ev: m.ev as f32 * EV_STEP, ..Default::default() };
        if !m.auto && lens.manual {
            let (lo, hi) = lens.exposure_us.unwrap_or((1, 1_000_000));
            let e = m.exposure_us.max(lo).min(hi);
            c.set |= ffi::SET_EXPOSURE | ffi::SET_GAIN;
            c.exposure_us = e as i32;
            c.gain = (m.iso as f32 / 100.0).max(1.0);
            if e > 30_000 {
                c.set |= ffi::SET_DURATION;
                c.frame_duration_us = [e + 1000, e + 1000];
                self.0.long_frames.set(true);
            }
        }
        if c.set & ffi::SET_DURATION == 0 && (self.0.long_frames.get() || setup.fps > 0) {
            c.set |= ffi::SET_DURATION;
            let d = if setup.fps > 0 { 1_000_000 / setup.fps as i64 } else { 33_333 };
            c.frame_duration_us = [d, if setup.fps > 0 { d } else { 66_666 }];
            self.0.long_frames.set(false);
        }
        if lens.controls.contains_key("AwbEnable") {
            c.set |= ffi::SET_AWB;
            c.awb = 1;
            if let Some(g) = m.wb.kelvin().and_then(|k| lens.gains_for(k)) {
                c.awb = 0;
                c.set |= ffi::SET_GAINS;
                c.colour_gains = g;
            }
        }
        if lens.has_af {
            c.set |= ffi::SET_AF_MODE;
            match m.focus {
                Some(f) => {
                    c.af_mode = 0;
                    c.set |= ffi::SET_LENS;
                    c.lens = f.clamp(0.0, lens.lens_max);
                }
                None => c.af_mode = 2,
            }
        }
        c
    }

    fn reopen(&self) {
        let Some(setup) = self.0.setup.borrow().clone() else { return };
        let Some(lens) = crate::camera::lenses().into_iter().find(|l| l.id == setup.lens) else {
            self.update(|s| s.error = Some(crate::i18n::t("Couldn't open the camera")));
            return;
        };
        let generation = self.0.generation.get() + 1;
        self.0.generation.set(generation);
        let initial = self.controls_for(&lens, &self.0.manual.borrow(), &setup);
        let factor = (setup.size.0 as f32 / 1600.0).ceil().max(1.0) as u32;
        let factor = if setup.size.0 <= 1920 { 1 } else { factor };
        *self.0.shared.meta.lock().unwrap() = Meta::default();
        self.0.shared.fps.store(0, std::sync::atomic::Ordering::Relaxed);
        self.0.shared.last_ts.store(0, std::sync::atomic::Ordering::Relaxed);
        self.update(|s| {
            s.ready = false;
            s.error = None;
            s.open_key = None;
            s.video_extras = video_extras(&setup);
        });
        let (sess, shared, me) = (self.0.session.clone(), self.0.shared.clone(), self.clone());
        rt::spawn_local(async move {
            let id = setup.lens.clone();
            let size = setup.size;
            let res = rt::thread(move || {
                let mut slot = sess.lock().unwrap();
                *slot = None;
                // Only now: the frames of the old session are over.
                shared.factor.store(factor, std::sync::atomic::Ordering::Relaxed);
                shared.show.store(true, std::sync::atomic::Ordering::Relaxed);
                // Another of CameraCtrl's own sessions may still be closing: a few tries.
                let mut tries = 0;
                loop {
                    match Session::open(&id, size.0, size.1, false, &initial, handler(shared.clone())) {
                        Ok(s) => {
                            let o = s.orientation;
                            *slot = Some(s);
                            break Ok(o);
                        }
                        Err(e) if e == "busy" && tries < 10 => {
                            tries += 1;
                            std::thread::sleep(std::time::Duration::from_millis(300));
                        }
                        Err(e) => break Err(e),
                    }
                }
            })
            .await;
            if me.0.generation.get() != generation {
                return;
            }
            match res {
                Ok(o) => me.update(|s| {
                    s.orientation = o;
                    s.open_key = Some(setup.lens.clone());
                }),
                Err(e) => {
                    eprintln!("camera: {e}");
                    me.update(|s| s.error = Some(if e == "busy" { crate::i18n::t("Another app is using the camera") } else { crate::i18n::t("Couldn't open the camera") }));
                }
            }
        });
    }

    /// Closes the camera (leaving the viewfinder, another app's turn).
    pub fn close(&self) {
        self.0.generation.set(self.0.generation.get() + 1);
        if self.0.state.borrow().recording {
            self.stop_recording();
        }
        if self.0.starting.take().is_some() {
            self.update(|s| s.busy = false);
        }
        sensors::set_torch(false);
        let sess = self.0.session.clone();
        std::thread::spawn(move || {
            *sess.lock().unwrap() = None;
        });
        self.0.setup.replace(None);
        self.update(|s| {
            s.ready = false;
            s.open_key = None;
        });
    }

    fn set(&self, c: &Controls) {
        if let Some(s) = self.0.session.lock().unwrap().as_ref() {
            s.set(c);
        }
    }

    // ---------- Pro settings, focus, torch ----------

    pub fn set_manual(&self, m: Manual) {
        let old = self.0.manual.replace(m.clone());
        if old.torch != m.torch {
            sensors::set_torch(m.torch);
        }
        if let (Some(lens), Some(setup)) = (self.lens(), self.setup()) {
            let mut c = self.controls_for(&lens, &m, &setup);
            // Only what changed: autofocus isn't restarted by a change of ISO.
            if old.focus == m.focus {
                c.set &= !(ffi::SET_AF_MODE | ffi::SET_LENS);
            }
            if old.wb == m.wb {
                c.set &= !(ffi::SET_AWB | ffi::SET_GAINS);
            }
            self.set(&c);
        }
    }

    /// Tap to focus: one autofocus scan (this ISP focuses on the middle of the picture), then
    /// back to continuous autofocus after a while.
    pub fn focus_at(&self) {
        let Some(lens) = self.lens() else { return };
        if !lens.has_af || self.0.manual.borrow().focus.is_some() {
            return;
        }
        self.set(&Controls { set: ffi::SET_AF_MODE | ffi::SET_AF_TRIGGER, af_mode: 1, af_trigger: 0, ..Default::default() });
        if let Some(id) = self.0.af_reset.borrow_mut().take() {
            id.remove();
        }
        let me = self.clone();
        let id = glib::timeout_add_local_once(std::time::Duration::from_secs(5), move || {
            me.0.af_reset.replace(None);
            if me.0.manual.borrow().focus.is_none() {
                me.set(&Controls { set: ffi::SET_AF_MODE, af_mode: 2, ..Default::default() });
            }
        });
        self.0.af_reset.replace(Some(id));
    }

    // ---------- Photos ----------

    fn grab(&self, n: usize, from_seq: u32, target: Option<(i32, f32)>, raw: bool) -> async_channel::Receiver<Grabbed> {
        let (tx, rx) = async_channel::unbounded();
        *self.0.shared.grab.lock().unwrap() = Some(Grab { from_seq, target, give_up_seq: from_seq + 10, raw, tx, left: n });
        rx
    }

    /// Opens the full-size session for a picture with [initial] (closing the viewfinder).
    async fn open_still(&self, lens: &Lens, raw: bool, initial: Controls) -> Result<(), String> {
        self.0.shared.show.store(false, std::sync::atomic::Ordering::Relaxed);
        let (sess, shared, id, size) = (self.0.session.clone(), self.0.shared.clone(), lens.id.clone(), lens.still);
        rt::thread(move || {
            let mut slot = sess.lock().unwrap();
            *slot = None;
            let mut tries = 0;
            loop {
                match Session::open(&id, size.0, size.1, raw, &initial, handler(shared.clone())) {
                    Ok(s) => {
                        *slot = Some(s);
                        break Ok(());
                    }
                    Err(e) if e == "busy" && tries < 10 => {
                        tries += 1;
                        std::thread::sleep(std::time::Duration::from_millis(300));
                    }
                    Err(e) => break Err(e),
                }
            }
        })
        .await
    }

    /// Exposure and gain the camera uses now (manual or metered), and its lens position.
    fn current_exposure(&self, lens: &Lens) -> (i64, f32, Option<f32>) {
        let m = self.manual();
        let meta = self.meta();
        let lens_pos = if lens.has_af { m.focus.or(if meta.have & ffi::HAVE_LENS != 0 { Some(meta.lens) } else { None }) } else { None };
        if !m.auto && lens.manual {
            return (m.exposure_us, m.iso as f32 / 100.0, lens_pos);
        }
        if meta.have & ffi::HAVE_EXPOSURE != 0 && meta.exposure_us > 0 {
            (meta.exposure_us as i64, meta.gain.max(1.0), lens_pos)
        } else {
            (16_666, 2.0, lens_pos)
        }
    }

    fn still_controls(&self, lens: &Lens, us: i64, gain: f32, lens_pos: Option<f32>) -> Controls {
        let m = self.manual();
        let mut c = Controls { set: ffi::SET_AE | ffi::SET_EXPOSURE | ffi::SET_GAIN, ae: 0, exposure_us: us as i32, gain, ..Default::default() };
        c.set |= ffi::SET_DURATION;
        let d = (us + 1000).max(33_333);
        c.frame_duration_us = [d, d.max(66_666)];
        if let Some(p) = lens_pos {
            c.set |= ffi::SET_AF_MODE | ffi::SET_LENS;
            c.af_mode = 0;
            c.lens = p;
        }
        if lens.controls.contains_key("AwbEnable") {
            c.set |= ffi::SET_AWB;
            c.awb = 1;
            if let Some(g) = m.wb.kelvin().and_then(|k| lens.gains_for(k)) {
                c.awb = 0;
                c.set |= ffi::SET_GAINS;
                c.colour_gains = g;
            }
        }
        c
    }

    /// Takes photos: [plan] is one (exposure µs, gain) per frame, all at full size. Frames go to
    /// [each] as they come; the viewfinder comes back afterwards.
    async fn shoot(&self, lens: &Lens, plan: &[(i64, f32)], raw: bool, flash: bool, lens_pos: Option<f32>, each: &dyn Fn(usize, Grabbed)) -> Result<(), &'static str> {
        let first = plan.first().copied().ok_or(crate::i18n::t("Couldn't save. Try again."))?;
        if flash {
            sensors::set_torch(true);
        }
        let init = self.still_controls(lens, first.0, first.1, lens_pos);
        let t0 = glib::monotonic_time();
        let res = self.open_still(lens, raw, init).await;
        if debug() {
            eprintln!("capture: full-size session open in {} ms ({:?})", (glib::monotonic_time() - t0) / 1000, res.as_ref().err());
        }
        let mut result = Ok(());
        if res.is_err() {
            result = Err(crate::i18n::t("Couldn't open the camera"));
        } else {
            for (i, (us, gain)) in plan.iter().enumerate() {
                let from = if i == 0 { 3 } else { 0 };
                if i > 0 {
                    let c = self.still_controls(lens, *us, *gain, lens_pos);
                    self.set(&c);
                }
                let rx = self.grab(1, from, Some((*us as i32, *gain)), raw);
                // Long exposures take their time.
                let wait = std::time::Duration::from_millis(3000 + (*us as u64 / 1000) * 14);
                match glib::future_with_timeout(wait, rx.recv()).await {
                    Ok(Ok(g)) => {
                        if debug() {
                            eprintln!("capture: frame {i} {}x{} raw {:?} after {} ms · exposure {} µs (asked {us}) · gain {:.2} (asked {gain:.2})", g.w, g.h, g.raw.as_ref().map(|r| (r.w, r.h)), (glib::monotonic_time() - t0) / 1000, g.meta.exposure_us, g.meta.gain);
                        }
                        if i == 0 && self.0.shutter_sound.get() {
                            crate::app::feedback("camera-shutter");
                        }
                        each(i, g);
                    }
                    _ => {
                        result = Err(crate::i18n::t("Couldn't save. Try again."));
                        break;
                    }
                }
            }
        }
        *self.0.shared.grab.lock().unwrap() = None;
        if flash && !self.0.manual.borrow().torch {
            sensors::set_torch(false);
        }
        self.reopen();
        result
    }

    /// The EXIF orientation of a picture taken now (the lens's mounting and how the phone is held).
    pub fn photo_orientation(&self) -> u16 {
        let lens_cw = crate::camera::exif::degrees_for(self.0.state.borrow().orientation);
        let device = sensors::device_rotation().unwrap_or(0);
        crate::camera::exif::orientation_for(lens_cw + device)
    }

    /// Whether the flash fires for a photo now ([mode] OFF, AUTO or ON).
    async fn flash_for(&self, lens: &Lens, mode: &str) -> bool {
        if !lens.flash() {
            return false;
        }
        match mode {
            "ON" => true,
            "AUTO" => {
                let (us, gain, _) = self.current_exposure(lens);
                // Dark: a long exposure at a high gain.
                us as f32 * gain >= 30_000.0 * 6.0
            }
            _ => false,
        }
    }

    /// With the flash and automatic exposure: a pre-flash to measure with the light on.
    async fn preflash(&self) {
        sensors::set_torch(true);
        glib::timeout_future(std::time::Duration::from_millis(700)).await;
    }

    pub fn ccm_for(lens: &Lens) -> (Option<[f32; 9]>, Option<[f32; 2]>) {
        let list = crate::camera::dng::tuning_ccm(&lens.model);
        // The daylight matrix (the warmest above 5000 K, else the coolest there is).
        let pick = list.iter().filter(|(ct, _)| *ct >= 5000.0).min_by(|a, b| a.0.total_cmp(&b.0)).or_else(|| list.iter().max_by(|a, b| a.0.total_cmp(&b.0)));
        match pick {
            Some((ct, m)) => (Some(*m), lens.gains_for(*ct)),
            None => (None, None),
        }
    }

    fn spec(&self, lens: &Lens, jpeg: bool, raw: bool, quality: u32, flash: bool, name: String) -> SaveSpec {
        let (ccm, ccm_gains) = Self::ccm_for(lens);
        SaveSpec { jpeg, raw, quality, zoom: self.0.manual.borrow().zoom, orientation: self.photo_orientation(), flash, name, sensor: lens.model.clone(), ccm, ccm_gains }
    }

    /// One photo (or a bracketed series), saved as [format] (RAW_JPEG, RAW or JPEG).
    pub fn capture(&self, format: &str, raw_ok: bool, quality: u32, flash_mode: &str, bracket: Option<(u32, i32)>) {
        let Some(lens) = self.lens() else { return };
        if self.0.state.borrow().busy || !self.0.state.borrow().ready {
            return;
        }
        self.update(|s| {
            s.busy = true;
            s.error = None;
        });
        let me = self.clone();
        let format = format.to_string();
        let flash_mode = flash_mode.to_string();
        rt::spawn_local(async move {
            let flash = me.flash_for(&lens, &flash_mode).await;
            if flash && me.manual().auto {
                me.preflash().await;
            }
            let (us, gain, lens_pos) = me.current_exposure(&lens);
            let iso = (gain * 100.0).round() as i32;
            let plan: Vec<(i64, f32)> = match bracket {
                Some((n, step)) if n > 1 => {
                    let (imin, imax) = lens.iso.unwrap_or((100, 6400));
                    let (umin, umax) = lens.exposure_us.unwrap_or((1, 1_000_000));
                    capture::bracket_plan(us, iso, imin, imax, umin, umax, &capture::bracket_evs(n, step)).into_iter().map(|(u, i)| (u, i as f32 / 100.0)).collect()
                }
                _ => vec![(us, gain)],
            };
            let evs = bracket.filter(|b| b.0 > 1).map(|(n, s)| capture::bracket_evs(n, s));
            let raw = raw_ok && format != "JPEG";
            let jpeg = format != "RAW" || !raw;
            let total = plan.len();
            if total > 1 {
                me.update(|s| {
                    s.bracket_total = total;
                    s.bracket_done = 0;
                });
            }
            let base = crate::data::paths::new_name(true);
            let spec_base = me.spec(&lens, jpeg, raw, quality, flash, base.clone());
            let (tx, rx) = async_channel::unbounded::<(usize, Grabbed)>();
            let me2 = me.clone();
            let res = me
                .shoot(&lens, &plan, raw, flash, lens_pos, &|i, g| {
                    let _ = tx.try_send((i, g));
                    if total > 1 {
                        me2.update(|s| s.bracket_done = (i + 1).min(total - 1));
                    }
                })
                .await;
            drop(tx);
            me.update(|s| {
                s.busy = false;
                s.bracket_total = 0;
                s.saving = crate::i18n::t("Saving…").to_string();
                if let Err(e) = res {
                    s.error = Some(e);
                }
            });
            // Saved one by one off the main thread.
            let mut last = None;
            while let Ok((i, g)) = rx.recv().await {
                let mut spec = SaveSpec { name: base.clone(), ..spec_clone(&spec_base) };
                if let Some(e) = evs.as_ref().and_then(|e| e.get(i)) {
                    spec.name = format!("{base}_EV{}", if *e > 0 { format!("+{e}") } else { e.to_string() });
                }
                let files = rt::thread(move || capture::save(&g, &spec)).await;
                if files.is_empty() {
                    me.update(|s| s.error = Some(crate::i18n::t("Couldn't save. Try again.")));
                }
                if let Some(f) = files.first() {
                    last = Some(f.clone());
                }
            }
            me.update(|s| {
                s.saving.clear();
                if let Some(p) = last {
                    s.last = Some((p, false));
                }
            });
        });
    }

    /// One photo for another app: the JPEG goes to [done], nothing is saved.
    pub fn capture_for_app(&self, quality: u32, flash_mode: &str, done: Rc<dyn Fn(Vec<u8>)>) {
        let Some(lens) = self.lens() else { return };
        if self.0.state.borrow().busy || !self.0.state.borrow().ready {
            return;
        }
        self.update(|s| s.busy = true);
        let me = self.clone();
        let flash_mode = flash_mode.to_string();
        rt::spawn_local(async move {
            let flash = me.flash_for(&lens, &flash_mode).await;
            if flash && me.manual().auto {
                me.preflash().await;
            }
            let (us, gain, lens_pos) = me.current_exposure(&lens);
            let spec = me.spec(&lens, true, false, quality, flash, String::new());
            let got: Rc<RefCell<Option<Grabbed>>> = Rc::new(RefCell::new(None));
            let g2 = got.clone();
            let res = me.shoot(&lens, &[(us, gain)], false, flash, lens_pos, &move |_, g| *g2.borrow_mut() = Some(g)).await;
            me.update(|s| {
                s.busy = false;
                if let Err(e) = res {
                    s.error = Some(e);
                }
            });
            if let Some(g) = got.take() {
                if let Some(bytes) = rt::thread(move || capture::jpeg_bytes(&g, &spec)).await {
                    done(bytes);
                }
            }
        });
    }

    /// Night mode: a burst merged into one JPEG.
    pub fn capture_night(&self, preset: night::Preset, quality: u32) {
        let Some(lens) = self.lens() else { return };
        if self.0.state.borrow().busy || !self.0.state.borrow().ready {
            return;
        }
        let n = preset.frames();
        self.update(|s| {
            s.busy = true;
            s.night_total = n;
            s.night_frames = 0;
            s.error = None;
        });
        let me = self.clone();
        rt::spawn_local(async move {
            let (us, gain, lens_pos) = me.current_exposure(&lens);
            let (imin, imax) = lens.iso.unwrap_or((100, 6400));
            let (umin, umax) = lens.exposure_us.unwrap_or((1, 1_000_000));
            let (t, iso) = if lens.manual { night::plan(us, (gain * 100.0).round() as i32, imin, imax, umin, umax, preset) } else { (us, (gain * 100.0) as i32) };
            let plan = vec![(t, iso as f32 / 100.0); n];
            let spec = me.spec(&lens, true, false, quality, false, crate::data::paths::new_name(true) + "_NIGHT");
            // The merge runs on its own thread, a frame at a time.
            let (tx, rx) = std::sync::mpsc::channel::<Grabbed>();
            let merged = rt::thread(move || {
                let mut merger: Option<night::Merger> = None;
                let mut reference: Option<Vec<night::Plane>> = None;
                let mut meta = Meta::default();
                let (mut w, mut h) = (0u32, 0u32);
                while let Ok(g) = rx.recv() {
                    let lum = night::luma(&g.rgbx, g.w as usize, g.h as usize, g.stride as usize);
                    let pyr = night::pyramid(lum, 48);
                    match (&mut merger, &reference) {
                        (Some(m), Some(r)) => {
                            let s = night::estimate(r, &pyr, preset.max_shift(), 200_000);
                            if s.error <= preset.max_error() {
                                m.add(&g.rgbx, g.stride as usize, s, night::threshold_for(s.error));
                            }
                        }
                        _ => {
                            merger = Some(night::Merger::new(&g.rgbx, g.w as usize, g.h as usize, g.stride as usize));
                            reference = Some(pyr);
                            meta = g.meta;
                            w = g.w;
                            h = g.h;
                        }
                    }
                }
                merger.map(|m| (m.rgb(), w, h, m.count, meta))
            });
            let me2 = me.clone();
            let res = me
                .shoot(&lens, &plan, false, false, lens_pos, &|i, g| {
                    let _ = tx.send(g);
                    me2.update(|s| s.night_frames = i + 1);
                })
                .await;
            drop(tx);
            me.update(|s| s.night_frames = n);
            let out = merged.await;
            let mut saved = None;
            let mut count = 0;
            if let Some((rgb, w, h, c, meta)) = out {
                count = c;
                let zoom = spec.zoom;
                saved = rt::thread(move || {
                    let (rgb, w, h) = if zoom > 1.0 {
                        let (r, w2, h2) = frames::crop_rotate_rgb(&rgb, w as usize, h as usize, zoom, 0);
                        (r, w2 as u32, h2 as u32)
                    } else {
                        (rgb, w, h)
                    };
                    capture::save_rgb(rgb, w, h, &spec, &meta)
                })
                .await;
            }
            me.update(|s| {
                s.busy = false;
                s.night_total = 0;
                s.night_frames = 0;
                if let Some(p) = saved {
                    s.last = Some((p, false));
                    s.last_night_merged = count;
                } else if res.is_err() || count == 0 {
                    s.error = Some(crate::i18n::t("Couldn't save. Try again."));
                }
            });
        });
    }

    /// The next full frame from the open session, once [settle] more frames have gone by.
    pub async fn next_frame(&self, settle: u32, timeout_ms: u64) -> Option<Grabbed> {
        let seq = self.meta().sequence;
        let rx = self.grab(1, seq + settle, None, false);
        let r = glib::future_with_timeout(std::time::Duration::from_millis(timeout_ms), rx.recv()).await;
        *self.0.shared.grab.lock().unwrap() = None;
        r.ok()?.ok()
    }

    /// Waits until the viewfinder shows frames (false after [timeout_ms]).
    pub async fn wait_ready(&self, timeout_ms: u64) -> bool {
        let start = glib::monotonic_time();
        loop {
            let st = self.state();
            if st.ready && st.open_key.is_some() {
                return true;
            }
            if st.error.is_some() || glib::monotonic_time() - start > timeout_ms as i64 * 1000 {
                return false;
            }
            glib::timeout_future(std::time::Duration::from_millis(50)).await;
        }
    }

    // ---------- Video ----------

    pub fn toggle_recording(&self, hevc: bool) {
        if self.0.state.borrow().recording {
            self.stop_recording();
        } else {
            self.start_recording(hevc);
        }
    }

    fn start_recording(&self, hevc: bool) {
        let Some(setup) = self.setup() else { return };
        if !self.0.state.borrow().ready || self.0.state.borrow().busy || setup.mode != Mode::Video {
            return;
        }
        let lens_cw = crate::camera::exif::degrees_for(self.0.state.borrow().orientation);
        let cw = lens_cw + sensors::device_rotation().unwrap_or(0);
        // The rate the camera really gives (frames are stamped as they come in any case).
        let measured = (self.0.shared.fps.load(std::sync::atomic::Ordering::Relaxed) as f64 / 100.0).round() as u32;
        let fps = if (10..=120).contains(&measured) { measured } else if setup.fps > 0 { setup.fps } else { 30 };
        let path = crate::data::paths::unique(&crate::data::paths::videos_dir(), &crate::data::paths::new_name(false), ".mp4");
        let hevc = hevc && recorder::hevc_available();
        // On a thread: the microphone may take seconds. Until it runs the button does nothing, and leaving drops it.
        let (start, there) = Start::new(&path, move |p| Recorder::video(p, setup.size.0, setup.size.1, fps, hevc, cw, true));
        let id = self.0.starts.get() + 1;
        self.0.starts.set(id);
        self.0.starting.replace(Some(start));
        self.update(|s| {
            s.busy = true;
            s.no_sound = None;
        });
        let me = self.clone();
        rt::spawn_local(async move {
            let _ = glib::future_with_timeout(std::time::Duration::from_secs(10), there.recv()).await;
            if me.0.starts.get() != id {
                return;
            }
            let Some(start) = me.0.starting.take() else { return };
            if !me.0.state.borrow().ready {
                // (The camera went away meanwhile.)
                drop(start);
                me.update(|s| s.busy = false);
                return;
            }
            match start.film() {
                Ok(film) => me.recording_runs(film),
                Err(e) => {
                    eprintln!("recording: {e}");
                    me.update(|s| {
                        s.busy = false;
                        s.error = Some(crate::i18n::t("Couldn't save. Try again."));
                    });
                }
            }
        });
    }

    fn recording_runs(&self, film: Recorder) {
        let film = Arc::new(film);
        *self.0.shared.record.lock().unwrap() = Some(film.clone());
        self.0.recorder.replace(Some(film));
        if self.0.shutter_sound.get() {
            crate::app::feedback("camera-shutter");
        }
        self.update(|s| {
            s.busy = false;
            s.recording = true;
            s.record_start = glib::monotonic_time();
        });
        let me = self.clone();
        glib::timeout_add_local(std::time::Duration::from_millis(500), move || {
            let e = match me.0.recorder.borrow().as_ref() {
                Some(r) => r.no_sound(),
                None => return glib::ControlFlow::Break,
            };
            let Some(e) = e else { return glib::ControlFlow::Continue };
            me.update(|s| s.no_sound = Some(crate::i18n::t(e)));
            glib::ControlFlow::Break
        });
        crate::ui::window::inhibit(true);
    }

    pub fn stop_recording(&self) {
        *self.0.shared.record.lock().unwrap() = None;
        let Some(film) = self.0.recorder.take() else { return };
        crate::ui::window::inhibit(false);
        self.update(|s| {
            s.recording = false;
            s.saving = crate::i18n::t("Saving…").to_string();
        });
        let path = film.path.clone();
        let done = recorder::complete(film, |whole, no_sound| (whole, no_sound));
        // (CameraCtrl stays until it's saved, also when its window was closed.)
        let hold = crate::app::get().map(|a| gtk::gio::prelude::ApplicationExtManual::hold(&a));
        let me = self.clone();
        rt::spawn_local(async move {
            let (ok, no_sound) = done.recv().await.unwrap_or((false, None));
            me.update(|s| {
                s.saving.clear();
                s.no_sound = no_sound.map(crate::i18n::t);
                if ok {
                    s.last = Some((path, true));
                } else {
                    s.error = Some(crate::i18n::t("Couldn't save. Try again."));
                }
            });
            drop(hold);
        });
    }

    // ---------- Codes ----------

    pub fn set_scanning(&self, on: bool) {
        self.0.scan_on.set(on);
        if !on {
            self.update(|s| s.scanned = None);
        }
    }

    pub fn resume_scan(&self) {
        self.update(|s| s.scanned = None);
    }

    fn scan(&self, f: Arc<Rgbx>) {
        self.0.scan_busy.store(true, std::sync::atomic::Ordering::Relaxed);
        let busy = self.0.scan_busy.clone();
        let me = self.clone();
        rt::spawn_local(async move {
            let found = rt::thread(move || {
                let (l, w, h) = frames::luma_small(&f, 960);
                crate::scan::decode(l, w, h)
            })
            .await;
            // A few looks a second are plenty.
            glib::timeout_future(std::time::Duration::from_millis(150)).await;
            busy.store(false, std::sync::atomic::Ordering::Relaxed);
            if let Some(s) = found {
                if me.0.scan_on.get() && me.0.state.borrow().scanned.is_none() {
                    me.update(|st| st.scanned = Some(s));
                }
            }
        });
    }
}

/// CAMERACTRL_DEBUG=1: frame rates, exposure and timings on stderr (numbers only, no pictures).
pub fn debug() -> bool {
    crate::test_env_os("CAMERACTRL_DEBUG").is_some()
}

fn spec_clone(s: &SaveSpec) -> SaveSpec {
    SaveSpec { jpeg: s.jpeg, raw: s.raw, quality: s.quality, zoom: s.zoom, orientation: s.orientation, flash: s.flash, name: s.name.clone(), sensor: s.sensor.clone(), ccm: s.ccm, ccm_gains: s.ccm_gains }
}

/// The line under the viewfinder in Video mode: what is used.
fn video_extras(s: &Setup) -> String {
    if s.mode != Mode::Video {
        return String::new();
    }
    format!("{} fps", if s.fps > 0 { s.fps } else { 30 })
}
