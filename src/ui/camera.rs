// SPDX-License-Identifier: GPL-3.0-only
//! The viewfinder (CameraScreen.kt): the format, timer, grid, flash and torch at the top, the
//! picture with its aids, the lens row, the pro controls or the mode's own options, the shutter
//! row and the modes. It opens straight into the camera.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use adw::prelude::*;
use gtk::{gdk, glib};

use crate::camera::closeup::{self, FocusLens, Tracker};
use crate::camera::controller::{Controller, EV_STEP, EV_STEPS, MAX_ZOOM, Manual, Mode, Setup, Wb};
use crate::camera::frames::{self, Rgbx};
use crate::camera::{Lens, ffi, night, sensors};
use crate::data::settings::{self, Settings};
use crate::events::{self, Event};
use crate::i18n::{f, plural, t};
use crate::interval::{self, Plan, StopRule};
use crate::rt;
use crate::ui::viewfinder::{self, Viewfinder};
use crate::ui::widgets::*;
use crate::ui::window::{Launch, Window};

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProTab {
    Iso,
    Shutter,
    Focus,
    Wb,
    Ev,
}

/// Where CameraCtrl came from when it switched for a close-up.
#[derive(Clone)]
struct CloseUpState {
    from_key: String,
    from: FocusLens,
    macro_lens: FocusLens,
}

struct P {
    win: Window,
    page: adw::NavigationPage,
    ctl: Controller,
    stack: gtk::Stack,
    vf: Viewfinder,
    aspect: gtk::AspectFrame,
    aids: gtk::DrawingArea,
    hist: gtk::DrawingArea,
    countdown: gtk::Label,
    top_tags: gtk::Box,
    bottom_tags: gtk::Box,
    top_bar: gtk::Box,
    lens_row: gtk::Box,
    panel: gtk::Box,
    shutter_row: gtk::Box,
    modes: gtk::Box,
    review_pic: gtk::Picture,
    run_box: gtk::Box,
    mode: Cell<Mode>,
    lens_key: RefCell<Option<String>>,
    lens_pinned: Cell<bool>,
    pro: Cell<bool>,
    pro_tab: Cell<ProTab>,
    active: Cell<bool>,
    count: Cell<u32>,
    focus_point: Cell<Option<(f64, f64, i64)>>,
    latest: RefCell<Option<Arc<Rgbx>>>,
    hist_bins: RefCell<Option<Vec<u32>>>,
    tilt: Cell<Option<f32>>,
    review: RefCell<Option<Vec<u8>>>,
    taps: RefCell<Vec<i64>>,
    timers: RefCell<Vec<glib::SourceId>>,
    /// The few-times-a-second tick, only while the viewfinder is on (no wake-ups behind Settings,
    /// You or a hidden window).
    ticker: RefCell<Option<glib::SourceId>>,
    aids_busy: Cell<bool>,
    zoom_start: Cell<f32>,
    closeup: RefCell<Option<CloseUpState>>,
    closeup_paused: Cell<bool>,
    tracker: RefCell<Tracker>,
    switch_since: Cell<i64>,
    last_shown: RefCell<Option<std::path::PathBuf>>,
    thumb: RefCell<Option<gdk::Texture>>,
    keys_grabbed: Cell<bool>,
    /// Over the whole page, for the easter egg.
    egg_layer: gtk::Overlay,
}

#[derive(Clone)]
pub struct CameraPage(Rc<P>);

fn now_ms() -> i64 {
    glib::monotonic_time() / 1000
}

/// A panel over the shutter gives way to the picture and the shutter: it scrolls when it is high (large text, or the phone
/// on its side), instead of pushing them off the screen.
fn panel_scroll(child: &gtk::Widget) -> gtk::ScrolledWindow {
    // (External: the room a scrollbar asks for pushed the modes off the screen on its side.)
    gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vscrollbar_policy(gtk::PolicyType::External).propagate_natural_height(true).max_content_height(300).child(child).build()
}

fn ink_label(text: &str, classes: &[&str]) -> gtk::Label {
    let l = gtk::Label::new(Some(text));
    for c in classes {
        l.add_css_class(c);
    }
    l
}

/// A small rounded label over the picture (Tag).
fn tag(text: &str, kind: &str) -> gtk::Label {
    let l = ink_label(text, &["cam-tag", kind]);
    l.set_halign(gtk::Align::Center);
    l.set_wrap(true);
    l.set_max_width_chars(34);
    l.set_justify(gtk::Justification::Center);
    l
}

/// A pill (Pill): accent when active.
fn pill(text: &str, active: bool, enabled: bool, on: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder().label(text).css_classes(["cam-pill"]).sensitive(enabled).build();
    if active {
        b.add_css_class("active");
    }
    b.connect_clicked(move |_| on());
    b
}

/// A row that scrolls sideways on a narrow phone: the chosen one is always shown whole (SCAN sat half off the edge, and
/// "10 min" out of sight after a tap on it). Done after the new buttons have their places, on the second frame.
fn show_chosen(row: &gtk::Box) {
    let ticks = Cell::new(0u8);
    row.add_tick_callback(move |row, _| {
        ticks.set(ticks.get() + 1);
        if ticks.get() < 2 {
            return glib::ControlFlow::Continue;
        }
        let sw = row.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>();
        let mut c = row.first_child();
        while let (Some(ch), Some(sw)) = (c.clone(), sw.as_ref()) {
            if ch.has_css_class("active") {
                if let Some(b) = ch.compute_bounds(row) {
                    let adj = sw.hadjustment();
                    let (x0, x1, page) = (b.x() as f64, (b.x() + b.width()) as f64, adj.page_size());
                    if x0 < adj.value() || x1 > adj.value() + page {
                        adj.set_value(((x0 + x1 - page) / 2.0).clamp(adj.lower(), (adj.upper() - page).max(adj.lower())));
                    }
                }
                break;
            }
            c = ch.next_sibling();
        }
        glib::ControlFlow::Break
    });
}

fn icon_toggle(icon: &str, label: &str, active: bool, badge: Option<String>, on: impl Fn() + 'static) -> gtk::Widget {
    let b = gtk::Button::builder().css_classes(["cam-icon"]).tooltip_text(label).build();
    b.update_property(&[gtk::accessible::Property::Label(label)]);
    let i = gtk::Image::from_icon_name(icon);
    i.set_pixel_size(22);
    if active {
        b.add_css_class("active");
    }
    let o = gtk::Overlay::new();
    o.set_child(Some(&i));
    if let Some(t) = badge {
        let l = ink_label(&t, &["cam-badge"]);
        l.set_halign(gtk::Align::End);
        l.set_valign(gtk::Align::End);
        o.add_overlay(&l);
    }
    b.set_child(Some(&o));
    b.connect_clicked(move |_| on());
    b.upcast()
}

fn shutter_label(us: i64) -> String {
    if us >= 300_000 { format!("{}s", crate::i18n::one_decimal(us as f64 / 1e6)) } else { format!("1/{}", (1e6 / us.max(1) as f64).round() as i64) }
}

fn focus_label(lens: &Lens, v: f32) -> String {
    // The soft ISP's lens positions aren't in real units: shown as a share of the range.
    if v < 0.01 { "∞".into() } else { format!("{:.0}", v / lens.lens_max.max(1.0) * 100.0) }
}

fn ev_label(ev: i32) -> String {
    let v = ev as f32 * EV_STEP;
    if v.abs() < 0.01 { "0".into() } else { format!("{:+.1}", v) }
}

fn wb_label(w: Wb) -> &'static str {
    match w {
        Wb::Auto => t("AUTO"),
        Wb::Daylight => t("Daylight"),
        Wb::Cloudy => t("Cloudy"),
        Wb::Shade => t("Shade"),
        Wb::Twilight => t("Twilight"),
        Wb::Fluorescent => t("Fluorescent"),
        Wb::WarmFluorescent => t("Warm fluorescent"),
        Wb::Incandescent => t("Tungsten"),
    }
}

pub fn seconds_label(s: u32) -> String {
    if s >= 60 && s % 60 == 0 { f("{n} min", &[("n", &(s / 60))]) } else { f("{n} s", &[("n", &s)]) }
}

pub fn stop_label(r: StopRule) -> String {
    match r {
        StopRule::AfterShots(n) => plural(n as i64, "{n} shot", "{n} shots", &[]),
        StopRule::AfterTime(ms) if ms >= 3_600_000 => f("{n} h", &[("n", &(ms / 3_600_000))]),
        StopRule::AfterTime(ms) => f("{n} min", &[("n", &(ms / 60_000))]),
        StopRule::Never => t("UNTIL I STOP").to_string(),
    }
}

pub fn duration_label(ms: u64) -> String {
    let s = ms / 1000;
    let (h, m, sec) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{sec:02}") } else { format!("{m}:{sec:02}") }
}

/// The video size for a lens (chooseVideo): the largest 16:9 size up to 4K or 1080p.
fn choose_video(lens: &Lens, uhd: bool) -> (u32, u32) {
    let limit = if uhd { 3840 } else { 1920 };
    lens.video_sizes().into_iter().filter(|(w, _)| *w <= limit).max_by_key(|(w, h)| *w as u64 * *h as u64).unwrap_or((1920, 1080))
}

/// A frame rate the lens can record (24 or 30; 60 where its frames can be that short).
fn video_fps(lens: &Lens, want: u32) -> u32 {
    if lens.video_rates().contains(&want) { want } else { 30 }
}

