// SPDX-License-Identifier: GPL-3.0-only
//! Settings (SettingsScreen.kt, BackupSection.kt), opened from the You page: photo, viewfinder
//! and video, the settings file, appearance, and privacy and security with the app lock.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::data::backup::{self, BackupError};
use crate::data::lock;
use crate::data::settings::{self, LOCK_TIMEOUTS};
use crate::events::{self, Event};
use crate::i18n::{f, t};
use crate::rt;
use crate::ui::widgets::*;
use crate::ui::window::Window;

pub fn sub_page(title: &str, tag: &str, child: &impl IsA<gtk::Widget>) -> adw::NavigationPage {
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&BackBar::new(title, None, None).hb);
    tv.set_content(Some(child));
    adw::NavigationPage::builder().title(title).name(tag).child(&tv).build()
}

pub fn page(win: &Window) -> adw::NavigationPage {
    let col = column();
    build(win, &col);
    let page = sub_page(t("Settings"), "settings", &scrolled(&col));
    let (w, c) = (win.clone(), col.clone());
    let again: Rc<dyn Fn()> = Rc::new(move || {
        let scroll = c.ancestor(gtk::ScrolledWindow::static_type()).and_then(|s| s.downcast::<gtk::ScrolledWindow>().ok()).map(|s| s.vadjustment().value());
        clear(&c);
        build(&w, &c);
        if let Some(v) = scroll {
            let c2 = c.clone();
            glib::idle_add_local_once(move || {
                if let Some(s) = c2.ancestor(gtk::ScrolledWindow::static_type()).and_then(|s| s.downcast::<gtk::ScrolledWindow>().ok()) {
                    s.vadjustment().set_value(v);
                }
            });
        }
    });
    // Also when coming back from a PIN page: left without the PIN, or with the lock now on or off.
    let (back, first) = (again.clone(), std::cell::Cell::new(true));
    page.connect_showing(move |_| {
        if !first.replace(false) {
            back();
        }
    });
    events::on(Event::Settings, &col, move || again());
    page
}

/// A row that shows its current choice and picks another in a bottom sheet (GroupChoice).
fn choice<T: Clone + PartialEq + 'static>(win: &Window, title: &str, icon_name: &str, options: Vec<(T, String)>, selected: T, on: impl Fn(T) + 'static) -> adw::ActionRow {
    let current = options.iter().find(|(v, _)| *v == selected).map(|(_, n)| n.clone()).unwrap_or_default();
    let (w, title2) = (win.clone(), title.to_string());
    let on = Rc::new(on);
    nav_row(title, Some(&current), Some(icon_name), move || {
        let on = on.clone();
        choice_sheet(w.widget(), &title2, options.clone(), Some(selected.clone()), move |v| on(v));
    })
}

fn set(f: impl FnOnce(&mut settings::Settings)) {
    settings::update(f);
    events::emit(Event::Settings);
}

pub fn theme_name(k: &str) -> &'static str {
    match k {
        "light" => t("Light"),
        "dark" => t("Dark"),
        "black" => t("Pure black"),
        _ => t("Follow system"),
    }
}

pub fn lock_timeout_label(s: i64) -> &'static str {
    match s {
        0 => t("As soon as you leave the app"),
        60 => t("After 1 minute away"),
        300 => t("After 5 minutes away"),
        900 => t("After 15 minutes away"),
        3600 => t("After 1 hour away"),
        _ => t("Only when the app restarts"),
    }
}

fn sw(title: &str, sub: &str, icon: &str, on: bool, set_to: impl Fn(&mut settings::Settings, bool) + 'static) -> adw::SwitchRow {
    let set_to = Rc::new(set_to);
    switch_row(title, Some(sub), Some(icon), on, move |v| {
        let s2 = set_to.clone();
        set(move |s| s2(s, v));
    })
}

