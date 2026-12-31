// SPDX-License-Identifier: GPL-3.0-only
//! Interval shooting (IntervalPlan.kt): when a run stops, and its schedule. Slot k is due
//! interval × k after the start on the monotonic clock; a slot that is over (more than a quarter
//! interval late) is skipped instead of being shot in a hurry.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopRule {
    AfterShots(u32),
    AfterTime(u64),
    Never,
}

impl StopRule {
    pub fn encode(&self) -> String {
        match self {
            StopRule::AfterShots(n) => format!("shots:{n}"),
            StopRule::AfterTime(ms) => format!("time:{ms}"),
            StopRule::Never => "never".into(),
        }
    }
    pub fn decode(s: &str) -> Option<StopRule> {
        if s == "never" {
            return Some(StopRule::Never);
        }
        let (kind, value) = s.split_once(':')?;
        match kind {
            "shots" => value.parse::<u32>().ok().filter(|v| *v > 0).map(StopRule::AfterShots),
            "time" => value.parse::<u64>().ok().filter(|v| *v > 0).map(StopRule::AfterTime),
            _ => None,
        }
    }
}

/// The stop choices offered (CaptureModes.kt STOP_CHOICES).
pub const STOP_CHOICES: [StopRule; 10] = [
    StopRule::AfterShots(50),
    StopRule::AfterShots(100),
    StopRule::AfterShots(300),
    StopRule::AfterShots(600),
    StopRule::AfterTime(10 * 60_000),
    StopRule::AfterTime(30 * 60_000),
    StopRule::AfterTime(60 * 60_000),
    StopRule::AfterTime(2 * 60 * 60_000),
    StopRule::AfterTime(4 * 60 * 60_000),
    StopRule::Never,
];

/// Frames per second of a timelapse video.
pub const FPS: u32 = 30;

#[derive(Clone, Copy, Debug)]
pub struct Plan {
    pub interval_ms: u64,
    pub stop: StopRule,
}

impl Plan {
    pub fn grace(&self) -> u64 {
        self.interval_ms / 4
    }
    pub fn slot_time(&self, start: i64, slot: i64) -> i64 {
        start + slot * self.interval_ms as i64
    }
    /// The slot to wait for next, at [now], after slot [last] was shot (-1 before the first).
    pub fn next_slot(&self, start: i64, last: i64, now: i64) -> i64 {
        let elapsed = now - start - self.grace() as i64;
        let first_not_over = if elapsed <= 0 { 0 } else { (elapsed + self.interval_ms as i64 - 1) / self.interval_ms as i64 };
        (last + 1).max(first_not_over)
    }
    pub fn finished(&self, slot: i64, shots: u32) -> bool {
        match self.stop {
            StopRule::AfterShots(n) => shots >= n,
            StopRule::AfterTime(ms) => slot as u64 * self.interval_ms >= ms,
            StopRule::Never => false,
        }
    }
    pub fn expected_shots(&self) -> Option<u32> {
        match self.stop {
            StopRule::AfterShots(n) => Some(n),
            StopRule::AfterTime(ms) => Some(((ms + self.interval_ms - 1) / self.interval_ms).max(1) as u32),
            StopRule::Never => None,
        }
    }
    pub fn expected_duration_ms(&self) -> Option<u64> {
        self.expected_shots().map(|n| (n.max(1) - 1) as u64 * self.interval_ms)
    }
}

/// The length of a timelapse video of [shots] frames.
pub fn video_ms(shots: u32) -> u64 {
    shots as u64 * 1000 / FPS as u64
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rules() {
        for r in STOP_CHOICES {
            assert_eq!(StopRule::decode(&r.encode()), Some(r));
        }
        assert_eq!(StopRule::decode("shots:0"), None);
        assert_eq!(StopRule::decode("x"), None);
    }
    #[test]
    fn schedule() {
        let p = Plan { interval_ms: 1000, stop: StopRule::AfterTime(10_000) };
        assert_eq!(p.expected_shots(), Some(10));
        assert_eq!(p.next_slot(0, -1, 0), 0);
        // Late by more than a quarter: that slot is skipped.
        assert_eq!(p.next_slot(0, 0, 1300), 2);
        assert_eq!(p.next_slot(0, 0, 1200), 1);
        assert!(p.finished(10, 0));
        assert!(!p.finished(9, 0));
        assert_eq!(video_ms(300), 10_000);
    }
}

