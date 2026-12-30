// SPDX-License-Identifier: GPL-3.0-only
//! A scanned code (ScanResultSheet): its content (selectable), Copy and Share. A link is shown in
//! full and opens only when Open is tapped. A Wi-Fi code can be added to the phone's networks
//! (NetworkManager, which asks for permission itself where it needs to), or its password copied.

use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::i18n::t;
use crate::scan::{Content, Scanned, Security};
use crate::ui::widgets::*;
use crate::ui::window::Window;

fn security_label(s: Security) -> &'static str {
    match s {
        Security::Open => t("None (open network)"),
        Security::Wep => t("WEP"),
        Security::Wpa => t("WPA/WPA2"),
        Security::Sae => t("WPA3"),
        Security::Unknown => t("Unknown"),
    }
}

fn field(label: &str, value: &str) -> gtk::Box {
    let b = vbox(2);
    b.set_margin_top(4);
    b.set_margin_bottom(4);
    b.append(&gtk::Label::builder().label(label).xalign(0.0).css_classes(["dim-label", "caption"]).build());
    b.append(&gtk::Label::builder().label(value).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).css_classes(["mono"]).build());
    b
}

fn copy(text: &str) {
    if let Some(d) = gtk::gdk::Display::default() {
        d.clipboard().set_text(text);
    }
}

/// "Share": the text opens in an app you pick (there's no share sheet on Phosh; any app that
/// takes text files will do).
fn share(win: &Window, text: &str) {
    let dir = glib::user_runtime_dir().join("cameractrl-share");
    let _ = std::fs::remove_dir_all(&dir);
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    let p = dir.join("code.txt");
    if std::fs::write(&p, text).is_err() {
        return;
    }
    crate::data::lock::expect_return();
    let l = gtk::FileLauncher::new(Some(&gio::File::for_path(&p)));
    l.set_always_ask(true);
    let w = win.clone();
    l.launch(Some(win.widget()), gio::Cancellable::NONE, move |r| {
        if let Err(e) = r {
            if !e.matches(gtk::DialogError::Dismissed) && !e.matches(gtk::DialogError::Cancelled) {
                w.toast(e.message());
            }
        }
    });
}

/// The NetworkManager settings for a Wi-Fi code; None for kinds that can't be added (WEP, unknown).
pub fn nm_settings(ssid: &str, password: Option<&str>, security: Security, hidden: bool) -> Option<glib::Variant> {
    let mut conn: HashMap<String, glib::Variant> = HashMap::new();
    let mut uuid = [0u8; 16];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut uuid);
    uuid[6] = (uuid[6] & 0x0F) | 0x40;
    uuid[8] = (uuid[8] & 0x3F) | 0x80;
    let h: String = uuid.iter().map(|b| format!("{b:02x}")).collect();
    let uuid = format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]);
    conn.insert("id".into(), ssid.to_variant());
    conn.insert("uuid".into(), uuid.to_variant());
    conn.insert("type".into(), "802-11-wireless".to_variant());
    let mut wifi: HashMap<String, glib::Variant> = HashMap::new();
    wifi.insert("ssid".into(), glib::Variant::array_from_fixed_array(ssid.as_bytes()));
    wifi.insert("mode".into(), "infrastructure".to_variant());
    if hidden {
        wifi.insert("hidden".into(), true.to_variant());
    }
    let mut all: HashMap<String, HashMap<String, glib::Variant>> = HashMap::new();
    match security {
        Security::Open => {}
        Security::Wpa | Security::Sae => {
            let mut sec: HashMap<String, glib::Variant> = HashMap::new();
            sec.insert("key-mgmt".into(), (if security == Security::Sae { "sae" } else { "wpa-psk" }).to_variant());
            sec.insert("psk".into(), password?.to_variant());
            wifi.insert("security".into(), "802-11-wireless-security".to_variant());
            all.insert("802-11-wireless-security".into(), sec);
        }
        _ => return None,
    }
    all.insert("connection".into(), conn);
    all.insert("802-11-wireless".into(), wifi);
    Some(all.to_variant())
}

