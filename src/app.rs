// SPDX-License-Identifier: GPL-3.0-only
//! The application object, test mode, and feedbackd: short vibrations (Android's haptic
//! feedback) and the camera sounds (the shutter click, through the phone's feedback theme).

use std::cell::RefCell;

thread_local! {
    static APP: RefCell<Option<adw::Application>> = const { RefCell::new(None) };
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

/// The phone's own sound for `event` ("camera-shutter"). Does nothing without feedbackd.
pub fn feedback(event: &'static str) {
    thread_local! {
        /// (A signal ends when it's dropped.)
        static LAST: RefCell<Option<crate::feedback::Signal>> = const { RefCell::new(None) };
    }
    LAST.with(|l| l.replace(Some(crate::feedback::Signal::start(app_id(), event, &[], crate::feedback::ONCE))));
}

pub fn haptic(event: &'static str) {
    crate::haptic::haptic(crate::app::app_id(), event);
}