// ---------- The run (IntervalRunner.kt, IntervalService.kt) ----------

use std::cell::RefCell;
use std::sync::Arc;

use gtk::prelude::*;
use gtk::{gio, glib};

use crate::camera::Lens;
use crate::camera::capture::{self, SaveSpec};
use crate::camera::controller::{Controller, Manual, Mode, Setup};
use crate::camera::frames::{self, Rgbx};
use crate::camera::recorder::Recorder;
use crate::i18n::{f, plural, t};

#[derive(Clone)]
pub struct RunConfig {
    pub lens: Lens,
    pub manual: Manual,
    pub orientation: u16,
    pub plan: Plan,
    pub video: bool,
    pub uhd: bool,
    pub hevc: bool,
    pub quality: u32,
    pub shutter_sound: bool,
}

/// What the run screen shows.
#[derive(Clone)]
pub struct RunState {
    pub cfg: RunConfig,
    pub shots: u32,
    /// Monotonic ms of the start and the next shot.
    pub started: i64,
    pub next_at: i64,
    pub finishing: bool,
    pub thumb: Option<Arc<Rgbx>>,
}

struct Run {
    state: RunState,
    /// The run's own camera (kept here as long as the run goes on).
    _ctl: Controller,
    stop: bool,
    recorder: Option<Arc<Recorder>>,
    video_path: Option<std::path::PathBuf>,
    /// Keeps CameraCtrl running with its window closed; released when the run ends.
    _hold: Option<gio::ApplicationHoldGuard>,
}

thread_local! {
    static RUN: RefCell<Option<Run>> = const { RefCell::new(None) };
    static RESULT: RefCell<Option<(String, bool, i64)>> = const { RefCell::new(None) };
}

pub fn run_active() -> bool {
    RUN.with(|r| r.borrow().is_some())
}

pub fn state() -> Option<RunState> {
    RUN.with(|r| r.borrow().as_ref().map(|r| r.state.clone()))
}

/// The last run's result, shown for 8 seconds over the viewfinder.
pub fn last_result() -> Option<String> {
    RESULT.with(|r| r.borrow().as_ref().filter(|(_, _, at)| now() - at < 8000).map(|(s, _, _)| s.clone()))
}

pub fn last_failed() -> bool {
    RESULT.with(|r| r.borrow().as_ref().map(|(_, e, _)| *e).unwrap_or(false))
}

fn now() -> i64 {
    glib::monotonic_time() / 1000
}

fn emit() {
    crate::events::emit(crate::events::Event::Interval);
}

fn notify(on: bool) {
    let Some(app) = crate::app::get() else { return };
    if on {
        let n = gio::Notification::new(t("Interval shooting"));
        n.set_body(Some(t("CameraCtrl is using the camera for your interval run. Tap Stop to end it.")));
        n.add_button(t("Stop"), "app.interval-stop");
        n.set_default_action("app.activate");
        app.send_notification(Some("interval"), &n);
    } else {
        app.withdraw_notification("interval");
    }
}

