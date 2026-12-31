// SPDX-License-Identifier: GPL-3.0-only
pub mod beside;
pub mod calm;
pub mod camera;
pub mod interval_run;
pub mod cover;
pub mod fit;
// (Only a still picture is taken from a film here: no jumps.)
#[allow(dead_code)]
pub mod hwseek;
pub mod room;
pub mod lock;
pub mod unreadable;
pub mod modes;
pub mod scan_sheet;
pub mod settings;
pub mod viewfinder;
pub mod touchtext;
pub mod widgets;
pub mod window;
pub mod you;
pub mod release;
#[cfg(feature = "testhooks")]
pub mod soak;