pub fn add_network(win: &Window, v: glib::Variant) {
    let w = win.clone();
    gio::bus_get(gio::BusType::System, gio::Cancellable::NONE, move |bus| {
        let Ok(bus) = bus else {
            w.toast(t("Couldn't add the network"));
            return;
        };
        let w2 = w.clone();
        bus.call(
            Some("org.freedesktop.NetworkManager"),
            "/org/freedesktop/NetworkManager/Settings",
            "org.freedesktop.NetworkManager.Settings",
            "AddConnection",
            Some(&glib::Variant::tuple_from_iter([v])),
            Some(glib::VariantTy::new("(o)").unwrap()),
            gio::DBusCallFlags::ALLOW_INTERACTIVE_AUTHORIZATION,
            30_000,
            gio::Cancellable::NONE,
            move |r| match r {
                Ok(_) => w2.toast(t("Network added")),
                Err(e) => {
                    eprintln!("wifi: {e}");
                    w2.toast(t("Couldn't add the network"));
                }
            },
        );
    });
}

pub fn show(win: &Window, found: &Scanned, on_dismiss: Rc<dyn Fn()>) {
    let content = found.content.clone();
    let d = adw::Dialog::builder().content_width(crate::ui::widgets::sheet_width(win.widget())).title(t("Scan")).build();
    let col = vbox(6);
    col.set_margin_start(20);
    col.set_margin_end(20);
    col.set_margin_bottom(24);
    let title = match &content {
        Content::Link { .. } => t("Link"),
        Content::Wifi { .. } => t("Wi-Fi network"),
        Content::Text { .. } => t("Text"),
    };
    col.append(&ctrl_label(&format!("{title} · {}", found.format.replace('_', " "))));
    match &content {
        Content::Link { url, .. } => {
            let l = gtk::Label::builder().label(url).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::Char).selectable(true).css_classes(["mono"]).build();
            col.append(&gtk::ScrolledWindow::builder().child(&l).propagate_natural_height(true).max_content_height(220).hscrollbar_policy(gtk::PolicyType::Never).build());
            col.append(&label(t("Opens in your browser only when you tap Open. Check the full address above first."), &["dim-label", "caption"]));
            let w = win.clone();
            let u = url.clone();
            let open = wide_button("adw-external-link-symbolic", t("Open link"), true, move || open_uri(w.widget(), &u));
            open.set_margin_top(14);
            col.append(&open);
        }
        Content::Wifi { ssid, password, security, hidden, .. } => {
            col.append(&field(t("Network"), ssid));
            col.append(&field(t("Security"), security_label(*security)));
            if let Some(p) = password {
                col.append(&field(t("Password"), p));
            }
            if *hidden {
                col.append(&label(t("Hidden network"), &["dim-label", "caption"]));
            }
            match nm_settings(ssid, password.as_deref(), *security, *hidden) {
                Some(v) => {
                    let w = win.clone();
                    let add = wide_button("network-wireless-symbolic", t("Add this network"), true, move || add_network(&w, v.clone()));
                    add.set_margin_top(14);
                    col.append(&add);
                    col.append(&label(t("Adds the network to the phone's Wi-Fi networks (NetworkManager); the phone may ask for your password first. It connects when the network is in range."), &["dim-label", "caption"]));
                }
                None => col.append(&label(t("This kind of network can't be added from an app. Copy the password and add the network in Settings."), &["dim-label", "caption"])),
            }
            if let Some(p) = password.clone() {
                let w = win.clone();
                let b = wide_button("dialog-password-symbolic", t("Copy password"), false, move || {
                    copy(&p);
                    w.toast(t("Copied"));
                });
                b.set_margin_top(10);
                col.append(&b);
            }
        }
        Content::Text { raw } => {
            let l = gtk::Label::builder().label(raw).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).css_classes(["mono"]).build();
            col.append(&gtk::ScrolledWindow::builder().child(&l).propagate_natural_height(true).max_content_height(260).hscrollbar_policy(gtk::PolicyType::Never).build());
        }
    }
    let row = gtk::Box::builder().spacing(10).homogeneous(true).margin_top(10).build();
    let raw = content.raw().to_string();
    let w = win.clone();
    let r2 = raw.clone();
    row.append(&wide_button("edit-copy-symbolic", t("Copy"), false, move || {
        copy(&r2);
        w.toast(t("Copied"));
    }));
    let w = win.clone();
    row.append(&wide_button("folder-publicshare-symbolic", t("Share"), false, move || share(&w, &raw)));
    col.append(&row);
    let d2 = d.clone();
    let again = wide_button("view-refresh-symbolic", t("Scan again"), false, move || {
        d2.close();
    });
    again.set_margin_top(10);
    col.append(&again);
    d.connect_closed(move |_| on_dismiss());
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    tv.set_content(Some(&gtk::ScrolledWindow::builder().child(&col).propagate_natural_height(true).hscrollbar_policy(gtk::PolicyType::Never).build()));
    d.set_child(Some(&tv));
    d.present(Some(win.widget()));
}