impl CameraPage {
    pub fn new(win: &Window) -> CameraPage {
        let ctl = Controller::new();
        let stack = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).hhomogeneous(false).vhomogeneous(false).build();
        stack.add_css_class("camera");
        let vf = Viewfinder::default();
        vf.set_hexpand(true);
        vf.set_vexpand(true);
        let aids = gtk::DrawingArea::builder().can_target(false).build();
        let hist = gtk::DrawingArea::builder().content_width(120).content_height(56).halign(gtk::Align::Start).valign(gtk::Align::Start).margin_start(10).margin_top(10).can_target(false).visible(false).build();
        hist.add_css_class("cam-hist");
        let countdown = ink_label("", &["cam-countdown"]);
        countdown.set_halign(gtk::Align::Center);
        countdown.set_valign(gtk::Align::Center);
        countdown.set_can_target(false);
        let top_tags = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).halign(gtk::Align::Center).valign(gtk::Align::Start).margin_top(10).margin_start(60).margin_end(60).build();
        let bottom_tags = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).halign(gtk::Align::Center).valign(gtk::Align::End).margin_bottom(10).can_target(false).build();
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&vf));
        overlay.add_overlay(&aids);
        overlay.add_overlay(&hist);
        overlay.add_overlay(&countdown);
        overlay.add_overlay(&top_tags);
        overlay.add_overlay(&bottom_tags);
        let aspect = gtk::AspectFrame::builder().ratio(0.75).obey_child(false).xalign(0.5).yalign(0.5).child(&overlay).hexpand(true).vexpand(true).build();
        aspect.add_css_class("cam-frame");

        // No gaps between the icons (each is a 36 × 40 px target around a 22 px glyph): on a 360 px
        // wide screen that leaves the format pill room to show whole next to six icons, with the
        // start of the next pill after it.
        let top_bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        top_bar.add_css_class("cam-top");
        let lens_row = gtk::Box::builder().spacing(8).halign(gtk::Align::Center).margin_top(6).margin_bottom(6).build();
        let panel = vbox(0);
        let shutter_row = gtk::Box::builder().spacing(0).margin_start(28).margin_end(28).margin_top(14).margin_bottom(14).build();
        let modes = gtk::Box::builder().spacing(0).halign(gtk::Align::Center).build();
        let modes_scroll = gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&modes).margin_bottom(12).build();
        let root = vbox(0);
        root.append(&top_bar);
        // The picture above its controls; next to them in a low window (a phone on its side, where it was a stamp).
        let controls = vbox(0);
        controls.set_valign(gtk::Align::Center);
        controls.append(&lens_row);
        controls.append(&panel);
        controls.append(&shutter_row);
        controls.append(&modes_scroll);
        let picture = vbox(0);
        picture.append(&aspect);
        root.append(&crate::ui::beside::picture_and_controls(&picture, &controls, 0, || {}));
        stack.add_named(&root, Some("camera"));

        // Another app's photo: Retake or Use photo.
        let review_pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).vexpand(true).build();
        review_pic.update_property(&[gtk::accessible::Property::Label(t("The photo you took"))]);
        let rbox = vbox(0);
        rbox.add_css_class("camera");
        rbox.append(&review_pic);
        let bar = vbox(12);
        bar.add_css_class("cam-review-bar");
        let note = ink_label(t("This photo goes to the app that asked for it. It isn't saved in your library."), &["cam-dim", "caption"]);
        note.set_wrap(true);
        note.set_justify(gtk::Justification::Center);
        bar.append(&note);
        // (Large text: one below the other.)
        let row = adw::WrapBox::builder().child_spacing(12).line_spacing(10).justify(adw::JustifyMode::Fill).justify_last_line(true).build();
        bar.append(&row);
        rbox.append(&bar);
        stack.add_named(&rbox, Some("review"));
        let run_box = vbox(0);
        run_box.add_css_class("camera");
        stack.add_named(&run_box, Some("run"));

        let egg_layer = gtk::Overlay::new();
        egg_layer.set_child(Some(&stack));
        let tv = adw::ToolbarView::new();
        tv.set_content(Some(&egg_layer));
        tv.set_extend_content_to_top_edge(true);
        let page = adw::NavigationPage::builder().title("CameraCtrl").tag("camera").child(&tv).build();

        let mode = match win.launch() {
            Launch::Normal(m) => m,
            Launch::Photo(..) => Mode::Photo,
        };
        let me = CameraPage(Rc::new(P {
            win: win.clone(),
            page,
            ctl,
            stack,
            vf,
            aspect,
            aids,
            hist,
            countdown,
            top_tags,
            bottom_tags,
            top_bar,
            lens_row,
            panel,
            shutter_row,
            modes,
            review_pic,
            run_box,
            mode: Cell::new(mode),
            lens_key: RefCell::new(None),
            lens_pinned: Cell::new(false),
            pro: Cell::new(false),
            pro_tab: Cell::new(ProTab::Iso),
            active: Cell::new(false),
            count: Cell::new(0),
            focus_point: Cell::new(None),
            latest: RefCell::new(None),
            hist_bins: RefCell::new(None),
            tilt: Cell::new(None),
            review: RefCell::new(None),
            taps: RefCell::new(vec![]),
            timers: RefCell::new(vec![]),
            ticker: RefCell::new(None),
            aids_busy: Cell::new(false),
            zoom_start: Cell::new(1.0),
            closeup: RefCell::new(None),
            closeup_paused: Cell::new(false),
            tracker: RefCell::new(Tracker::default()),
            switch_since: Cell::new(0),
            last_shown: RefCell::new(None),
            thumb: RefCell::new(None),
            keys_grabbed: Cell::new(false),
            egg_layer,
        }));
        // Review buttons.
        {
            let w = me.downgrade();
            let retake = gtk::Button::builder().label(t("Retake")).css_classes(["outline-button"]).build();
            retake.connect_clicked(move |_| {
                if let Some(me) = upgrade(&w) {
                    me.0.review.replace(None);
                    me.0.stack.set_visible_child_name("camera");
                }
            });
            let w = me.downgrade();
            let use_b = gtk::Button::builder().label(t("Use photo")).css_classes(["accent-button"]).build();
            use_b.connect_clicked(move |_| {
                if let Some(me) = upgrade(&w) {
                    me.deliver();
                }
            });
            row.append(&retake);
            row.append(&use_b);
        }
        me.wire();
        me.rebuild();
        // A run going on (with the window closed and opened again) shows straight away.
        if crate::interval::run_active() {
            me.interval_changed();
        }
        me
    }

    fn downgrade(&self) -> Weak<P> {
        Rc::downgrade(&self.0)
    }

    pub fn page(&self) -> adw::NavigationPage {
        self.0.page.clone()
    }

    fn restricted(&self) -> bool {
        matches!(self.0.win.launch(), Launch::Photo(..))
    }

    fn modes_offered(&self) -> Vec<Mode> {
        if self.restricted() { vec![Mode::Photo] } else { vec![Mode::Photo, Mode::Night, Mode::Video, Mode::Interval, Mode::Scan] }
    }

    pub fn lenses(&self) -> Vec<Lens> {
        crate::camera::lenses()
    }

    fn lens(&self) -> Option<Lens> {
        let all = self.lenses();
        let key = self.0.lens_key.borrow().clone();
        all.iter().find(|l| Some(&l.id) == key.as_ref()).cloned().or_else(|| all.iter().find(|l| l.location == 1).cloned()).or_else(|| all.first().cloned())
    }

    fn setup(&self) -> Option<Setup> {
        let lens = self.lens()?;
        let s = settings::load();
        let mode = self.0.mode.get();
        let (size, fps) = if mode == Mode::Video {
            let f = video_fps(&lens, s.video_fps);
            (choose_video(&lens, s.video_uhd), if f == 30 { 0 } else { f })
        } else {
            (lens.preview_size(lens.sensor_aspect()), 0)
        };
        Some(Setup { lens: lens.id.clone(), mode, size, fps })
    }

    /// The camera opens while the viewfinder is on screen and closes when you leave the app.
    pub fn set_active(&self, on: bool) {
        self.0.active.set(on);
        self.run_ticker(on);
        if on && !crate::interval::run_active() && self.0.stack.visible_child_name().as_deref() != Some("review") {
            self.open();
        } else if !on {
            self.0.ctl.close();
            self.0.vf.set_texture(None);
            self.set_keys(false);
        }
        self.refresh_keys();
    }

    /// Starts or stops the tick (see `ticker`).
    fn run_ticker(&self, on: bool) {
        if !on {
            if let Some(id) = self.0.ticker.take() {
                id.remove();
            }
            return;
        }
        if self.0.ticker.borrow().is_some() {
            return;
        }
        let w = self.downgrade();
        let id = glib::timeout_add_local(std::time::Duration::from_millis(150), move || {
            let Some(me) = upgrade(&w) else { return glib::ControlFlow::Break };
            me.tick();
            glib::ControlFlow::Continue
        });
        self.0.ticker.replace(Some(id));
    }

    pub fn window_closed(&self) {
        self.0.active.set(false);
        self.run_ticker(false);
        self.0.keys_grabbed.set(false);
        self.0.ctl.close();
        for id in self.0.timers.borrow_mut().drain(..) {
            id.remove();
        }
    }

    fn camera_disabled() -> bool {
        // GNOME's privacy switch ("Camera" off in Quick Settings or Settings > Privacy).
        let Some(src) = gtk::gio::SettingsSchemaSource::default() else { return false };
        if src.lookup("org.gnome.desktop.privacy", true).is_none() {
            return false;
        }
        gtk::gio::Settings::new("org.gnome.desktop.privacy").boolean("disable-camera")
    }

    fn open(&self) {
        if self.lenses().is_empty() {
            self.show_message(t("This phone has no camera CameraCtrl can use"), None);
            return;
        }
        if Self::camera_disabled() {
            self.show_message(t("Camera access is off. Turn it on in the phone's settings, under Privacy."), None);
            return;
        }
        if crate::interval::run_active() {
            return;
        }
        if self.0.stack.visible_child_name().as_deref() == Some("message") || self.0.stack.visible_child_name().as_deref() == Some("run") {
            self.0.stack.set_visible_child_name("camera");
        }
        let s = settings::load();
        self.0.ctl.set_shutter_sound(s.shutter_sound);
        self.0.ctl.set_scanning(self.0.mode.get() == Mode::Scan);
        if let Some(setup) = self.setup() {
            self.0.ctl.open(setup);
        }
    }

    fn show_message(&self, title: &str, body: Option<&str>) {
        if let Some(c) = self.0.stack.child_by_name("message") {
            self.0.stack.remove(&c);
        }
        let b = vbox(0);
        b.add_css_class("camera");
        let top = gtk::Box::builder().halign(gtk::Align::End).margin_top(16).margin_end(16).build();
        if !self.restricted() {
            let profile = self.profile_button();
            profile.set_margin_start(6);
            top.append(&profile);
        }
        b.append(&top);
        b.append(&message_view("camera-photo-symbolic", title, body, None));
        self.0.stack.add_named(&b, Some("message"));
        self.0.stack.set_visible_child_name("message");
    }

    pub fn set_mode(&self, m: Mode) {
        if !self.modes_offered().contains(&m) || self.0.ctl.state().recording || self.0.ctl.state().busy {
            return;
        }
        self.0.mode.set(m);
        self.0.closeup_paused.set(false);
        self.0.ctl.set_scanning(m == Mode::Scan);
        self.rebuild();
        if self.0.active.get() {
            self.open();
        }
    }

    fn pick_lens(&self, l: &Lens) {
        self.0.lens_key.replace(Some(l.id.clone()));
        self.0.lens_pinned.set(true);
        self.0.closeup.replace(None);
        self.0.closeup_paused.set(false);
        self.lens_changed();
    }

    fn lens_changed(&self) {
        let mut m = self.0.ctl.manual();
        m.zoom = 1.0;
        m.focus = None;
        self.0.ctl.set_manual(m);
        self.0.vf.set_zoom(1.0);
        self.0.switch_since.set(now_ms());
        self.0.tracker.borrow_mut().reset();
        self.rebuild();
        if self.0.active.get() {
            self.open();
        }
    }

    // ---------- Wiring ----------

    fn wire(&self) {
        let w = self.downgrade();
        self.0.ctl.connect_frame(move |fr| {
            let Some(me) = upgrade(&w) else { return };
            me.0.vf.set_texture(Some(viewfinder::texture(&fr)));
            me.0.latest.replace(Some(fr));
        });
        let w = self.downgrade();
        self.0.ctl.connect_changed(move || {
            if let Some(me) = upgrade(&w) {
                me.refresh_state();
            }
        });
        let w = self.downgrade();
        events::on(Event::Settings, &self.0.stack, move || {
            if let Some(me) = upgrade(&w) {
                me.0.ctl.set_shutter_sound(settings::load().shutter_sound);
                me.rebuild();
                if me.0.active.get() {
                    me.open();
                }
            }
        });
        let w = self.downgrade();
        events::on(Event::Interval, &self.0.stack, move || {
            if let Some(me) = upgrade(&w) {
                me.interval_changed();
            }
        });

        // Tap to focus, pinch to zoom.
        let click = gtk::GestureClick::new();
        let w = self.downgrade();
        click.connect_released(move |g, n, x, y| {
            let Some(me) = upgrade(&w) else { return };
            if n != 1 {
                return;
            }
            g.set_state(gtk::EventSequenceState::Claimed);
            me.0.focus_point.set(Some((x, y, now_ms())));
            me.0.aids.queue_draw();
            me.0.ctl.focus_at();
            let w2 = Rc::downgrade(&me.0);
            glib::timeout_add_local_once(std::time::Duration::from_millis(1500), move || {
                if let Some(p) = w2.upgrade() {
                    p.aids.queue_draw();
                }
            });
        });
        self.0.aspect.add_controller(click);
        let zoom = gtk::GestureZoom::new();
        let w = self.downgrade();
        zoom.connect_begin(move |_, _| {
            if let Some(me) = upgrade(&w) {
                me.0.zoom_start.set(me.0.ctl.manual().zoom);
            }
        });
        let w = self.downgrade();
        zoom.connect_scale_changed(move |_, scale| {
            let Some(me) = upgrade(&w) else { return };
            let mut m = me.0.ctl.manual();
            m.zoom = (me.0.zoom_start.get() * scale as f32).clamp(1.0, MAX_ZOOM);
            me.0.vf.set_zoom(m.zoom);
            me.0.ctl.set_manual(m);
            me.refresh_state();
        });
        self.0.aspect.add_controller(zoom);

        // The overlay drawings.
        let w = self.downgrade();
        self.0.aids.set_draw_func(move |_, cr, width, height| {
            if let Some(me) = upgrade(&w) {
                me.draw_aids(cr, width as f64, height as f64);
            }
        });
        let w = self.downgrade();
        self.0.hist.set_draw_func(move |_, cr, width, height| {
            if let Some(me) = upgrade(&w) {
                me.draw_hist(cr, width as f64, height as f64);
            }
        });

        // A few times a second while the viewfinder is on: histogram, peaking, level, close-ups,
        // the recording clock (run_ticker, from set_active).
        if self.0.active.get() {
            self.run_ticker(true);
        }

        // Volume keys take photos.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = self.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            let Some(me) = upgrade(&w) else { return glib::Propagation::Proceed };
            if (key == gdk::Key::AudioRaiseVolume || key == gdk::Key::AudioLowerVolume) && me.keys_on() {
                me.shoot();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        self.0.win.widget().add_controller(keys);
        let w = self.downgrade();
        // Like Android, where Settings and You replace the camera screen: the camera closes while
        // another page covers the viewfinder (no frames nobody sees), and opens again on return.
        self.0.win.nav().connect_visible_page_notify(move |nav| {
            if let Some(me) = upgrade(&w) {
                let on_camera = nav.visible_page().and_then(|p| p.tag()).as_deref() == Some("camera");
                let can = me.0.win.widget().is_active() && !(crate::data::lock::enabled() && crate::data::lock::is_locked());
                if on_camera != me.0.active.get() && (!on_camera || can) {
                    me.set_active(on_camera);
                } else {
                    me.refresh_keys();
                }
            }
        });
    }

    fn keys_on(&self) -> bool {
        let st = self.0.ctl.state();
        settings::load().volume_shutter && self.0.active.get() && self.0.mode.get() != Mode::Scan && self.0.review.borrow().is_none() && (st.ready || st.recording) && self.0.win.nav().visible_page().and_then(|p| p.tag()).as_deref() == Some("camera")
    }

    fn refresh_keys(&self) {
        let on = settings::load().volume_shutter && self.0.active.get() && self.0.win.nav().visible_page().and_then(|p| p.tag()).as_deref() == Some("camera");
        self.set_keys(on);
    }

    /// Asks Phosh to hand the volume keys to CameraCtrl while the viewfinder is open.
    fn set_keys(&self, on: bool) {
        if self.0.keys_grabbed.get() == on || !self.0.win.widget().is_mapped() {
            return;
        }
        let Some(surface) = self.0.win.widget().surface() else { return };
        let Ok(top) = surface.downcast::<gdk::Toplevel>() else { return };
        self.0.keys_grabbed.set(on);
        if on {
            top.inhibit_system_shortcuts(None::<&gdk::Event>);
        } else {
            top.restore_system_shortcuts();
        }
    }

    fn tick(&self) {
        if !self.0.active.get() {
            return;
        }
        let s = settings::load();
        let mode = self.0.mode.get();
        let m = self.0.ctl.manual();
        let lens = self.lens();
        // Level.
        let tilt = if s.level && mode != Mode::Scan {
            sensors::tilt().map(|t| {
                let prev = self.0.tilt.get();
                let smooth = match prev {
                    Some(p) if (t - p).abs() <= 30.0 => p + (t - p) * 0.25,
                    _ => t,
                };
                (smooth * 10.0).round() / 10.0
            })
        } else {
            None
        };
        if tilt != self.0.tilt.get() {
            self.0.tilt.set(tilt);
            self.0.aids.queue_draw();
        }
        // Histogram and peaking.
        let hist_on = s.histogram && mode != Mode::Scan;
        let peak_on = s.peaking && m.focus.is_some() && lens.as_ref().map(|l| l.has_af).unwrap_or(false) && mode != Mode::Scan;
        self.0.hist.set_visible(hist_on && self.0.hist_bins.borrow().is_some());
        if !peak_on {
            self.0.vf.set_peaking(None);
        }
        if (hist_on || peak_on) && !self.0.aids_busy.get() {
            if let Some(fr) = self.0.latest.borrow().clone() {
                self.0.aids_busy.set(true);
                let w = self.downgrade();
                rt::spawn_local(async move {
                    let accent = crate::theme::palette().accent_bytes();
                    let res = rt::thread(move || {
                        let (l, lw, lh) = frames::luma_small(&fr, 240);
                        let h = if hist_on { Some(frames::histogram(&l)) } else { None };
                        let p = if peak_on { Some((frames::peaking(&l, lw as usize, lh as usize, accent), lw, lh)) } else { None };
                        (h, p)
                    })
                    .await;
                    let Some(me) = upgrade(&w) else { return };
                    let s = settings::load();
                    me.0.hist_bins.replace(res.0);
                    me.0.hist.set_visible(s.histogram && me.0.hist_bins.borrow().is_some());
                    me.0.hist.queue_draw();
                    if let Some((p, pw, ph)) = res.1 {
                        if me.0.ctl.manual().focus.is_some() && s.peaking {
                            me.0.vf.set_peaking(Some(viewfinder::rgba_texture(p, pw, ph)));
                        }
                    }
                    glib::timeout_future(std::time::Duration::from_millis(if peak_on { 0 } else { 150 })).await;
                    me.0.aids_busy.set(false);
                });
            }
        }
        // The recording clock.
        if self.0.ctl.state().recording {
            self.refresh_tags();
        }
        self.closeup_tick();
    }

    // ---------- Close-ups ----------

    fn focus_lens(l: &Lens) -> FocusLens {
        FocusLens { key: l.id.clone(), min_focus: l.min_focus(), calibrated: false, equiv_mm: 0 }
    }

    fn closeup_tick(&self) {
        let s = settings::load();
        let st = self.0.ctl.state();
        let m = self.0.ctl.manual();
        let Some(lens) = self.lens() else { return };
        let on = s.close_up_switch && m.focus.is_none() && st.ready && !st.recording && !st.busy && self.0.mode.get() != Mode::Interval && (self.0.closeup.borrow().is_some() || !self.0.lens_pinned.get());
        if !on || st.open_key.as_deref() != Some(lens.id.as_str()) || now_ms() - self.0.switch_since.get() < 2000 {
            return;
        }
        let meta = self.0.ctl.meta();
        let d = if meta.have & ffi::HAVE_LENS != 0 { meta.lens } else { -1.0 };
        let sharp = meta.af_state == ffi::AF_FOCUSED;
        let unfocused = meta.af_state == ffi::AF_FAILED;
        let now = now_ms();
        let cu = self.0.closeup.borrow().clone();
        let mut t = self.0.tracker.borrow_mut();
        if let Some(cu) = cu {
            if d < 0.0 {
                t.reset();
            } else if t.far_enough(now, d, sharp, closeup::back_below(&cu.from, Some(&cu.macro_lens), 0)) {
                drop(t);
                self.leave_closeup();
            }
        } else if self.0.closeup_paused.get() {
            if t.moved_away(now, d, sharp, lens.min_focus()) {
                self.0.closeup_paused.set(false);
            }
        } else if t.too_close(now, d, sharp, unfocused, 0, lens.min_focus()) {
            let current = Self::focus_lens(&lens);
            let others: Vec<FocusLens> = self.lenses().iter().filter(|l| l.location == lens.location && l.id != lens.id).map(Self::focus_lens).collect();
            match closeup::closer_lens(&current, &others) {
                Some(target) => {
                    let target = target.clone();
                    drop(t);
                    self.0.closeup.replace(Some(CloseUpState { from_key: lens.id.clone(), from: current, macro_lens: target.clone() }));
                    self.0.lens_key.replace(Some(target.key.clone()));
                    self.lens_changed();
                }
                None => t.reset(),
            }
        }
    }

    fn leave_closeup(&self) {
        let Some(cu) = self.0.closeup.take() else { return };
        self.0.lens_key.replace(Some(cu.from_key));
        self.lens_changed();
    }

    // ---------- Shooting ----------

    fn bracket_on(&self, s: &Settings, lens: &Lens) -> Option<(u32, i32)> {
        let b = settings::bracket_shape(&s.bracket);
        (self.0.mode.get() == Mode::Photo && !self.restricted() && b.0 > 1 && lens.manual).then_some(b)
    }

    fn shoot(&self) {
        let st = self.0.ctl.state();
        let s = settings::load();
        let Some(lens) = self.lens() else { return };
        match self.0.mode.get() {
            Mode::Video => {
                if st.recording || st.ready {
                    self.0.ctl.toggle_recording(s.hevc);
                }
                return;
            }
            Mode::Interval => {
                if st.ready {
                    self.start_interval();
                }
                return;
            }
            Mode::Scan => return,
            _ => {}
        }
        if st.busy || !st.ready || self.0.count.get() > 0 || self.0.review.borrow().is_some() {
            return;
        }
        let me = self.clone();
        let take = move || {
            let s = settings::load();
            let Some(lens) = me.lens() else { return };
            match me.0.mode.get() {
                Mode::Night => me.0.ctl.capture_night(night::Preset::from_name(&s.night_preset), s.jpeg_quality),
                _ if me.restricted() => {
                    let w = me.downgrade();
                    me.0.ctl.capture_for_app(
                        s.jpeg_quality,
                        &s.flash,
                        Rc::new(move |jpeg| {
                            if let Some(me) = upgrade(&w) {
                                me.show_review(jpeg);
                            }
                        }),
                    );
                }
                _ => {
                    let raw_ok = lens.resolve_raw(s.raw_profile.as_deref().and_then(crate::camera::RawProfile::from_name)).is_some();
                    me.0.ctl.capture(&s.format, raw_ok, s.jpeg_quality, &s.flash, me.bracket_on(&s, &lens));
                }
            }
        };
        let _ = lens;
        if s.timer > 0 {
            self.0.count.set(s.timer);
            self.0.countdown.set_label(&s.timer.to_string());
            let w = self.downgrade();
            let take = Rc::new(take);
            glib::timeout_add_local(std::time::Duration::from_secs(1), move || {
                let Some(me) = upgrade(&w) else { return glib::ControlFlow::Break };
                let n = me.0.count.get().saturating_sub(1);
                me.0.count.set(n);
                me.0.countdown.set_label(&if n > 0 { n.to_string() } else { String::new() });
                if n == 0 {
                    take();
                    return glib::ControlFlow::Break;
                }
                glib::ControlFlow::Continue
            });
        } else {
            take();
        }
    }

    fn show_review(&self, jpeg: Vec<u8>) {
        let o = crate::camera::exif::orientation_of(&jpeg) as i32;
        let loader = gtk::gdk_pixbuf::PixbufLoader::new();
        let _ = loader.write(&jpeg);
        let _ = loader.close();
        if let Some(pb) = loader.pixbuf() {
            let pb = match crate::camera::exif::degrees_for(o) {
                90 => pb.rotate_simple(gtk::gdk_pixbuf::PixbufRotation::Clockwise),
                180 => pb.rotate_simple(gtk::gdk_pixbuf::PixbufRotation::Upsidedown),
                270 => pb.rotate_simple(gtk::gdk_pixbuf::PixbufRotation::Counterclockwise),
                _ => Some(pb),
            };
            if let Some(pb) = pb {
                #[allow(deprecated)]
                self.0.review_pic.set_paintable(Some(&gdk::Texture::for_pixbuf(&pb)));
            }
        }
        self.0.review.replace(Some(jpeg));
        self.0.stack.set_visible_child_name("review");
    }

    /// "Use photo": the JPEG goes to the file the caller named, and CameraCtrl closes.
    fn deliver(&self) {
        let Some(jpeg) = self.0.review.borrow().clone() else { return };
        let Launch::Photo(path, done) = self.0.win.launch() else { return };
        match crate::data::paths::write_atomic(&path, &jpeg) {
            Ok(()) => {
                done(Some(path));
                self.0.win.widget().close();
            }
            Err(_) => self.0.win.toast(t("Couldn't hand the photo to the app. Try again.")),
        }
    }

    fn start_interval(&self) {
        let s = settings::load();
        let Some(lens) = self.lens() else { return };
        let plan = Plan { interval_ms: s.interval_seconds as u64 * 1000, stop: StopRule::decode(&s.interval_stop).unwrap_or(StopRule::AfterShots(300)) };
        let cfg = crate::interval::RunConfig {
            lens: lens.clone(),
            manual: self.0.ctl.manual(),
            orientation: self.0.ctl.photo_orientation(),
            plan,
            video: s.interval_video,
            uhd: s.video_uhd,
            hevc: s.hevc,
            quality: s.jpeg_quality,
            shutter_sound: s.shutter_sound,
        };
        // The run opens the camera itself.
        self.0.ctl.close();
        crate::interval::start(cfg);
    }

    fn interval_changed(&self) {
        if crate::interval::run_active() {
            if self.0.stack.visible_child_name().as_deref() != Some("run") {
                crate::ui::interval_run::build(&self.0.win, &self.0.run_box);
                self.0.stack.set_visible_child_name("run");
            }
        } else if self.0.stack.visible_child_name().as_deref() == Some("run") {
            self.0.stack.set_visible_child_name("camera");
            if self.0.active.get() {
                self.open();
            }
            self.refresh_tags();
        }
    }

    // ---------- Building ----------

    fn profile_button(&self) -> gtk::Widget {
        let b = gtk::Button::builder().icon_name("avatar-default-symbolic").css_classes(["profile-button"]).tooltip_text(t("You")).valign(gtk::Align::Center).build();
        let w = self.0.win.clone();
        b.connect_clicked(move |_| w.push(&crate::ui::you::page(&w)));
        let o = gtk::Overlay::new();
        o.set_child(Some(&b));
        if crate::data::lock::enabled() {
            b.set_margin_end(3);
            b.set_margin_bottom(3);
            // CtrlAvatar's badge: bottom right, a little outside the picture, with an edge in the background tone.
            let badge = gtk::Box::builder().css_classes(["profile-badge"]).halign(gtk::Align::End).valign(gtk::Align::End).can_target(false).build();
            o.add_overlay(&badge);
        }
        o.set_valign(gtk::Align::Center);
        o.upcast()
    }

    /// Rebuilds everything that follows the settings, the lens and the mode.
    fn rebuild(&self) {
        let s = settings::load();
        let mode = self.0.mode.get();
        let Some(lens) = self.lens() else {
            self.show_message(t("This phone has no camera CameraCtrl can use"), None);
            return;
        };
        let photo_for_app = self.restricted();
        // The picture's shape: the sensor's, or the video's.
        let ratio = if mode == Mode::Video {
            let (w, h) = choose_video(&lens, s.video_uhd);
            h as f32 / w as f32
        } else {
            1.0 / lens.sensor_aspect()
        };
        self.0.aspect.set_ratio(ratio);

        // Top bar.
        let top = &self.0.top_bar;
        clear(top);
        let pills = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        // More pills than fit (bracketing next to the format) scroll sideways; the edge they
        // continue under fades out (style.css) instead of cutting a pill off.
        let pills_scroll = gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).hexpand(true).margin_end(4).css_classes(["cam-pills"]).child(&pills).build();
        top.append(&pills_scroll);
        let raw = lens.resolve_raw(s.raw_profile.as_deref().and_then(crate::camera::RawProfile::from_name)).is_some();
        if mode == Mode::Photo && !photo_for_app {
            let label = match s.format.as_str() {
                "JPEG" => t("JPEG"),
                "RAW" => t("RAW"),
                _ => t("RAW+JPEG"),
            };
            pills.append(&pill(label, s.format != "JPEG" && raw, true, || {
                settings::update(|s| {
                    let i = settings::FORMATS.iter().position(|f| *f == s.format).unwrap_or(0);
                    s.format = settings::FORMATS[(i + 1) % 3].into();
                });
                events::emit(Event::Settings);
            }));
            if lens.manual {
                let (n, step) = settings::bracket_shape(&s.bracket);
                let label = if n > 1 { f("BKT {n}×±{step}", &[("n", &n), ("step", &step)]) } else { t("BKT").to_string() };
                pills.append(&pill(&label, n > 1, true, || {
                    settings::update(|s| {
                        let i = settings::BRACKETS.iter().position(|f| *f == s.bracket).unwrap_or(0);
                        s.bracket = settings::BRACKETS[(i + 1) % 4].into();
                    });
                    events::emit(Event::Settings);
                }));
            }
        }
        if matches!(mode, Mode::Photo | Mode::Night) {
            let icon = if s.timer > 0 { "cameractrl-timer-symbolic" } else { "cameractrl-timer-off-symbolic" };
            top.append(&icon_toggle(icon, t("Self-timer"), s.timer > 0, (s.timer > 0).then(|| s.timer.to_string()), || {
                settings::update(|s| s.timer = match s.timer {
                    0 => 3,
                    3 => 10,
                    _ => 0,
                });
                events::emit(Event::Settings);
            }));
        }
        top.append(&icon_toggle(if s.grid { "cameractrl-grid-symbolic" } else { "cameractrl-grid-off-symbolic" }, t("Grid"), s.grid, None, || {
            settings::update(|s| s.grid = !s.grid);
            events::emit(Event::Settings);
        }));
        if mode == Mode::Photo && lens.flash() {
            let (icon, label) = match s.flash.as_str() {
                "AUTO" => ("cameractrl-flash-auto-symbolic", t("Flash automatic")),
                "ON" => ("cameractrl-flash-on-symbolic", t("Flash on")),
                _ => ("cameractrl-flash-off-symbolic", t("Flash off")),
            };
            top.append(&icon_toggle(icon, label, s.flash != "OFF", None, || {
                settings::update(|s| s.flash = match s.flash.as_str() {
                    "OFF" => "AUTO".into(),
                    "AUTO" => "ON".into(),
                    _ => "OFF".into(),
                });
                events::emit(Event::Settings);
            }));
        }
        if lens.flash() {
            let torch = self.0.ctl.manual().torch;
            let w = self.downgrade();
            top.append(&icon_toggle(if torch { "cameractrl-torch-on-symbolic" } else { "cameractrl-torch-off-symbolic" }, t("Torch"), torch, None, move || {
                if let Some(me) = upgrade(&w) {
                    let mut m = me.0.ctl.manual();
                    m.torch = !m.torch;
                    me.0.ctl.set_manual(m);
                    me.rebuild();
                }
            }));
        }
        if !photo_for_app {
            let win = self.0.win.clone();
            top.append(&icon_toggle("dialog-information-symbolic", t("Camera modes"), false, None, move || win.push(&crate::ui::modes::page(&win))));
            let profile = self.profile_button();
            profile.set_margin_start(6);
            top.append(&profile);
        }

        // Lenses.
        clear(&self.0.lens_row);
        let group: Vec<Lens> = self.lenses().into_iter().filter(|l| l.location == lens.location).collect();
        if group.len() >= 2 {
            for l in group {
                let sel = l.id == lens.id;
                let b = gtk::Button::builder().label(l.label()).css_classes(["cam-lens"]).tooltip_text(format!("{} {}", t("Lens"), l.label())).build();
                if sel {
                    b.add_css_class("active");
                }
                let w = self.downgrade();
                b.connect_clicked(move |_| {
                    if let Some(me) = upgrade(&w) {
                        me.pick_lens(&l);
                    }
                });
                self.0.lens_row.append(&b);
            }
        }

        self.build_panel(&s, &lens);
        self.build_shutter_row();
        self.build_modes();
        self.refresh_state();
        self.refresh_keys();
    }

    fn build_modes(&self) {
        clear(&self.0.modes);
        let st = self.0.ctl.state();
        let free = !st.recording && !st.busy;
        let offered = self.modes_offered();
        let mode = self.0.mode.get();
        if offered.len() > 1 {
            for (m, label) in [(Mode::Photo, t("PHOTO")), (Mode::Night, t("NIGHT")), (Mode::Video, t("VIDEO")), (Mode::Interval, t("INTERVAL")), (Mode::Scan, t("SCAN"))] {
                if !offered.contains(&m) {
                    continue;
                }
                let b = gtk::Button::builder().label(label).css_classes(["cam-mode"]).sensitive(free).build();
                if m == mode {
                    b.add_css_class("active");
                }
                let w = self.downgrade();
                b.connect_clicked(move |_| {
                    if let Some(me) = upgrade(&w) {
                        me.set_mode(m);
                    }
                });
                self.0.modes.append(&b);
            }
        }
        if mode != Mode::Scan {
            let b = gtk::Button::builder().label(t("PRO")).css_classes(["cam-mode"]).build();
            if self.0.pro.get() {
                b.add_css_class("active");
            }
            let w = self.downgrade();
            b.connect_clicked(move |_| {
                if let Some(me) = upgrade(&w) {
                    me.0.pro.set(!me.0.pro.get());
                    me.rebuild();
                }
            });
            self.0.modes.append(&b);
        }
        show_chosen(&self.0.modes);
    }

    fn build_shutter_row(&self) {
        let row = &self.0.shutter_row;
        clear(row);
        let st = self.0.ctl.state();
        let mode = self.0.mode.get();
        // Last photo or video.
        if self.restricted() {
            row.append(&gtk::Box::builder().width_request(52).height_request(52).build());
        } else {
            let b = gtk::Button::builder().css_classes(["cam-round", "cam-thumb"]).width_request(52).height_request(52).valign(gtk::Align::Center).tooltip_text(t("Open the last photo or video")).sensitive(st.last.is_some()).build();
            b.set_overflow(gtk::Overflow::Hidden);
            if let Some(tex) = self.0.thumb.borrow().as_ref() {
                let p = gtk::Image::from_paintable(Some(tex));
                p.set_pixel_size(52);
                b.set_child(Some(&p));
            } else if st.last.is_some() {
                b.set_child(Some(&gtk::Image::from_icon_name(if st.last.as_ref().map(|l| l.1).unwrap_or(false) { "camera-video-symbolic" } else { "camera-photo-symbolic" })));
            }
            let w = self.downgrade();
            b.connect_clicked(move |_| {
                let Some(me) = upgrade(&w) else { return };
                if let Some((p, _)) = me.0.ctl.state().last {
                    crate::data::lock::expect_return();
                    gtk::FileLauncher::new(Some(&gtk::gio::File::for_path(&p))).launch(Some(me.0.win.widget()), gtk::gio::Cancellable::NONE, |_| {});
                }
            });
            row.append(&b);
        }
        let spacer = || gtk::Box::builder().hexpand(true).build();
        row.append(&spacer());
        if mode == Mode::Scan {
            row.append(&gtk::Box::builder().width_request(78).height_request(78).build());
        } else {
            row.append(&self.shutter(&st));
        }
        row.append(&spacer());
        // There's no camera on the other side on every phone.
        let lenses = self.lenses();
        let here = self.lens().map(|l| l.location).unwrap_or(1);
        let other = lenses.iter().any(|l| l.location != here && l.location >= 0);
        let sw = gtk::Button::builder().icon_name("camera-switch-symbolic").css_classes(["cam-round"]).width_request(52).height_request(52).valign(gtk::Align::Center).tooltip_text(t("Switch camera")).sensitive(other && !st.recording && !st.busy).build();
        let w = self.downgrade();
        sw.connect_clicked(move |_| {
            let Some(me) = upgrade(&w) else { return };
            let here = me.lens().map(|l| l.location).unwrap_or(1);
            if let Some(l) = me.lenses().into_iter().find(|l| l.location != here) {
                me.0.lens_key.replace(Some(l.id.clone()));
                me.0.lens_pinned.set(false);
                me.0.closeup.replace(None);
                me.lens_changed();
            }
        });
        row.append(&sw);
    }

    fn shutter(&self, st: &crate::camera::controller::State) -> gtk::Widget {
        let mode = self.0.mode.get();
        let label = match mode {
            Mode::Night => t("Take a night photo (several frames merged)"),
            Mode::Interval => t("Start interval shooting"),
            Mode::Video if st.recording => t("Stop recording"),
            Mode::Video => t("Start recording"),
            _ => t("Take photo"),
        };
        let enabled = (st.ready && !st.busy) || st.recording;
        let b = gtk::Button::builder().css_classes(["cam-shutter"]).width_request(78).height_request(78).halign(gtk::Align::Center).valign(gtk::Align::Center).sensitive(enabled).tooltip_text(label).build();
        b.update_property(&[gtk::accessible::Property::Label(label)]);
        let area = gtk::DrawingArea::builder().content_width(78).content_height(78).can_target(false).build();
        let recording = st.recording;
        area.set_draw_func(move |_, cr, w, h| {
            let (w, h) = (w as f64, h as f64);
            let (cx, cy, r) = (w / 2.0, h / 2.0, w.min(h) / 2.0);
            cr.set_source_rgb(0.949, 0.949, 0.933);
            cr.set_line_width(4.0);
            cr.arc(cx, cy, r - 2.0, 0.0, std::f64::consts::TAU);
            let _ = cr.stroke();
            let inner = if recording { 0.45 } else { 0.82 } * r;
            if mode == Mode::Video {
                cr.set_source_rgb(0.898, 0.282, 0.231);
            } else {
                cr.set_source_rgb(0.949, 0.949, 0.933);
            }
            if recording {
                let s = inner;
                rounded(cr, cx - s, cy - s, s * 2.0, s * 2.0, 8.0);
            } else {
                cr.arc(cx, cy, inner, 0.0, std::f64::consts::TAU);
            }
            let _ = cr.fill();
        });
        let o = gtk::Overlay::new();
        o.set_child(Some(&area));
        let icon = match mode {
            Mode::Video if !recording => Some(("camera-video-symbolic", "cam-shutter-icon-light")),
            Mode::Night => Some(("weather-clear-night-symbolic", "cam-shutter-icon")),
            Mode::Interval => Some(("cameractrl-timelapse-symbolic", "cam-shutter-icon")),
            _ => None,
        };
        if let Some((i, class)) = icon {
            let img = gtk::Image::from_icon_name(i);
            img.set_pixel_size(26);
            img.add_css_class(class);
            img.set_can_target(false);
            o.add_overlay(&img);
        }
        b.set_child(Some(&o));
        let w = self.downgrade();
        b.connect_clicked(move |_| {
            if let Some(me) = upgrade(&w) {
                me.shoot();
            }
        });
        // Easter egg: ten quick taps, each within 0.7 s of the last (secretTaps). Counted around the
        // button, so taps still count while it waits for the last photo.
        let wrap = gtk::Box::builder().halign(gtk::Align::Center).valign(gtk::Align::Center).build();
        wrap.append(&b);
        let taps = gtk::GestureClick::new();
        taps.set_propagation_phase(gtk::PropagationPhase::Capture);
        let w = self.downgrade();
        taps.connect_released(move |_, _, _, _| {
            let Some(me) = upgrade(&w) else { return };
            let now = now_ms();
            let fire = {
                let mut taps = me.0.taps.borrow_mut();
                if taps.last().is_some_and(|l| now - *l > 700) {
                    taps.clear();
                }
                taps.push(now);
                let fire = taps.len() >= 10;
                if fire {
                    taps.clear();
                }
                fire
            };
            if fire {
                me.easter_egg();
            }
        });
        wrap.add_controller(taps);
        wrap.upcast()
    }

    /// The easter egg (EasterEgg.kt, EggKind.Gold): a golden glow over the whole screen and the line in a
    /// soft accent pill at the top, gone after 2.8 s. The photos are still taken as usual.
    fn easter_egg(&self) {
        let layer = vbox(0);
        layer.add_css_class("egg-gold");
        layer.set_can_target(false);
        let note = gtk::Label::builder().label(t("Easy there, Spielberg 🎬")).css_classes(["egg-note"]).halign(gtk::Align::Center).valign(gtk::Align::Start).wrap(true).justify(gtk::Justification::Center).build();
        layer.append(&note);
        self.0.egg_layer.add_overlay(&layer);
        crate::app::haptic(crate::haptic::FIRM);
        // Still for 2.2 s, then a 0.5 s fade, then gone (also with animations turned off).
        let o = self.0.egg_layer.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(2200), move || {
            let target = adw::CallbackAnimationTarget::new(glib::clone!(#[weak] layer, move |v| layer.set_opacity(v)));
            let fade = adw::TimedAnimation::new(&layer, 1.0, 0.0, 500, target);
            fade.connect_done(move |_| o.remove_overlay(&layer));
            fade.play();
        });
    }

    fn build_panel(&self, s: &Settings, lens: &Lens) {
        let panel = &self.0.panel;
        clear(panel);
        let mode = self.0.mode.get();
        if self.0.pro.get() && mode != Mode::Scan {
            panel.append(&panel_scroll(&self.pro_panel(lens)));
        } else if mode == Mode::Night {
            panel.append(&panel_scroll(&self.night_panel(s)));
        } else if mode == Mode::Interval {
            panel.append(&panel_scroll(&self.interval_panel(s)));
        }
    }

    fn pro_panel(&self, lens: &Lens) -> gtk::Widget {
        let m = self.0.ctl.manual();
        let b = vbox(4);
        b.set_margin_start(16);
        b.set_margin_end(16);
        // (Five equal ones were wider than the screen in German, and with large text in every language: the button to the
        // settings and half the shutter were off it. They scroll sideways when there is no room.)
        let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let tab = self.0.pro_tab.get();
        for (pt, name) in [(ProTab::Iso, t("ISO")), (ProTab::Shutter, t("SHUTTER")), (ProTab::Focus, t("FOCUS")), (ProTab::Wb, t("WB")), (ProTab::Ev, t("EV"))] {
            let value = match pt {
                ProTab::Iso => if m.auto { t("AUTO").to_string() } else { m.iso.to_string() },
                ProTab::Shutter => if m.auto { t("AUTO").to_string() } else { shutter_label(m.exposure_us) },
                ProTab::Focus => m.focus.map(|v| focus_label(lens, v)).unwrap_or_else(|| t("AF").to_string()),
                ProTab::Wb => wb_label(m.wb).to_string(),
                ProTab::Ev => ev_label(m.ev),
            };
            let col = vbox(0);
            let n = ink_label(name, &["cam-pro-name"]);
            if pt == tab {
                n.add_css_class("active");
            }
            col.append(&n);
            let v = ink_label(&value, &["cam-pro-value"]);
            v.set_width_chars(6);
            col.append(&v);
            let btn = gtk::Button::builder().child(&col).css_classes(["cam-pro-tab"]).hexpand(true).build();
            if pt == tab {
                btn.add_css_class("active");
            }
            let w = self.downgrade();
            btn.connect_clicked(move |_| {
                if let Some(me) = upgrade(&w) {
                    me.0.pro_tab.set(pt);
                    me.rebuild();
                }
            });
            tabs.append(&btn);
        }
        b.append(&gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::External).vscrollbar_policy(gtk::PolicyType::Never).css_classes(["cam-pills"]).child(&tabs).build());
        show_chosen(&tabs);
        let note = |text: &str| {
            let l = ink_label(text, &["cam-dim"]);
            l.set_wrap(true);
            l.set_xalign(0.0);
            l.set_margin_top(12);
            l.set_margin_bottom(12);
            l
        };
        let manual_ok = lens.manual && lens.iso.is_some() && lens.exposure_us.is_some();
        let set = {
            let w = self.downgrade();
            move |m: Manual| {
                if let Some(me) = upgrade(&w) {
                    me.0.ctl.set_manual(m);
                    me.refresh_pro_values();
                }
            }
        };
        match tab {
            ProTab::Iso | ProTab::Shutter if !manual_ok => b.append(&note(t("This lens doesn't allow manual ISO and shutter speed"))),
            ProTab::Iso | ProTab::Shutter => {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                let w = self.downgrade();
                let auto = pill(t("AUTO"), m.auto, true, move || {
                    if let Some(me) = upgrade(&w) {
                        let mut m = me.0.ctl.manual();
                        m.auto = !m.auto;
                        if !m.auto {
                            // From what auto exposure has now.
                            let meta = me.0.ctl.meta();
                            if meta.exposure_us > 0 {
                                m.exposure_us = meta.exposure_us as i64;
                                m.iso = (meta.gain * 100.0).round() as i32;
                            }
                        }
                        me.0.ctl.set_manual(m);
                        me.rebuild();
                    }
                });
                row.append(&auto);
                let (lo, hi, value) = if tab == ProTab::Iso {
                    let r = lens.iso.unwrap();
                    (r.0 as f64, r.1 as f64, m.iso as f64)
                } else {
                    let r = lens.exposure_us.unwrap();
                    (r.0 as f64, r.1 as f64, m.exposure_us as f64)
                };
                let scale = log_slider(lo, hi, value);
                let set = set.clone();
                let w = self.downgrade();
                scale.connect_value_changed(move |sc| {
                    let Some(me) = upgrade(&w) else { return };
                    let v = lo * (hi / lo).powf(sc.value());
                    let mut m = me.0.ctl.manual();
                    m.auto = false;
                    auto.remove_css_class("active");
                    if tab == ProTab::Iso {
                        m.iso = v.round() as i32;
                    } else {
                        m.exposure_us = v.round() as i64;
                    }
                    set(m);
                });
                row.append(&scale);
                b.append(&row);
            }
            ProTab::Focus if !lens.has_af => b.append(&note(t("Fixed focus"))),
            ProTab::Focus => {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
                let w = self.downgrade();
                let lmax = lens.lens_max;
                let af = pill(t("AF"), m.focus.is_none(), true, move || {
                    if let Some(me) = upgrade(&w) {
                        let mut m = me.0.ctl.manual();
                        m.focus = if m.focus.is_none() { Some(me.0.ctl.meta().lens.max(0.0).min(lmax)) } else { None };
                        me.0.ctl.set_manual(m);
                        me.rebuild();
                    }
                });
                row.append(&af);
                let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, lens.lens_max.max(1.0) as f64, 1.0);
                scale.set_hexpand(true);
                scale.set_draw_value(false);
                scale.add_css_class("cam-slider");
                scale.set_value(m.focus.unwrap_or(0.0) as f64);
                let set = set.clone();
                let w = self.downgrade();
                scale.connect_value_changed(move |sc| {
                    let Some(me) = upgrade(&w) else { return };
                    let mut m = me.0.ctl.manual();
                    let was_af = m.focus.is_none();
                    m.focus = Some(sc.value() as f32);
                    af.remove_css_class("active");
                    set(m);
                    if was_af {
                        me.refresh_pro_values();
                    }
                });
                row.append(&scale);
                b.append(&row);
            }
            ProTab::Wb => {
                let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                row.set_margin_top(8);
                row.set_margin_bottom(8);
                for wb in Wb::ALL {
                    if wb != Wb::Auto && lens.wb_curve.is_empty() {
                        continue;
                    }
                    let w = self.downgrade();
                    row.append(&pill(wb_label(wb), m.wb == wb, true, move || {
                        if let Some(me) = upgrade(&w) {
                            let mut m = me.0.ctl.manual();
                            m.wb = wb;
                            me.0.ctl.set_manual(m);
                            me.rebuild();
                        }
                    }));
                }
                b.append(&gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).child(&row).build());
                show_chosen(&row);
            }
            ProTab::Ev => {
                if lens.ev.is_none() || !m.auto {
                    b.append(&note(if !m.auto { t("Exposure compensation works with AUTO exposure") } else { t("This lens has no exposure compensation") }));
                } else {
                    let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, -EV_STEPS as f64, EV_STEPS as f64, 1.0);
                    scale.set_draw_value(false);
                    scale.set_round_digits(0);
                    scale.add_css_class("cam-slider");
                    scale.set_value(m.ev as f64);
                    let set = set.clone();
                    let w = self.downgrade();
                    scale.connect_value_changed(move |sc| {
                        let Some(me) = upgrade(&w) else { return };
                        let mut m = me.0.ctl.manual();
                        m.ev = sc.value().round() as i32;
                        set(m);
                    });
                    b.append(&scale);
                }
            }
        }
        if self.0.mode.get() == Mode::Video && !m.auto {
            b.append(&ink_label(t("Long shutter speeds lower the video frame rate"), &["cam-dim", "caption"]));
        }
        b.upcast()
    }

    /// The values under the pro tabs, without rebuilding the sliders being dragged.
    fn refresh_pro_values(&self) {
        let Some(lens) = self.lens() else { return };
        let m = self.0.ctl.manual();
        // (Panel and tabs each stand in a ScrolledWindow, with a Viewport between.)
        let inside = |w: Option<gtk::Widget>| w.and_downcast::<gtk::ScrolledWindow>().and_then(|s| s.child()).and_then(|v| v.first_child());
        let Some(panel) = inside(self.0.panel.first_child()) else { return };
        let Some(tabs) = inside(panel.first_child()) else { return };
        let values = [
            if m.auto { t("AUTO").to_string() } else { m.iso.to_string() },
            if m.auto { t("AUTO").to_string() } else { shutter_label(m.exposure_us) },
            m.focus.map(|v| focus_label(&lens, v)).unwrap_or_else(|| t("AF").to_string()),
            wb_label(m.wb).to_string(),
            ev_label(m.ev),
        ];
        let mut c = tabs.first_child();
        let mut i = 0;
        while let Some(btn) = c {
            if let Some(l) = btn.first_child().and_then(|col| col.last_child()).and_then(|l| l.downcast::<gtk::Label>().ok()) {
                if let Some(v) = values.get(i) {
                    l.set_label(v);
                }
            }
            i += 1;
            c = btn.next_sibling();
        }
    }

    fn night_panel(&self, s: &Settings) -> gtk::Widget {
        let b = vbox(6);
        b.set_margin_start(16);
        b.set_margin_end(16);
        b.set_margin_top(4);
        b.set_margin_bottom(4);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        let busy = self.0.ctl.state().busy;
        for (name, p) in [("HANDHELD", night::Preset::Handheld), ("TRIPOD", night::Preset::Tripod)] {
            let label = if p == night::Preset::Tripod { f("TRIPOD · {n} FRAMES", &[("n", &p.frames())]) } else { f("HANDHELD · {n} FRAMES", &[("n", &p.frames())]) };
            let b = pill(&label, s.night_preset == name, !busy, move || {
                settings::update(|s| s.night_preset = name.into());
                events::emit(Event::Settings);
            });
            // Their text wraps when the two don't fit side by side ("À MAIN LEVÉE · 6 IMAGES" next
            // to "TRÉPIED · 8 IMAGES" at a larger text size was wider than the phone).
            if let Some(l) = b.child().and_downcast::<gtk::Label>() {
                l.set_wrap(true);
                l.set_justify(gtk::Justification::Center);
            }
            row.append(&b);
        }
        b.append(&row);
        let p = night::Preset::from_name(&s.night_preset);
        let note = if p == night::Preset::Tripod {
            f("Night mode takes {n} longer photos in a row and merges them into one JPEG with less noise. It's a multi-frame merge, not one long exposure: put the phone on a tripod or something steady and don't touch it until it's done. RAW isn't saved in night mode.", &[("n", &p.frames())])
        } else {
            f("Night mode takes {n} photos in a row and merges them into one JPEG with less noise. It's a multi-frame merge, not one long exposure: hold the phone as still as you can until it's done. Things that move may look softer. RAW isn't saved in night mode.", &[("n", &p.frames())])
        };
        let l = ink_label(&note, &["cam-dim", "caption"]);
        l.set_wrap(true);
        l.set_xalign(0.0);
        b.append(&l);
        b.upcast()
    }

    fn interval_panel(&self, s: &Settings) -> gtk::Widget {
        let b = vbox(2);
        b.set_margin_top(4);
        b.set_margin_bottom(4);
        // (As wide as the longest of the three: "SPEICHERN" touched its first choice.)
        let names = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
        let choice_row = |label: &str, items: Vec<gtk::Button>| {
            let r = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            let l = ink_label(label, &["cam-dim", "caption"]);
            l.set_width_chars(8);
            l.set_xalign(0.0);
            l.set_margin_start(16);
            l.set_margin_end(8);
            names.add_widget(&l);
            r.append(&l);
            let inner = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            inner.set_margin_end(16);
            for i in items {
                inner.append(&i);
            }
            show_chosen(&inner);
            r.append(&gtk::ScrolledWindow::builder().vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).hexpand(true).child(&inner).build());
            r
        };
        let every: Vec<gtk::Button> = settings::INTERVAL_CHOICES
            .iter()
            .map(|sec| {
                let sec = *sec;
                pill(&seconds_label(sec), s.interval_seconds == sec, true, move || {
                    settings::update(|s| s.interval_seconds = sec);
                    events::emit(Event::Settings);
                })
            })
            .collect();
        b.append(&choice_row(t("EVERY"), every));
        let cur = StopRule::decode(&s.interval_stop);
        let stops: Vec<gtk::Button> = interval::STOP_CHOICES
            .iter()
            .map(|r| {
                let r = *r;
                pill(&stop_label(r), cur == Some(r), true, move || {
                    settings::update(|s| s.interval_stop = r.encode());
                    events::emit(Event::Settings);
                })
            })
            .collect();
        b.append(&choice_row(t("STOP"), stops));
        let save = vec![
            pill(t("TIMELAPSE VIDEO"), s.interval_video, true, || {
                settings::update(|s| s.interval_video = true);
                events::emit(Event::Settings);
            }),
            pill(t("PHOTOS"), !s.interval_video, true, || {
                settings::update(|s| s.interval_video = false);
                events::emit(Event::Settings);
            }),
        ];
        b.append(&choice_row(t("SAVE"), save));
        let plan = Plan { interval_ms: s.interval_seconds as u64 * 1000, stop: cur.unwrap_or(StopRule::AfterShots(300)) };
        let every = seconds_label(s.interval_seconds);
        let summary = match (plan.expected_shots(), s.interval_video) {
            (None, true) => f("A shot every {every} until you stop; every 30 shots make one second of video.", &[("every", &every)]),
            (None, false) => f("A JPEG photo every {every} until you stop.", &[("every", &every)]),
            (Some(n), true) => f("{n} shots over {time} make a {video} video at 30 fps.", &[("n", &n), ("time", &duration_label(plan.expected_duration_ms().unwrap_or(0))), ("video", &duration_label(interval::video_ms(n)))]),
            (Some(n), false) => f("{n} JPEG photos over {time}, saved in Pictures/CameraCtrl.", &[("n", &n), ("time", &duration_label(plan.expected_duration_ms().unwrap_or(0)))]),
        };
        let l = ink_label(&summary, &["cam-ink", "caption"]);
        l.set_wrap(true);
        l.set_xalign(0.0);
        l.set_margin_start(16);
        l.set_margin_end(16);
        l.set_margin_top(4);
        b.append(&l);
        let n = ink_label(t("The run goes on with the screen dimmed or off: CameraCtrl keeps the camera (and keeps the phone from suspending) until the run ends or you stop it. JPEG only; RAW isn't used."), &["cam-dim", "caption"]);
        n.set_wrap(true);
        n.set_xalign(0.0);
        n.set_margin_start(16);
        n.set_margin_end(16);
        b.append(&n);
        b.upcast()
    }

    // ---------- State ----------

    fn refresh_state(&self) {
        let st = self.0.ctl.state();
        self.0.vf.set_rotation(crate::camera::exif::degrees_for(st.orientation));
        // The thumbnail of the last photo or video. (Not when the window was closed: CameraCtrl ends once that is saved.)
        if self.0.win.widget().is_visible() && st.last.as_ref().map(|l| &l.0) != self.0.last_shown.borrow().as_ref() {
            self.0.last_shown.replace(st.last.as_ref().map(|l| l.0.clone()));
            if let Some((p, video)) = st.last.clone() {
                let w = self.downgrade();
                rt::spawn_local(async move {
                    let tex = rt::thread(move || thumbnail(&p, video)).await;
                    if let Some(me) = upgrade(&w) {
                        me.0.thumb.replace(tex.map(|(d, w, h)| viewfinder::rgba_texture(d, w, h)));
                        me.build_shutter_row();
                    }
                });
            }
        }
        self.build_shutter_row();
        // Mode tabs follow busy and recording.
        let free = !st.recording && !st.busy;
        let mut c = self.0.modes.first_child();
        let n = self.0.modes.observe_children().n_items();
        let mut i = 0;
        while let Some(w) = c {
            if i + 1 < n || self.0.mode.get() == Mode::Scan {
                w.set_sensitive(free);
            }
            i += 1;
            c = w.next_sibling();
        }
        self.refresh_tags();
    }

    fn refresh_tags(&self) {
        let st = self.0.ctl.state();
        let s = settings::load();
        let mode = self.0.mode.get();
        let top = &self.0.top_tags;
        clear(top);
        if st.recording {
            let el = ((glib::monotonic_time() - st.record_start) / 1000).max(0) as u64;
            let l = tag(&format!("● {}", duration_label(el)), "cam-tag-rec");
            top.append(&l);
        }
        if st.bracket_total > 0 {
            top.append(&tag(&f("BRACKETING · {n} OF {total}", &[("n", &(st.bracket_done + 1)), ("total", &st.bracket_total)]), "cam-tag-accent"));
        }
        if self.0.closeup.borrow().is_some() {
            let b = gtk::Button::builder().label(t("MACRO")).css_classes(["cam-macro"]).halign(gtk::Align::Center).tooltip_text(t("Close-up lens in use. Tap to go back")).build();
            let w = self.downgrade();
            b.connect_clicked(move |_| {
                if let Some(me) = upgrade(&w) {
                    me.leave_closeup();
                    me.0.closeup_paused.set(true);
                }
            });
            top.append(&b);
        }
        if let Some(e) = st.error {
            top.append(&tag(e, "cam-tag-error"));
        }
        if let Some(e) = st.no_sound.filter(|_| mode == Mode::Video) {
            top.append(&tag(e, "cam-tag-scrim"));
        }
        if let Some(lens) = self.lens() {
            if mode == Mode::Photo && !self.restricted() && s.format != "JPEG" && lens.resolve_raw(None).is_none() {
                top.append(&tag(t("This lens has no RAW output; saving JPEG"), "cam-tag-scrim"));
            }
        }
        if mode == Mode::Night && st.night_total > 0 {
            let text = if st.night_frames >= st.night_total { f("MERGING {n} FRAMES…", &[("n", &st.night_total)]) } else { f("HOLD STILL · FRAME {n} OF {total}", &[("n", &st.night_frames), ("total", &st.night_total)]) };
            top.append(&tag(&text, "cam-tag-accent"));
        } else if mode == Mode::Night && st.last_night_merged > 0 {
            top.append(&tag(&f("Last night photo: {n} frames merged", &[("n", &st.last_night_merged)]), "cam-tag-scrim"));
        }
        if mode == Mode::Scan && st.scanned.is_none() {
            top.append(&tag(t("Point at a QR code or barcode"), "cam-tag-scrim"));
        }
        if let Some(r) = crate::interval::last_result() {
            top.append(&tag(&r, if crate::interval::last_failed() { "cam-tag-error" } else { "cam-tag-scrim" }));
        }
        let bottom = &self.0.bottom_tags;
        clear(bottom);
        let m = self.0.ctl.manual();
        if (m.zoom - 1.0).abs() > 0.04 {
            bottom.append(&tag(&format!("{}×", crate::i18n::one_decimal(m.zoom as f64)), "cam-tag-scrim"));
        }
        if !st.saving.is_empty() {
            bottom.append(&tag(&st.saving, "cam-tag-scrim"));
        }
        if mode == Mode::Video && !st.video_extras.is_empty() {
            bottom.append(&tag(&st.video_extras, "cam-tag-scrim"));
        }
        self.0.aids.queue_draw();
        // A scanned code.
        if mode == Mode::Scan {
            if let Some(found) = st.scanned.clone() {
                if self.0.win.widget().visible_dialog().is_none() {
                    let ctl = self.0.ctl.clone();
                    crate::ui::scan_sheet::show(&self.0.win, &found, Rc::new(move || ctl.resume_scan()));
                }
            }
        }
    }

    /// For checking flows on a device (CAMERACTRL_ACTIONS="2:shoot,6:mode:video,..."): each
    /// action after that many seconds from the start.
    pub fn test_actions(&self, spec: &str) {
        for item in spec.split(',') {
            let Some((secs, action)) = item.split_once(':') else { continue };
            let Ok(secs) = secs.trim().parse::<f64>() else { continue };
            let action = action.trim().to_string();
            let w = self.downgrade();
            glib::timeout_add_local_once(std::time::Duration::from_millis((secs * 1000.0) as u64), move || {
                let Some(me) = upgrade(&w) else { return };
                let (name, arg) = action.split_once(':').unwrap_or((action.as_str(), ""));
                match name {
                    "shoot" => me.shoot(),
                    "mode" => me.set_mode(match arg {
                        "night" => Mode::Night,
                        "video" => Mode::Video,
                        "interval" => Mode::Interval,
                        "scan" => Mode::Scan,
                        _ => Mode::Photo,
                    }),
                    "pro" => {
                        me.0.pro.set(!me.0.pro.get());
                        me.rebuild();
                    }
                    "tab" => {
                        me.0.pro_tab.set(match arg {
                            "shutter" => ProTab::Shutter,
                            "focus" => ProTab::Focus,
                            "wb" => ProTab::Wb,
                            "ev" => ProTab::Ev,
                            _ => ProTab::Iso,
                        });
                        me.rebuild();
                    }
                    "lens" => {
                        let n: usize = arg.parse().unwrap_or(1);
                        if let Some(l) = me.lenses().get(n.saturating_sub(1)).cloned() {
                            me.pick_lens(&l);
                        }
                    }
                    "manual" => {
                        let mut m = me.0.ctl.manual();
                        m.auto = false;
                        if let Some((iso, us)) = arg.split_once('/') {
                            m.iso = iso.parse().unwrap_or(m.iso);
                            m.exposure_us = us.parse().unwrap_or(m.exposure_us);
                        }
                        me.0.ctl.set_manual(m);
                        me.rebuild();
                    }
                    "focus" => {
                        let mut m = me.0.ctl.manual();
                        m.focus = arg.parse().ok();
                        me.0.ctl.set_manual(m);
                        me.rebuild();
                    }
                    "wb" => {
                        let mut m = me.0.ctl.manual();
                        m.wb = Wb::ALL.into_iter().find(|w| format!("{w:?}").eq_ignore_ascii_case(arg)).unwrap_or(Wb::Auto);
                        me.0.ctl.set_manual(m);
                        me.rebuild();
                    }
                    "zoom" => {
                        let mut m = me.0.ctl.manual();
                        m.zoom = arg.parse::<f32>().unwrap_or(1.0).clamp(1.0, MAX_ZOOM);
                        me.0.vf.set_zoom(m.zoom);
                        me.0.ctl.set_manual(m);
                        me.refresh_state();
                    }
                    "torch" => {
                        let mut m = me.0.ctl.manual();
                        m.torch = arg == "on";
                        me.0.ctl.set_manual(m);
                        me.rebuild();
                    }
                    "use" => me.deliver(),
                    "retake" => {
                        me.0.review.replace(None);
                        me.0.stack.set_visible_child_name("camera");
                    }
                    "stop" => crate::interval::stop(),
                    "scan" => {
                        let found = crate::scan::Scanned { content: crate::scan::parse(arg), format: "QR_CODE".into() };
                        crate::ui::scan_sheet::show(&me.0.win, &found, Rc::new(|| {}));
                    }
                    "page" => crate::ui::you::open_named(&me.0.win, arg),
                    "egg" => me.easter_egg(),
                    "pin" => crate::ui::lock::test_enter(arg),
                    "addwifi" => {
                        if let crate::scan::Content::Wifi { ssid, password, security, hidden, .. } = crate::scan::parse(arg) {
                            if let Some(v) = crate::ui::scan_sheet::nm_settings(&ssid, password.as_deref(), security, hidden) {
                                crate::ui::scan_sheet::add_network(&me.0.win, v);
                            }
                        }
                    }
                    "layout" => {
                        fn dump(w: &gtk::Widget, depth: usize) {
                            if depth > 16 {
                                return;
                            }
                            let (min, nat, _, _) = w.measure(gtk::Orientation::Horizontal, -1);
                            eprintln!("{}{} {:?} w={} min={} nat={}", "  ".repeat(depth), w.type_().name(), w.css_classes(), w.width(), min, nat);
                            let mut c = w.first_child();
                            while let Some(x) = c {
                                dump(&x, depth + 1);
                                c = x.next_sibling();
                            }
                        }
                        dump(me.0.win.widget().upcast_ref(), 0);
                    }
                    "close" => me.0.win.widget().close(),
                    "quit" => {
                        if let Some(a) = crate::app::get() {
                            a.quit();
                        }
                    }
                    _ => {}
                }
            });
        }
    }

    // ---------- Drawing ----------

    fn draw_aids(&self, cr: &gtk::cairo::Context, w: f64, h: f64) {
        let s = settings::load();
        let mode = self.0.mode.get();
        if s.grid && mode != Mode::Scan {
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.4);
            cr.set_line_width(1.5);
            for i in 1..3 {
                let x = w * i as f64 / 3.0;
                let y = h * i as f64 / 3.0;
                cr.move_to(x, 0.0);
                cr.line_to(x, h);
                cr.move_to(0.0, y);
                cr.line_to(w, y);
            }
            let _ = cr.stroke();
        }
        if let Some(tilt) = self.0.tilt.get().filter(|_| s.level && mode != Mode::Scan) {
            let (cx, cy) = (w / 2.0, h / 2.0);
            let half = w * 0.22;
            cr.set_source_rgba(0.949, 0.949, 0.933, 0.7);
            cr.set_line_width(3.0);
            cr.move_to(cx - half - 28.0, cy);
            cr.line_to(cx - half - 8.0, cy);
            cr.move_to(cx + half + 8.0, cy);
            cr.line_to(cx + half + 28.0, cy);
            let _ = cr.stroke();
            let level = tilt.abs() < 1.0;
            if level {
                let a = crate::theme::palette().accent;
                cr.set_source_rgb(a.0 as f64, a.1 as f64, a.2 as f64);
                cr.set_line_width(4.0);
            } else {
                cr.set_source_rgb(0.949, 0.949, 0.933);
            }
            let a = (tilt as f64).to_radians();
            cr.move_to(cx - half * a.cos(), cy - half * a.sin());
            cr.line_to(cx + half * a.cos(), cy + half * a.sin());
            let _ = cr.stroke();
        }
        if mode == Mode::Scan {
            let side = w.min(h) * 0.62;
            cr.set_source_rgba(1.0, 1.0, 1.0, 0.8);
            cr.set_line_width(4.0);
            rounded(cr, (w - side) / 2.0, (h - side) / 2.0, side, side, 28.0);
            let _ = cr.stroke();
        }
        if let Some((x, y, at)) = self.0.focus_point.get() {
            let age = now_ms() - at;
            if age < 1400 {
                let k = 1.0 - (age as f64 / 1400.0).powi(3);
                cr.set_source_rgba(0.949, 0.949, 0.933, k);
                cr.set_line_width(1.5);
                cr.arc(x, y, 32.0 * (0.8 + 0.2 * k), 0.0, std::f64::consts::TAU);
                let _ = cr.stroke();
            }
        }
    }

    fn draw_hist(&self, cr: &gtk::cairo::Context, w: f64, h: f64) {
        rounded(cr, 0.0, 0.0, w, h, 8.0);
        cr.set_source_rgba(0.0, 0.0, 0.0, 0.4);
        let _ = cr.fill();
        let Some(bins) = self.0.hist_bins.borrow().clone() else { return };
        let top = bins.iter().copied().max().unwrap_or(0);
        if top == 0 {
            return;
        }
        let peak = (top as f64).sqrt();
        let step = w / bins.len() as f64;
        cr.move_to(0.0, h);
        for (i, n) in bins.iter().enumerate() {
            let y = h - h * 0.9 * (*n as f64).sqrt() / peak;
            cr.line_to(i as f64 * step, y);
            cr.line_to((i + 1) as f64 * step, y);
        }
        cr.line_to(w, h);
        cr.close_path();
        cr.set_source_rgba(0.949, 0.949, 0.933, 0.8);
        let _ = cr.fill();
        let a = crate::theme::palette().accent;
        cr.set_source_rgb(a.0 as f64, a.1 as f64, a.2 as f64);
        cr.set_line_width(3.0);
        if bins[0] > top / 8 {
            cr.move_to(1.0, 0.0);
            cr.line_to(1.0, h);
        }
        if bins[bins.len() - 1] > top / 8 {
            cr.move_to(w - 1.0, 0.0);
            cr.line_to(w - 1.0, h);
        }
        let _ = cr.stroke();
    }
}