/// Starts a run: it has the camera until it ends or Stop is pressed, also with the window
/// closed or the screen off (the phone is kept from suspending meanwhile).
pub fn start(cfg: RunConfig) {
    if run_active() {
        return;
    }
    let ctl = Controller::new();
    ctl.set_shutter_sound(cfg.shutter_sound);
    let mut m = cfg.manual.clone();
    m.torch = false;
    ctl.set_manual(m);
    let st = RunState { cfg: cfg.clone(), shots: 0, started: now(), next_at: now(), finishing: false, thumb: None };
    let hold = crate::app::get().map(|a| a.hold());
    RUN.with(|r| r.replace(Some(Run { state: st, _ctl: ctl.clone(), stop: false, recorder: None, video_path: None, _hold: hold })));
    RESULT.with(|r| r.replace(None));
    crate::ui::window::inhibit(true);
    notify(true);
    emit();
    crate::rt::spawn_local(run(cfg, ctl));
}

pub fn stop() {
    RUN.with(|r| {
        if let Some(run) = r.borrow_mut().as_mut() {
            run.stop = true;
        }
    });
    emit();
}

fn stopped() -> bool {
    RUN.with(|r| r.borrow().as_ref().map(|r| r.stop).unwrap_or(true))
}

fn update(f: impl FnOnce(&mut Run)) {
    RUN.with(|r| {
        if let Some(run) = r.borrow_mut().as_mut() {
            f(run);
        }
    });
    emit();
}

/// Sleeps until [at] (monotonic ms) or Stop.
async fn sleep_until(at: i64) {
    while !stopped() {
        let left = at - now();
        if left <= 0 {
            return;
        }
        glib::timeout_future(std::time::Duration::from_millis(left.min(250) as u64)).await;
    }
}

async fn run(cfg: RunConfig, ctl: Controller) {
    let setup = Setup { lens: cfg.lens.id.clone(), mode: Mode::Interval, size: cfg.lens.still, fps: 0 };
    // Short intervals keep the camera open; longer ones open it for each shot.
    let keep_open = cfg.plan.interval_ms <= 10_000;
    let start = now();
    let mut last: i64 = -1;
    let mut shots: u32 = 0;
    let mut failed = false;
    let mut focus_locked = cfg.manual.focus.is_some() || !cfg.lens.has_af;
    loop {
        let slot = cfg.plan.next_slot(start, last, now());
        if cfg.plan.finished(slot, shots) || stopped() {
            break;
        }
        let at = cfg.plan.slot_time(start, slot);
        update(|r| r.state.next_at = at);
        if !keep_open || ctl.setup().is_none() {
            // Opened ahead of time, so the exposure has settled when the slot comes.
            sleep_until(at - 1500).await;
            if stopped() {
                break;
            }
            ctl.open(setup.clone());
            if !ctl.wait_ready(6000).await {
                failed = true;
                break;
            }
        }
        sleep_until(at).await;
        if stopped() {
            break;
        }
        let settle = if ctl.meta().sequence < 10 { 10 } else { 1 };
        let Some(g) = ctl.next_frame(settle, 8000).await else {
            failed = true;
            break;
        };
        if cfg.shutter_sound {
            crate::app::feedback("camera-shutter");
        }
        // After the first shot the focus stays where it is.
        if !focus_locked {
            let meta = g.meta;
            if meta.have & crate::camera::ffi::HAVE_LENS != 0 {
                let mut m = ctl.manual();
                m.focus = Some(meta.lens);
                ctl.set_manual(m);
            }
            focus_locked = true;
        }
        if !keep_open {
            ctl.close();
        }
        last = slot;
        shots += 1;
        let thumb = Arc::new(frames::subsample(&g.rgbx, g.w, g.h, g.stride, (g.w / 640).max(1)));
        update(|r| {
            r.state.shots = shots;
            r.state.thumb = Some(thumb);
        });
        let ok = if cfg.video { add_frame(&cfg, g).await } else { save_photo(&cfg, g).await };
        if !ok {
            failed = true;
            break;
        }
    }
    ctl.close();
    update(|r| r.state.finishing = true);
    let mut result = None;
    if cfg.video {
        if let Some(done) = finish_film() && let Ok(Some(frames)) = done.recv().await {
            result = Some(f("Timelapse saved: {n} frames", &[("n", &frames)]));
        }
    } else if shots > 0 {
        result = Some(plural(shots as i64, "{n} photo saved", "{n} photos saved", &[]));
    }
    let err = failed && result.is_none();
    let text = if err { Some(t("Couldn't start interval shooting. Try again with CameraCtrl on screen.").to_string()) } else { result };
    RESULT.with(|r| r.replace(text.map(|s| (s, err, now()))));
    RUN.with(|r| r.replace(None));
    crate::ui::window::inhibit(false);
    notify(false);
    emit();
}