fn build(win: &Window, col: &gtk::Box) {
    let s = settings::load();

    let g = group(Some(t("Photo")), Some(t("RAW files are the sensor's own data, saved as DNG for any RAW editor such as LumenCtrl. Photos go to Pictures/CameraCtrl, videos to Videos/CameraCtrl. No location is ever saved.")));
    g.add(&choice(win, t("Format"), "image-x-generic-symbolic", vec![("RAW_JPEG".to_string(), t("RAW (DNG) + JPEG").to_string()), ("RAW".into(), t("RAW (DNG) only").into()), ("JPEG".into(), t("JPEG only").into())], s.format.clone(), |v| set(|s| s.format = v)));
    let raws: Vec<(Option<String>, String)> = vec![(None, t("Best this lens offers").into()), (Some("RAW16".into()), t("RAW16 → DNG").into()), (Some("RAW12".into()), t("RAW12 → DNG").into()), (Some("RAW10".into()), t("RAW10 → DNG").into())];
    g.add(&choice(win, t("RAW profile"), "cameractrl-raw-symbolic", raws, s.raw_profile.clone(), |v| set(|s| s.raw_profile = v)));
    g.add(&choice(win, t("JPEG quality"), "cameractrl-quality-symbolic", [90u32, 95, 100].iter().map(|q| (*q, format!("{q} %"))).collect(), s.jpeg_quality, |v| set(|s| s.jpeg_quality = v)));
    g.add(&choice(win, t("Self-timer"), "cameractrl-timer-symbolic", vec![(0u32, t("Off").to_string()), (3, "3 s".into()), (10, "10 s".into())], s.timer, |v| set(|s| s.timer = v)));
    g.add(&sw(t("Grid"), t("Rule-of-thirds lines over the viewfinder"), "cameractrl-grid-symbolic", s.grid, |s, v| s.grid = v));
    g.add(&sw(t("Shutter sound"), t("Some countries require it; your phone may play it anyway"), "audio-volume-high-symbolic", s.shutter_sound, |s, v| s.shutter_sound = v));
    g.add(&sw(t("Volume keys take photos"), t("Either volume key takes a photo, or starts and stops a video, while the viewfinder is open"), "audio-volume-low-symbolic", s.volume_shutter, |s, v| s.volume_shutter = v));
    g.add(&sw(t("Switch lens for close-ups"), t("When the subject is closer than the lens in use can focus, switch to the lens that focuses closer and back again, going by what your phone reports for each lens"), "cameractrl-macro-symbolic", s.close_up_switch, |s, v| s.close_up_switch = v));
    col.append(&g);

    let g = group(Some(t("Viewfinder")), Some(t("The histogram and focus peaking are worked out from the viewfinder picture on the phone, a few times a second.")));
    g.add(&sw(t("Histogram"), t("Brightness of the picture, from dark to light; an orange edge means something is pure black or pure white"), "cameractrl-histogram-symbolic", s.histogram, |s, v| s.histogram = v));
    g.add(&sw(t("Focus peaking"), t("Marks the sharpest edges in orange while you focus by hand (Pro, Focus)"), "cameractrl-peaking-symbolic", s.peaking, |s, v| s.peaking = v));
    g.add(&sw(t("Level"), t("A line that stays level with the horizon; it turns orange when the phone is straight"), "cameractrl-level-symbolic", s.level, |s, v| s.level = v));
    col.append(&g);

    let g = group(Some(t("Video")), Some(t("A frame rate is used only where the lens can record it at the chosen resolution; otherwise videos are 30 fps. The line under the viewfinder shows what is used.")));
    g.add(&choice(win, t("Resolution"), "camera-video-symbolic", vec![(true, "4K (2160p)".to_string()), (false, "1080p".into())], s.video_uhd, |v| set(|s| s.video_uhd = v)));
    g.add(&choice(win, t("Frame rate"), "cameractrl-speed-symbolic", settings::VIDEO_FPS.iter().map(|v| (*v, f("{n} fps", &[("n", v)]))).collect(), s.video_fps, |v| set(|s| s.video_fps = v)));
    g.add(&choice(win, t("Codec"), "cameractrl-movie-symbolic", vec![(true, t("HEVC (H.265), smaller files").to_string()), (false, t("H.264, plays everywhere").into())], s.hevc, |v| set(|s| s.hevc = v)));
    col.append(&g);

    // Android's switches for these would do nothing here: say so instead of showing them.
    let g = group(Some(t("Not on this phone")), None);
    g.add(&row(t("Maximum resolution, zero shutter lag, Ultra HDR, stabilisation and 10-bit video"), Some(t("The camera software of Linux phones (libcamera) doesn't offer these for this phone's cameras, so there's nothing to switch on. A settings file from Android keeps your choices for them.")), Some("dialog-information-symbolic")));
    col.append(&g);

    backup_group(win, col);

    let g = group(Some(t("Appearance")), None);
    g.add(&choice(win, t("Theme"), "preferences-color-symbolic", crate::theme::CHOICES.iter().map(|(k, _)| (k.to_string(), theme_name(k).to_string())).collect(), s.theme.clone(), |v| {
        set(|s| s.theme = v.clone());
        crate::theme::apply(&v);
    }));
    g.add(&switch_row(t("Colour from wallpaper"), Some(t("Use your wallpaper's colour as the accent instead of this app's own")), Some("preferences-color-symbolic"), s.wallpaper_colour, |on| {
        let s = settings::update(|s| s.wallpaper_colour = on);
        crate::theme::set_options(s.wallpaper_colour, s.reduce_transparency);
    }));
    g.add(&switch_row(t("Reduce transparency"), Some(t("Solid panels instead of glass, nothing blurred")), Some("cameractrl-layers-symbolic"), s.reduce_transparency, |on| {
        let s = settings::update(|s| s.reduce_transparency = on);
        crate::theme::set_options(s.wallpaper_colour, s.reduce_transparency);
    }));
    col.append(&g);

    privacy_group(win, col, &s);
}