fn upgrade(w: &Weak<P>) -> Option<CameraPage> {
    w.upgrade().map(CameraPage)
}

fn rounded(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    let r = r.min(w / 2.0).min(h / 2.0);
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -std::f64::consts::FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, std::f64::consts::FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, std::f64::consts::FRAC_PI_2, std::f64::consts::PI);
    cr.arc(x + r, y + r, r, std::f64::consts::PI, 1.5 * std::f64::consts::PI);
    cr.close_path();
}

/// A slider on a logarithmic scale (ISO and shutter speed feel even across their range).
fn log_slider(lo: f64, hi: f64, value: f64) -> gtk::Scale {
    let s = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.001);
    s.set_hexpand(true);
    s.set_draw_value(false);
    s.add_css_class("cam-slider");
    s.set_value(((value.clamp(lo, hi) / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0));
    s
}

/// A small square picture of the last photo (upright) or the first frame of a video, as RGBA.
fn thumbnail(p: &std::path::Path, video: bool) -> Option<(Vec<u8>, u32, u32)> {
    let pb = if video {
        video_frame(p)?
    } else {
        let pb = gtk::gdk_pixbuf::Pixbuf::from_file_at_scale(p, 160, 160, true).ok()?;
        pb.apply_embedded_orientation().unwrap_or(pb)
    };
    // The middle square, as the round button shows it.
    let side = pb.width().min(pb.height());
    let pb = pb.new_subpixbuf((pb.width() - side) / 2, (pb.height() - side) / 2, side, side);
    let pb = if pb.has_alpha() { pb } else { pb.add_alpha(false, 0, 0, 0).ok()? };
    let (w, h, stride) = (pb.width() as u32, pb.height() as u32, pb.rowstride() as usize);
    let bytes = pb.read_pixel_bytes();
    let mut out = vec![0u8; (w * h * 4) as usize];
    for y in 0..h as usize {
        out[y * w as usize * 4..(y + 1) * w as usize * 4].copy_from_slice(&bytes[y * stride..y * stride + w as usize * 4]);
    }
    Some((out, w, h))
}

