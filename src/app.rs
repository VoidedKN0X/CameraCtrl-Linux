// SPDX-License-Identifier: GPL-3.0-only
//! The application object, test mode, and feedbackd: short vibrations (Android's haptic
//! feedback) and the camera sounds (the shutter click, through the phone's feedback theme).

use std::cell::RefCell;

use gtk::prelude::*;
use gtk::{gio, glib};

thread_local! {
    static APP: RefCell<Option<adw::Application>> = const { RefCell::new(None) };
    static FEEDBACK: RefCell<Option<gio::DBusProxy>> = const { RefCell::new(None) };
}

/// CAMERACTRL_TEST=1: its own app id, keyring items and folders (see paths.rs), so a test run
/// never meets the real CameraCtrl, its settings or the photos in Pictures.
pub fn test_mode() -> bool {
    crate::test_env("CAMERACTRL_TEST").map(|v| v == "1").unwrap_or(false)
}

pub fn app_id() -> &'static str {
    if test_mode() { "com.vknxworks.CameraCtrl.Test" } else { crate::APP_ID }
}

pub fn set(app: &adw::Application) {
    APP.with(|a| a.replace(Some(app.clone())));
}

pub fn get() -> Option<adw::Application> {
    APP.with(|a| a.borrow().clone())
}

/// A feedbackd event ("camera-shutter", "button-pressed", ...). Does nothing without feedbackd.
pub fn feedback(event: &'static str) {
    let have = FEEDBACK.with(|f| f.borrow().clone());
    let send = move |p: &gio::DBusProxy| {
        let hints = glib::VariantDict::new(None).end();
        p.call("TriggerFeedback", Some(&(app_id(), event, hints, -1i32).to_variant()), gio::DBusCallFlags::NONE, 1000, gio::Cancellable::NONE, |_| {});
    };
    match have {
        Some(p) => send(&p),
        None => {
            gio::DBusProxy::for_bus(gio::BusType::Session, gio::DBusProxyFlags::DO_NOT_LOAD_PROPERTIES | gio::DBusProxyFlags::DO_NOT_CONNECT_SIGNALS, None, "org.sigxcpu.Feedback", "/org/sigxcpu/Feedback", "org.sigxcpu.Feedback", gio::Cancellable::NONE, move |r| {
                if let Ok(p) = r {
                    send(&p);
                    FEEDBACK.with(|f| f.replace(Some(p)));
                }
            });
        }
    }
}

pub fn haptic(event: &'static str) {
    feedback(event);
}
