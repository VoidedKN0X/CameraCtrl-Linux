// SPDX-License-Identifier: GPL-3.0-only
//! The window (MainActivity.kt, AppRoot.kt): no tabs, the camera fills the screen; the camera
//! modes page, You and Settings open on top of it. Navigation, toasts and the app lock.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;

use crate::i18n::t;
use crate::camera::controller::Mode;
use crate::data::lock;

/// How the window was opened.
#[derive(Clone)]
pub enum Launch {
    /// The full app, in this mode.
    Normal(Mode),
    /// One photo for another app or a script, written to this file (CaptureActivity's
    /// IMAGE_CAPTURE); [done] gets the file, or None when it was cancelled.
    Photo(PathBuf, Rc<dyn Fn(Option<PathBuf>)>),
}

#[derive(Clone)]
pub struct Window(Rc<Inner>);

struct Inner {
    win: adw::ApplicationWindow,
    nav: adw::NavigationView,
    toasts: adw::ToastOverlay,
    launch: RefCell<Launch>,
    camera: RefCell<Option<crate::ui::camera::CameraPage>>,
    started: Cell<bool>,
}

thread_local! {
    static CURRENT: RefCell<Option<Window>> = const { RefCell::new(None) };
    static INHIBIT: Cell<u32> = const { Cell::new(0) };
}

/// Keeps the phone from going idle or suspending (recording, an interval run).
pub fn inhibit(on: bool) {
    let Some(app) = crate::app::get() else { return };
    INHIBIT.with(|i| {
        if on && i.get() == 0 {
            let w = Window::current().map(|w| w.0.win.clone().upcast::<gtk::Window>());
            let cookie = app.inhibit(w.as_ref(), gtk::ApplicationInhibitFlags::IDLE | gtk::ApplicationInhibitFlags::SUSPEND, Some("CameraCtrl"));
            i.set(cookie.max(1));
        } else if !on && i.get() != 0 {
            app.uninhibit(i.get());
            i.set(0);
        }
    });
}