fn video_frame(p: &std::path::Path) -> Option<gtk::gdk_pixbuf::Pixbuf> {
    use gst::prelude::*;
    let loc = p.to_string_lossy().replace('"', "");
    let pipe = gst::parse::launch(&format!("filesrc location=\"{loc}\" ! decodebin ! videoconvert ! videoflip method=automatic ! videoscale ! video/x-raw,format=RGBA,width=160,pixel-aspect-ratio=1/1 ! appsink name=s")).ok()?.downcast::<gst::Pipeline>().ok()?;
    let sink = pipe.by_name("s")?.downcast::<gst_app::AppSink>().ok()?;
    // (The phone's video chip gives no picture to this chain.)
    super::hwseek::watch(pipe.upcast_ref(), true);
    pipe.set_state(gst::State::Paused).ok()?;
    let sample = sink.try_pull_preroll(gst::ClockTime::from_seconds(5));
    let _ = pipe.set_state(gst::State::Null);
    let sample = sample?;
    let caps = sample.caps()?;
    let st = caps.structure(0)?;
    let (w, h) = (st.get::<i32>("width").ok()?, st.get::<i32>("height").ok()?);
    let buf = sample.buffer()?.map_readable().ok()?;
    let stride = (w * 4) as usize;
    let data = buf.as_slice().get(..stride * h as usize)?.to_vec();
    Some(gtk::gdk_pixbuf::Pixbuf::from_bytes(&glib::Bytes::from_owned(data), gtk::gdk_pixbuf::Colorspace::Rgb, true, 8, w, h, stride as i32))
}
