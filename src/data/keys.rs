// SPDX-License-Identifier: GPL-3.0-only
//! The keyring (gnome-keyring through org.freedesktop.secrets), the Linux stand-in for the
//! Android Keystore: the app lock keeps its keys there (see lock.rs). Test runs (CAMERACTRL_TEST)
//! use their own app id and item names, so they never see or touch the real items.

/// The item name for [k]: its own name in test runs.
pub fn kind(k: &str) -> String {
    if crate::app::test_mode() { format!("{k}-test") } else { k.to_string() }
}
