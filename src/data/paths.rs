// SPDX-License-Identifier: GPL-3.0-only
//! Where CameraCtrl keeps things. Settings live in ~/.config/cameractrl and the app lock's state
//! in ~/.local/share/cameractrl; photos go to Pictures/CameraCtrl and videos to Videos/CameraCtrl
//! (XDG), where galleries such as GalleryCtrl find them.
//!
//! CAMERACTRL_TEST=1 runs on a folder of its own (CAMERACTRL_TEST_DIR, or a temporary one that
//! is removed at exit), so a test never touches real settings, photos or videos.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

fn ensure(p: PathBuf) -> PathBuf {
    let _ = std::fs::create_dir_all(&p);
    p
}

fn private(p: PathBuf) -> PathBuf {
    let p = ensure(p);
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700));
    p
}

static TEST_ROOT: OnceLock<Option<(PathBuf, bool)>> = OnceLock::new();

/// The test folder (and whether CameraCtrl made it and removes it at exit). Call first thing:
/// it points XDG_CONFIG_HOME, XDG_DATA_HOME and XDG_CACHE_HOME into it before GTK reads them.
pub fn init_test_dirs() -> Option<PathBuf> {
    TEST_ROOT
        .get_or_init(|| {
            if !crate::app::test_mode() {
                return None;
            }
            let (root, made) = match crate::test_env("CAMERACTRL_TEST_DIR") {
                Ok(d) if !d.is_empty() => (PathBuf::from(d), false),
                _ => {
                    let base = std::env::var("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|_| std::env::temp_dir());
                    (base.join(format!("cameractrl-test-{}", std::process::id())), true)
                }
            };
            let _ = std::fs::create_dir_all(&root);
            unsafe {
                std::env::set_var("XDG_CONFIG_HOME", root.join("config"));
                std::env::set_var("XDG_DATA_HOME", root.join("data"));
                std::env::set_var("XDG_CACHE_HOME", root.join("cache"));
            }
            Some((root, made))
        })
        .as_ref()
        .map(|(p, _)| p.clone())
}

/// Removes the test folder CameraCtrl made itself.
pub fn cleanup_test_dirs() {
    if let Some(Some((root, true))) = TEST_ROOT.get() {
        let _ = std::fs::remove_dir_all(root);
    }
}

pub fn files_dir() -> PathBuf {
    private(gtk::glib::user_data_dir().join("cameractrl"))
}

pub fn config_dir() -> PathBuf {
    private(gtk::glib::user_config_dir().join("cameractrl"))
}

fn special(dir: gtk::glib::UserDirectory, fallback: &str) -> PathBuf {
    if let Some(root) = init_test_dirs() {
        return root.join(fallback);
    }
    gtk::glib::user_special_dir(dir).unwrap_or_else(|| gtk::glib::home_dir().join(fallback))
}

/// Pictures/CameraCtrl (DCIM/CameraCtrl on Android).
pub fn photos_dir() -> PathBuf {
    ensure(special(gtk::glib::UserDirectory::Pictures, "Pictures").join("CameraCtrl"))
}

/// Videos/CameraCtrl (Movies/CameraCtrl on Android).
pub fn videos_dir() -> PathBuf {
    ensure(special(gtk::glib::UserDirectory::Videos, "Videos").join("CameraCtrl"))
}

/// Takes away the hidden file of a timelapse that CameraCtrl couldn't complete (the phone went off meanwhile): without its
/// end nothing plays it. Only files with exactly that kind of name that nothing has written to for a day.
pub fn remove_unfinished_films() {
    remove_unfinished_in(&special(gtk::glib::UserDirectory::Videos, "Videos").join("CameraCtrl"), std::time::Duration::from_secs(86_400));
}

fn remove_unfinished_in(dir: &Path, age: std::time::Duration) {
    let Ok(files) = std::fs::read_dir(dir) else { return };
    for f in files.flatten() {
        let old = f.metadata().ok().filter(|m| m.is_file()).and_then(|m| m.modified().ok()).and_then(|m| m.elapsed().ok()).is_some_and(|e| e >= age);
        if old && f.file_name().to_str().is_some_and(unfinished_film) {
            let _ = std::fs::remove_file(f.path());
        }
    }
}

/// ".CTRL_20270101_120000_TIMELAPSE.mp4.part", as interval.rs names it.
fn unfinished_film(name: &str) -> bool {
    let Some(mid) = name.strip_prefix(".CTRL_").and_then(|n| n.strip_suffix("_TIMELAPSE.mp4.part")) else { return false };
    let digits = |s: &str, n: usize| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    mid.split_once('_').is_some_and(|(day, time)| digits(day, 8) && digits(time, 6))
}

/// Writes through a temporary file, a sync and a rename, so a crash never leaves half a file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let tmp = path.with_file_name(format!(".{}.tmp", path.file_name().and_then(|n| n.to_str()).unwrap_or("file")));
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
    }
    std::fs::rename(&tmp, path)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// "CTRL_yyyyMMdd_HHmmss_SSS" (newName in CameraController.kt), or without milliseconds.
pub fn new_name(millis: bool) -> String {
    let now = gtk::glib::DateTime::now_local().ok();
    let base = now.as_ref().and_then(|d| d.format("%Y%m%d_%H%M%S").ok()).map(|s| s.to_string()).unwrap_or_else(|| now_ms().to_string());
    if millis {
        let ms = now.map(|d| d.microsecond() / 1000).unwrap_or(0);
        format!("CTRL_{base}_{ms:03}")
    } else {
        format!("CTRL_{base}")
    }
}

/// [dir]/[name][ext], with a number added when it's taken.
pub fn unique(dir: &Path, name: &str, ext: &str) -> PathBuf {
    let p = dir.join(format!("{name}{ext}"));
    if !p.exists() {
        return p;
    }
    (2..).map(|n| dir.join(format!("{name}_{n}{ext}"))).find(|p| !p.exists()).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_old_unfinished_timelapses_go() {
        let d = std::env::temp_dir().join(format!("cameractrl-part-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let part = ".CTRL_20270101_120000_TIMELAPSE.mp4.part";
        let others = ["CTRL_20270101_120000_TIMELAPSE.mp4", "CTRL_20270101_120000_TIMELAPSE.mp4.part", ".CTRL_2027_12_TIMELAPSE.mp4.part", ".CTRL_20270101_120000.mp4.part", ".CTRL_20270101_12000x_TIMELAPSE.mp4.part"];
        for n in others.iter().chain([&part]) {
            std::fs::write(d.join(n), b"x").unwrap();
        }
        remove_unfinished_in(&d, std::time::Duration::from_secs(3600));
        assert!(d.join(part).exists(), "a new one may still be written");
        remove_unfinished_in(&d, std::time::Duration::ZERO);
        assert!(!d.join(part).exists());
        assert!(others.iter().all(|n| d.join(n).exists()));
        let _ = std::fs::remove_dir_all(&d);
    }
}