fn backup_group(win: &Window, col: &gtk::Box) {
    let g = group(Some(t("Settings file")), Some(t("The app lock and privacy settings are never in a settings file, so importing one can't turn them off.")));
    let w = win.clone();
    g.add(&action_row(t("Export settings"), Some(t("Save your photo, viewfinder and video settings to a file")), Some("cameractrl-download-symbolic"), move || {
        lock::expect_return();
        let today = glib::DateTime::now_local().ok().and_then(|d| d.format("%Y-%m-%d").ok()).map(|s| s.to_string()).unwrap_or_default();
        let d = gtk::FileDialog::builder().initial_name(format!("cameractrl-settings-{today}.json")).modal(true).build();
        let w2 = w.clone();
        d.save(Some(w.widget()), gio::Cancellable::NONE, move |res| {
            let Ok(file) = res else { return };
            let now = glib::DateTime::now_local().ok().and_then(|d| d.format_iso8601().ok()).map(|s| s.to_string()).unwrap_or_default();
            let text = backup::export(&settings::load(), &now);
            let ok = file.path().is_some_and(|p| std::fs::write(p, text).is_ok());
            w2.toast(if ok { t("Settings exported") } else { t("Couldn't save the settings file") });
        });
    }));
    let w = win.clone();
    g.add(&action_row(t("Import settings"), Some(t("Use the settings from a CameraCtrl settings file")), Some("cameractrl-upload-symbolic"), move || {
        lock::expect_return();
        let d = gtk::FileDialog::builder().modal(true).build();
        let w2 = w.clone();
        d.open(Some(w.widget()), gio::Cancellable::NONE, move |res| {
            let Ok(file) = res else { return };
            let Some(p) = file.path() else { return };
            import_file(&w2, &p);
        });
    }));
    col.append(&g);
}

