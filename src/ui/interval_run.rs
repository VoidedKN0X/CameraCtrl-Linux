// SPDX-License-Identifier: GPL-3.0-only
//! While an interval run goes on (IntervalRunScreen): no viewfinder (the camera belongs to the
//! run), the last shot, the progress, Stop, and a black screen on request ("Dim screen").

use std::cell::Cell;
use std::rc::Rc;

use gtk::glib;
use gtk::prelude::*;

use crate::i18n::{f, t};
use crate::ui::camera::duration_label;
use crate::ui::widgets::*;
use crate::ui::window::Window;

fn stat(label: &str) -> (gtk::Box, gtk::Label) {
    let b = vbox(2);
    b.append(&gtk::Label::builder().label(label).xalign(0.0).css_classes(["cam-dim", "caption"]).build());
    let v = gtk::Label::builder().xalign(0.0).css_classes(["cam-ink", "title-2"]).build();
    b.append(&v);
    (b, v)
}

pub fn build(_win: &Window, root: &gtk::Box) {
    clear(root);
    let Some(st) = crate::interval::state() else { return };
    let stack = gtk::Stack::new();
    stack.set_vexpand(true);
    root.append(&stack);

    let col = vbox(16);
    col.set_margin_start(20);
    col.set_margin_end(20);
    col.set_margin_top(20);
    col.set_margin_bottom(20);
    let head = ctrl_label(if st.cfg.video { t("TIMELAPSE") } else { t("INTERVAL SHOOTING") });
    head.add_css_class("accent-text");
    col.append(&head);
    let card = gtk::Overlay::new();
    card.add_css_class("cam-run-card");
    card.set_vexpand(true);
    let pic = crate::ui::viewfinder::Viewfinder::default();
    pic.set_fit(true);
    pic.set_rotation(crate::camera::exif::degrees_for(st.cfg.orientation as i32));
    pic.update_property(&[gtk::accessible::Property::Label(t("Open the last photo or video"))]);
    card.set_child(Some(&pic));
    let cap = gtk::Label::builder().label(t("No preview during the run; this is the last shot")).css_classes(["cam-tag", "cam-tag-scrim", "caption"]).valign(gtk::Align::End).halign(gtk::Align::Center).margin_bottom(8).wrap(true).build();
    card.add_overlay(&cap);
    col.append(&card);
    let stats = gtk::Box::builder().homogeneous(true).build();
    let (b1, shots) = stat(t("SHOTS"));
    let (b2, next) = stat(t("NEXT"));
    let (b3, elapsed) = stat(t("ELAPSED"));
    stats.append(&b1);
    stats.append(&b2);
    stats.append(&b3);
    col.append(&stats);
    let so_far = gtk::Label::builder().xalign(0.0).css_classes(["cam-dim"]).visible(st.cfg.video).build();
    col.append(&so_far);
    let finishing = gtk::Label::builder().label(t("Finishing the timelapse video…")).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["cam-ink"]).visible(false).build();
    col.append(&finishing);
    let buttons = gtk::Box::builder().spacing(12).homogeneous(true).build();
    let dim = gtk::Button::builder().label(t("Dim screen")).css_classes(["outline-button"]).build();
    let stop = gtk::Button::builder().css_classes(["accent-button"]).child(&adw::ButtonContent::builder().icon_name("media-playback-stop-symbolic").label(t("Stop")).build()).build();
    stop.connect_clicked(|_| crate::interval::stop());
    buttons.append(&dim);
    buttons.append(&stop);
    col.append(&buttons);
    stack.add_named(&col, Some("run"));

    // Black, so the screen draws almost nothing; one quiet line that drifts a little.
    let dark = gtk::Overlay::new();
    dark.add_css_class("cam-dark");
    let line = gtk::Label::builder().css_classes(["cam-dark-line"]).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
    dark.set_child(Some(&gtk::Box::builder().hexpand(true).vexpand(true).build()));
    dark.add_overlay(&line);
    let wake = gtk::GestureClick::new();
    let s2 = stack.clone();
    wake.connect_released(move |_, _, _, _| s2.set_visible_child_name("run"));
    dark.add_controller(wake);
    stack.add_named(&dark, Some("dark"));
    let s2 = stack.clone();
    dim.connect_clicked(move |_| s2.set_visible_child_name("dark"));

    let shown_thumb = Rc::new(Cell::new(0u32));
    let refresh = {
        let root = root.clone();
        move || -> glib::ControlFlow {
            if root.root().is_none() {
                return glib::ControlFlow::Break;
            }
            let Some(st) = crate::interval::state() else { return glib::ControlFlow::Break };
            let now = glib::monotonic_time() / 1000;
            let expected = st.cfg.plan.expected_shots();
            shots.set_label(&match expected {
                Some(e) => format!("{} / {}", st.shots, e),
                None => st.shots.to_string(),
            });
            next.set_label(&if st.finishing { "–".into() } else { duration_label((st.next_at - now).max(0) as u64 + 999) });
            elapsed.set_label(&duration_label((now - st.started).max(0) as u64));
            so_far.set_label(&f("Video so far: {time}", &[("time", &duration_label(crate::interval::video_ms(st.shots)))]));
            finishing.set_visible(st.finishing);
            buttons.set_visible(!st.finishing);
            if shown_thumb.get() != st.shots {
                shown_thumb.set(st.shots);
                if let Some(th) = &st.thumb {
                    pic.set_texture(Some(crate::ui::viewfinder::texture(th)));
                }
            }
            let drift = ((now / 60_000) % 5) as i32;
            line.set_margin_top(drift * 40);
            line.set_label(&format!("{} · {}", st.shots, t("tap to wake")));
            glib::ControlFlow::Continue
        }
    };
    refresh();
    glib::timeout_add_local(std::time::Duration::from_millis(500), refresh);
}
