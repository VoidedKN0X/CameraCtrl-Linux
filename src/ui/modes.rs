// SPDX-License-Identifier: GPL-3.0-only
//! Camera modes (ModesScreen.kt): everything libcamera reports for each lens, read at start;
//! nothing here is specific to one phone model.

use adw::prelude::*;

use crate::camera::{Lens, closeup, mp};
use crate::i18n::{f, t};
use crate::ui::widgets::*;
use crate::ui::window::Window;

fn size(s: (u32, u32)) -> String {
    format!("{} × {}", s.0, s.1)
}

fn cfa_name(c: i32) -> String {
    match c {
        0 => "RGGB".into(),
        1 => "GRBG".into(),
        2 => "GBRG".into(),
        3 => "BGGR".into(),
        4 => "RGB".into(),
        5 => "Mono".into(),
        _ => format!("CFA {c}"),
    }
}

fn shutter(us: i64) -> String {
    if us >= 300_000 { format!("{}s", crate::i18n::one_decimal(us as f64 / 1e6)) } else { format!("1/{}", (1e6 / us.max(1) as f64).round() as i64) }
}

fn video_tiers(l: &Lens) -> String {
    let sizes = l.video_sizes();
    [(7680, "8K"), (3840, "4K"), (1920, "1080p"), (1280, "720p")].iter().filter(|(w, _)| sizes.iter().any(|s| s.0 >= *w)).take(2).map(|x| x.1).collect::<Vec<_>>().join(", ")
}

fn info_row(title: &str, value: &str, icon: &str) -> adw::ActionRow {
    let r = row(title, Some(value), Some(icon));
    r.set_subtitle_selectable(true);
    r
}

fn closeup_status(l: &Lens, side: &[Lens]) -> String {
    let fl = |x: &Lens| closeup::FocusLens { key: x.label(), min_focus: x.min_focus(), calibrated: false, equiv_mm: 0 };
    let mut lines = vec![];
    lines.push(if !l.has_af { t("Not used: fixed focus") } else { t("Not compared: focus not in real units and no focal length reported") }.to_string());
    if l.has_af {
        let others: Vec<closeup::FocusLens> = side.iter().filter(|x| x.id != l.id).map(fl).collect();
        lines.push(match closeup::closer_lens(&fl(l), &others) {
            Some(target) => f("From this lens: switches to lens {lens}", &[("lens", &target.key)]),
            None => t("From this lens: no lens to switch to").to_string(),
        });
    }
    lines.join("\n")
}

fn lens_group(l: &Lens, all: &[Lens]) -> adw::PreferencesGroup {
    let side = match l.location {
        0 => t("Front"),
        2 => t("External"),
        _ => t("Back"),
    };
    let g = group(Some(&format!("{side} · {}", f("camera {id}", &[("id", &l.label())]))), None);
    g.add(&info_row(t("Lens"), &l.model, "camera-photo-symbolic"));
    let mut sensor = vec![];
    if l.pixel_array.0 > 0 {
        sensor.push(format!("{} ({})", size(l.pixel_array), mp(l.pixel_array.0, l.pixel_array.1)));
    }
    if l.unit_cell_nm.0 > 0 {
        let w = l.pixel_array.0 as f64 * l.unit_cell_nm.0 as f64 / 1e6;
        let h = l.pixel_array.1 as f64 * l.unit_cell_nm.1 as f64 / 1e6;
        sensor.push(format!("{} × {} mm", crate::i18n::one_decimal(w), crate::i18n::one_decimal(h)));
    }
    if l.cfa >= 0 {
        sensor.push(cfa_name(l.cfa));
    }
    g.add(&info_row(t("Sensor"), &if sensor.is_empty() { "–".into() } else { sensor.join(" · ") }, "cameractrl-sensor-symbolic"));
    let raw = if l.raws.is_empty() {
        t("Not offered").to_string()
    } else {
        l.raws
            .iter()
            .map(|r| {
                let name = match r.profile {
                    crate::camera::RawProfile::Raw16 => t("RAW16 → DNG"),
                    crate::camera::RawProfile::Raw12 => t("RAW12 → DNG"),
                    crate::camera::RawProfile::Raw10 => t("RAW10 → DNG"),
                };
                format!("{name} · {} ({}) · {}", size(r.size), mp(r.size.0, r.size.1), r.name)
            })
            .collect::<Vec<_>>()
            .join("\n")
    };
    g.add(&info_row(t("RAW"), &raw, "cameractrl-raw-symbolic"));
    g.add(&info_row(t("Maximum resolution mode"), t("Not offered"), "cameractrl-photo-size-symbolic"));
    g.add(&info_row(t("JPEG"), &if l.still.0 > 0 { format!("{} ({})", size(l.still), mp(l.still.0, l.still.1)) } else { t("Not offered").to_string() }, "image-x-generic-symbolic"));
    let mut video = vec![];
    let tiers = video_tiers(l);
    if !tiers.is_empty() {
        video.push(tiers);
        video.push(format!("{} fps", l.video_rates().iter().map(|r| r.to_string()).collect::<Vec<_>>().join("/")));
    }
    g.add(&info_row(t("Video"), &if video.is_empty() { t("Not offered").to_string() } else { video.join(" · ") }, "camera-video-symbolic"));
    let manual = if !l.manual {
        t("Not offered").to_string()
    } else {
        let mut v = vec![];
        if let Some((a, b)) = l.iso {
            v.push(format!("ISO {a}–{b}"));
        }
        if let Some((a, b)) = l.exposure_us {
            v.push(format!("{} – {}", shutter(a), shutter(b)));
        }
        if l.has_af {
            v.push(f("closest focus {focus}", &[("focus", &format!("{:.0}", l.lens_max))]));
            v.push(t("focus distances not in real units").to_string());
        } else {
            v.push(t("Fixed focus").to_string());
        }
        v.join(" · ")
    };
    g.add(&info_row(t("Manual control"), &manual, "cameractrl-tune-symbolic"));
    g.add(&info_row(t("Photo extras"), &if l.flash() { t("Flash").to_string() } else { t("Not offered").to_string() }, "cameractrl-flash-on-symbolic"));
    let side_lenses: Vec<Lens> = all.iter().filter(|x| x.location == l.location).cloned().collect();
    g.add(&info_row(t("Close-up switching"), &closeup_status(l, &side_lenses), "cameractrl-macro-symbolic"));
    let pipe = if l.pipeline == "simple" { format!("{} ({})", l.pipeline, t("software ISP")) } else { l.pipeline.clone() };
    g.add(&info_row(t("Camera pipeline"), &if pipe.is_empty() { "–".into() } else { pipe }, "camera-web-symbolic"));
    g
}

pub fn page(_win: &Window) -> adw::NavigationPage {
    let col = column();
    col.append(&label(t("What this phone's cameras report to apps through libcamera, lens by lens. CameraCtrl reads it at start and offers every mode listed here; nothing is specific to one phone model."), &["dim-label"]));
    let all = crate::camera::lenses();
    for l in &all {
        col.append(&lens_group(l, &all));
    }
    if all.is_empty() {
        col.append(&message_view("camera-photo-symbolic", t("This phone has no camera CameraCtrl can use"), None, None));
    }
    crate::ui::settings::sub_page(t("Camera modes"), "modes", &scrolled(&col))
}