/// Reads a settings file and asks before importing it (also from the command line, for checks).
pub fn import_file(w: &Window, p: &std::path::Path) {
    let bytes = match std::fs::metadata(p) {
        Ok(m) if m.len() as usize > backup::MAX_BYTES => None,
        Ok(_) => std::fs::read(p).ok(),
        Err(_) => None,
    };
    let Some(bytes) = bytes else {
        w.toast(t("This isn't a CameraCtrl settings file"));
        return;
    };
    match backup::parse(&String::from_utf8_lossy(&bytes)) {
        Err(BackupError::TooNew) => w.toast(t("This settings file is from a newer CameraCtrl. Update CameraCtrl first.")),
        Err(BackupError::NotValid) => w.toast(t("This isn't a CameraCtrl settings file")),
        Ok(b) => {
            let cur = settings::load();
            let new = backup::applied(&cur, &b.settings);
            let when: String = b.created_at.clone().unwrap_or_else(|| "?".into()).chars().take(10).collect();
            let names = backup::changed(&cur, &new);
            if names.is_empty() {
                let d = adw::AlertDialog::new(Some(t("Import settings?")), Some(&f("The settings file from {date} has the same settings you use now. Nothing changes.", &[("date", &when)])));
                d.add_response("ok", t("OK"));
                d.present(Some(w.widget()));
                auto_respond(&d);
                return;
            }
            let body = f("The settings file from {date} changes these settings:\n\n{list}\n\nThe app lock and privacy settings stay as they are.", &[("date", &when), ("list", &names.join("\n"))]);
            let w2 = w.clone();
            confirm(w.widget(), t("Import settings?"), &body, t("Import"), false, move || {
                let ok = settings::change(|s| *s = backup::applied(s, &b.settings)).1;
                events::emit(Event::Settings);
                if ok {
                    w2.toast(t("Settings imported"));
                }
            });
        }
    }
}

fn privacy_group(win: &Window, col: &gtk::Box, s: &settings::Settings) {
    let g = group(Some(t("Privacy and security")), Some(t("CameraCtrl works fully offline: it never goes online, has no analytics and can't see your location. Photos and videos go straight to your library on this phone.")));
    let w = win.clone();
    g.add(&switch_row(t("App lock"), Some(t("Ask for an app PIN (and optionally your fingerprint) when opening CameraCtrl.")), Some("system-lock-screen-symbolic"), lock::enabled(), move |on| {
        if on {
            crate::ui::lock::enable(&w);
        } else {
            crate::ui::lock::disable(&w);
        }
    }));
    if lock::enabled() {
        let w = win.clone();
        g.add(&nav_row(t("Change app PIN"), Some(&f("At least {n} digits, separate from your phone's PIN", &[("n", &lock::PIN_MIN)])), Some("dialog-password-symbolic"), move || crate::ui::lock::change(&w)));
        let fp_on = lock::fingerprint_enabled();
        let fp = switch_row(t("Unlock with fingerprint"), Some(t("Your fingerprint, checked by the phone itself. The PIN is still needed after a restart and every 72 hours.")), Some("auth-fingerprint-symbolic"), fp_on, {
            let w = win.clone();
            move |on| {
                if !on {
                    rt::spawn_local(async { rt::run(lock::disable_fingerprint()).await });
                    return;
                }
                // (Left without the PIN: this page is built again, with the row off.)
                let (w2, at) = (w.clone(), lock::locks());
                crate::ui::lock::before_fingerprint(&w, Rc::new(move || {
                    if lock::locks() != at {
                        return;
                    }
                    // Confirm your fingerprint once before it can unlock.
                    let w = w2.clone();
                    w.toast(t("Touch the fingerprint sensor"));
                    rt::spawn_local(async move {
                        let ok = lock::verify_fingerprint_since(at).await && rt::run(lock::enable_fingerprint()).await;
                        if lock::locks() != at {
                            return;
                        }
                        if !ok {
                            w.toast(t("Couldn't set up fingerprint unlock"));
                        }
                        events::emit(Event::Settings);
                    });
                }));
            }
        });
        if !fp_on {
            let fp2 = fp.clone();
            fp.set_sensitive(false);
            rt::spawn_local(async move {
                let have = lock::fingerprint_available().await;
                fp2.set_sensitive(have);
                if !have {
                    fp2.set_subtitle(t("Set up a fingerprint on this phone first"));
                }
            });
        }
        g.add(&fp);
        g.add(&choice(win, t("Lock again"), "cameractrl-timer-symbolic", LOCK_TIMEOUTS.iter().map(|s| (*s, lock_timeout_label(*s).to_string())).collect(), s.lock_timeout, |v| set(|s| s.lock_timeout = v)));
    }
    col.append(&g);
}