impl Window {
    pub fn new(app: &adw::Application, launch: Launch) -> Self {
        let nav = adw::NavigationView::new();
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&nav));
        let win = adw::ApplicationWindow::builder().application(app).title("CameraCtrl").default_width(400).default_height(800).width_request(360).height_request(120).build();
        crate::ui::calm::dialogs(&win);
        crate::ui::cover::install(&win, &toasts);
        crate::ui::touchtext::install(&win);
        // Closed screens and dialogs are freed (release.rs).
        crate::ui::release::watch(&win, &nav);
        win.add_css_class("camera-window");
        win.connect_close_request(|_| {
            lock::left_app();
            if let Some(w) = Window::current() {
                if let Some(c) = w.camera() {
                    c.window_closed();
                }
                if let Launch::Photo(_, done) = w.0.launch.borrow().clone() {
                    done(None);
                }
            }
            CURRENT.with(|c| c.replace(None));
            glib::Propagation::Proceed
        });
        win.connect_is_active_notify(|w| {
            let Some(me) = Window::current() else { return };
            if !w.is_active() {
                lock::left_app();
                // Cloned out first: set_active closes the camera and must not run inside a borrow.
                if let Some(c) = me.camera() {
                    c.set_active(false);
                }
            } else {
                if lock::needs_unlock() {
                    me.show_lock();
                }
                lock::here();
                me.resume();
            }
        });
        let this = Self(Rc::new(Inner { win, nav, toasts, launch: RefCell::new(launch), camera: RefCell::new(None), started: Cell::new(false) }));
        CURRENT.with(|c| c.replace(Some(this.clone())));
        this
    }

    pub fn current() -> Option<Window> {
        CURRENT.with(|c| c.borrow().clone())
    }
    pub fn present(&self) {
        self.0.win.present();
    }
    pub fn widget(&self) -> &adw::ApplicationWindow {
        &self.0.win
    }
    pub fn nav(&self) -> &adw::NavigationView {
        &self.0.nav
    }
    pub fn push(&self, p: &adw::NavigationPage) {
        self.0.nav.push(p);
    }
    pub fn toast(&self, t: &str) {
        let toast = adw::Toast::new("");
        toast.set_custom_title(Some(&message_label(t, self.0.win.width(), 30)));
        toast.set_timeout(4);
        self.0.toasts.add_toast(toast);
    }
    pub fn launch(&self) -> Launch {
        self.0.launch.borrow().clone()
    }
    pub fn camera(&self) -> Option<crate::ui::camera::CameraPage> {
        self.0.camera.borrow().clone()
    }

    pub fn start(&self) {
        let me = self.clone();
        crate::saved::on_failure(move || {
            let now = me.0.win.is_visible() && !lock::is_locked();
            if now {
                me.toast(t("This couldn't be saved. Is this phone's storage full?"));
            }
            now
        });
        if lock::needs_unlock() {
            lock::lock();
        }
        self.show_main();
        if lock::enabled() && lock::is_locked() {
            self.show_lock();
        }
        tell_unreadable(&self.0.win);
        crate::saved::later();
        self.0.started.set(true);
    }

    pub fn show_main(&self) {
        let page = crate::ui::camera::CameraPage::new(self);
        self.0.nav.replace(&[page.page()]);
        self.0.camera.replace(Some(page.clone()));
        page.set_active(!(lock::enabled() && lock::is_locked()));
    }

    /// Another mode asked for from outside (the desktop actions) while the window is open.
    pub fn open_mode(&self, m: Mode) {
        if let Some(home) = self.0.nav.find_page("camera") {
            self.0.nav.pop_to_page(&home);
        }
        if let Some(c) = self.camera() {
            c.set_mode(m);
        }
    }

    pub fn show_lock(&self) {
        if crate::ui::cover::shown(&self.0.win) {
            return;
        }
        lock::lock();
        // Nothing of the app shows while it's locked: sheets and dialogs close, the camera too.
        let mut dialog = self.0.win.visible_dialog();
        while let Some(d) = dialog {
            // (Hidden first: its closing would go on once the window is back, over the lock.)
            d.set_visible(false);
            d.force_close();
            dialog = self.0.win.visible_dialog();
        }
        if let Some(c) = self.camera() {
            c.set_active(false);
        }
        crate::ui::lock::lock_screen(self);
    }

    /// After unlocking.
    pub fn unlocked(&self) {
        self.resume();
    }

    /// The camera on: only unlocked and with the viewfinder on screen (not under Settings or You).
    /// (The lock isn't a page: "camera" is still the visible page behind it.)
    fn resume(&self) {
        let locked = lock::enabled() && lock::is_locked();
        if let Some(c) = self.camera().filter(|_| !locked && self.0.nav.visible_page().and_then(|p| p.tag()).as_deref() == Some("camera")) {
            c.set_active(true);
        }
    }
}

/// Says once what of the app's own files couldn't be read.
/// Not behind the app lock: the note stays until it is unlocked (lock.rs asks again then).
pub fn tell_unreadable(win: &adw::ApplicationWindow) {
    if crate::ui::cover::shown(win) {
        return;
    }
    crate::ui::unreadable::tell(win, &[
        (crate::data::settings::path(), t("Settings: some are back to what they were at the start. Check them.")),
        (crate::data::lock::lost_file(), t("App lock: what it saved was damaged, so the lock is off now. Set a PIN again.")),
    ]);
}

/// A message's words: a long text wraps instead of being cut off at the edge. No more characters a line than there is
/// room for beside the close button, in a narrow window or with large text, or the message is measured too low for its
/// lines and the first and last line are cut off. `width`: the window's, `most`: characters a line at most.
fn message_label(text: &str, width: i32, most: i32) -> gtk::Label {
    let label = gtk::Label::builder().label(text).wrap_mode(gtk::pango::WrapMode::WordChar).justify(gtk::Justification::Center).build();
    let m = label.pango_context().metrics(None, None);
    let letter = m.approximate_char_width().max(m.approximate_digit_width()).max(1) as f64 / gtk::pango::SCALE as f64;
    let fit = |beside: i32| ((if width == 0 { 360 } else { width } - beside) as f64 / letter) as i32;
    let chars = fit(136).clamp(8, most);
    // (But as many as its longest word has, up to 19: a word stays whole where there is room.)
    let chars = text.split_whitespace().map(|w| w.chars().count() as i32).max().unwrap_or(0).min(19).min(fit(96)).max(chars);
    label.set_wrap(text.chars().count() as i32 > chars);
    label.set_max_width_chars(chars);
    label
}