/// Completes the timelapse video of the run and gives it its name. Gives the number of its frames, or None when there is
/// nothing to keep.
pub fn finish_film() -> Option<async_channel::Receiver<Option<u64>>> {
    let (film, path) = RUN.with(|r| r.borrow_mut().as_mut().map(|r| (r.recorder.take(), r.video_path.take())))?;
    let (film, path) = (film?, path?);
    let frames = film.frames();
    Some(crate::camera::recorder::complete(film, move |whole, _| {
        if whole && frames > 0 {
            let fin = crate::data::paths::unique(&crate::data::paths::videos_dir(), &path.file_name().and_then(|n| n.to_str()).unwrap_or("x").trim_start_matches('.').trim_end_matches(".part").trim_end_matches(".mp4").to_string(), ".mp4");
            return std::fs::rename(&path, &fin).is_ok().then_some(frames);
        }
        let _ = std::fs::remove_file(&path);
        None
    }))
}

async fn save_photo(cfg: &RunConfig, g: capture::Grabbed) -> bool {
    let (ccm, ccm_gains) = Controller::ccm_for(&cfg.lens);
    let spec = SaveSpec { jpeg: true, raw: false, quality: cfg.quality, zoom: cfg.manual.zoom, orientation: cfg.orientation, flash: false, name: crate::data::paths::new_name(true), sensor: cfg.lens.model.clone(), ccm, ccm_gains };
    !crate::rt::thread(move || capture::save(&g, &spec)).await.is_empty()
}

/// A frame of the timelapse: the middle 16:9 of the picture, scaled into the video.
async fn add_frame(cfg: &RunConfig, g: capture::Grabbed) -> bool {
    let (w, h) = (g.w, g.h);
    let ch = ((w as u64 * 9 / 16) as u32).min(h) & !1;
    let cw = w & !1;
    let y0 = (h - ch) / 2;
    let rec = RUN.with(|r| r.borrow().as_ref().and_then(|r| r.recorder.clone()));
    let rec = match rec {
        Some(r) => r,
        None => {
            let (vw, vh) = if cfg.uhd { (3840, 2160) } else { (1920, 1080) };
            let name = format!(".{}_TIMELAPSE.mp4.part", crate::data::paths::new_name(false));
            let path = crate::data::paths::videos_dir().join(name);
            let cw2 = crate::camera::exif::degrees_for(cfg.orientation as i32);
            let hevc = cfg.hevc && crate::camera::recorder::hevc_available();
            let p2 = path.clone();
            let made = crate::rt::thread(move || Recorder::timelapse(&p2, cw, ch, vw, vh, hevc, cw2)).await;
            match made {
                Ok(r) => {
                    let r = Arc::new(r);
                    update(|run| {
                        run.recorder = Some(r.clone());
                        run.video_path = Some(path);
                    });
                    r
                }
                Err(e) => {
                    eprintln!("timelapse: {e}");
                    return false;
                }
            }
        }
    };
    crate::rt::thread(move || {
        let row = (cw * 4) as usize;
        let mut buf = vec![0u8; row * ch as usize];
        for y in 0..ch as usize {
            let s = (y0 as usize + y) * g.stride as usize;
            buf[y * row..(y + 1) * row].copy_from_slice(&g.rgbx[s..s + row]);
        }
        rec.push_owned(buf);
    })
    .await;
    true
}
