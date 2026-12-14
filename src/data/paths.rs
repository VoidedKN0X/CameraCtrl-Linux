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
