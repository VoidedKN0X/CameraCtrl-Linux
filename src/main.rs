// SPDX-License-Identifier: GPL-3.0-only
//! CameraCtrl for Linux phones: a private, offline camera that saves the sensor's own RAW data,
//! on GTK4/libadwaita with libcamera. It never goes online.

mod app;
mod camera;
mod data;
mod events;
mod feedback;
mod haptic;
mod i18n;
// (Shared: each app uses the part it needs.)
#[allow(dead_code)]
mod intact;
mod interval;
mod rt;
mod saved;
mod scan;
mod theme;
mod ui;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib};

use crate::camera::controller::Mode;
use crate::ui::window::{Launch, Window};

pub const APP_ID: &str = "com.vknxworks.CameraCtrl";

const HELP: &str = "Usage: cameractrl [--photo | --night | --video | --interval | --scan] [--take-photo FILE]

  --photo, --night, --video, --interval, --scan
                     open the camera in that mode
  --take-photo FILE  one photo for another app or a script: you check it (Use photo or Retake)
                     and it is written to FILE, not saved in your library; the file's path is
                     printed (exit status 1 when cancelled)
";

/// Test builds only: `--probe` lists the cameras and checks that each one delivers frames
/// (nothing is saved or shown), then exits.
#[cfg(feature = "testhooks")]
fn probe() -> glib::ExitCode {
    let _ = gst::init();
    let lenses = camera::lenses();
    if lenses.is_empty() {
        println!("no cameras");
        return glib::ExitCode::FAILURE;
    }
    for l in &lenses {
        println!("lens {} ({}): {} · still {}×{} · RAW {:?} · AF {} · manual {} · ISO {:?} · exposure {:?} µs", l.label(), l.id, l.model, l.still.0, l.still.1, l.raws.iter().map(|r| &r.name).collect::<Vec<_>>(), l.has_af, l.manual, l.iso, l.exposure_us);
        let n = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
        let n2 = n.clone();
        let (w, h) = l.preview_size(l.sensor_aspect());
        // Frames are only counted.
        match camera::ffi::Session::open(&l.id, w, h, false, &Default::default(), Box::new(move |_| {
            n2.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        })) {
            Ok(s) => {
                std::thread::sleep(std::time::Duration::from_secs(2));
                println!("  {} frames in 2 s at {w}×{h} · mounted {}° · frame orientation {} (EXIF)", n.load(std::sync::atomic::Ordering::Relaxed), l.rotation, s.orientation);
            }
            Err(e) => println!("  couldn't open: {e}"),
        }
    }
    let rot = camera::sensors::device_rotation();
    println!("phone turned {rot:?}° (None = lying flat), gravity {:?}", camera::sensors::gravity());
    glib::ExitCode::SUCCESS
}


/// Test runs only (the `testhooks` feature, and unit tests): an environment hook. Release builds
/// never read these (and don't contain their names).
#[allow(dead_code)]
pub fn test_env(name: &str) -> Result<String, std::env::VarError> {
    if cfg!(any(test, feature = "testhooks")) { std::env::var(name) } else { Err(std::env::VarError::NotPresent) }
}

/// [test_env] for `var_os`.
#[allow(dead_code)]
pub fn test_env_os(name: &str) -> Option<std::ffi::OsString> {
    if cfg!(any(test, feature = "testhooks")) { std::env::var_os(name) } else { None }
}

/// SIGTERM (logout, `kill`) quits like Quit, so shutdown runs (notifications withdrawn, files
/// closed). The handler only writes to a pipe; a thread waiting on it asks the main loop to quit,
/// so nothing polls.
fn quit_on_term() {
    use std::sync::atomic::{AtomicI32, Ordering};
    static FD: AtomicI32 = AtomicI32::new(-1);
    extern "C" fn on_term(_: libc::c_int) {
        let fd = FD.load(Ordering::Relaxed);
        if fd >= 0 {
            // write() is async-signal-safe.
            unsafe { libc::write(fd, b"q".as_ptr().cast(), 1) };
        }
    }
    let mut p = [0; 2];
    if unsafe { libc::pipe2(p.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return;
    }
    FD.store(p[1], Ordering::Relaxed);
    unsafe { libc::signal(libc::SIGTERM, on_term as *const () as libc::sighandler_t) };
    let rd = p[0];
    let _ = std::thread::Builder::new().name("term".into()).spawn(move || {
        let mut b = [0u8; 1];
        loop {
            let n = unsafe { libc::read(rd, b.as_mut_ptr().cast(), 1) };
            if n == 1 {
                break;
            }
            if n < 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        glib::MainContext::default().invoke(|| {
            if let Some(a) = crate::app::get() {
                a.quit();
            }
        });
    });
}

fn main() -> glib::ExitCode {
    // The main thread owns the main context from here on: a thread that is ready before run() starts would take it otherwise, and the app
    // wouldn't open.
    let context = gtk::glib::MainContext::default();
    let _main = context.acquire();
    // Test runs get folders of their own before anything reads XDG.
    data::paths::init_test_dirs();
    let args: Vec<String> = std::env::args().collect();
    #[cfg(feature = "testhooks")]
    if args.iter().any(|a| a == "--probe") {
        return probe();
    }
    data::guard::harden_process();
    let _ = rt::rt();
    // How the lock's file is, before anything is written.
    data::lock::init();
    // The app lock's state in the keyring and in the app's files are brought in line, off the start
    // path (it asks the keyring). A lock that was taken off by deleting a file comes back on.
    std::thread::spawn(|| {
        let turned_on = data::lock::reconcile();
        gtk::glib::MainContext::default().invoke(move || ui::lock::settled(turned_on));
    });
    let _ = gst::init();
    gio::resources_register_include!("cameractrl.gresource").expect("bundled resources");
    let app = adw::Application::builder().application_id(app::app_id()).flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE).build();
    app.connect_startup(|app| {
        // The phone locks its screen or goes to sleep: CameraCtrl locks with it.
        data::guard::on_screen_lock(|| {
            if data::lock::enabled() {
                match ui::window::Window::current() {
                    Some(w) => w.show_lock(),
                    None => data::lock::lock(),
                }
            }
        });
        app::set(app);
        #[cfg(feature = "testhooks")]
        ui::soak::font("CAMERACTRL_TEST_FONT");
        events::init();
        std::thread::spawn(data::paths::remove_unfinished_films);
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::IconTheme::for_display(&display).add_resource_path("/com/vknxworks/CameraCtrl/icons");
        }
        let s = data::settings::load();
        theme::init("/com/vknxworks/CameraCtrl", &s.theme, s.wallpaper_colour, s.reduce_transparency);
        let quit = gio::SimpleAction::new("quit", None);
        quit.connect_activate(|_, _| {
            if let Some(a) = app::get() {
                a.quit();
            }
        });
        app.add_action(&quit);
        app.set_accels_for_action("app.quit", &["<Ctrl>q"]);
        let stop = gio::SimpleAction::new("interval-stop", None);
        stop.connect_activate(|_, _| interval::stop());
        app.add_action(&stop);
        let act = gio::SimpleAction::new("activate", None);
        act.connect_activate(|_, _| {
            if let Some(a) = app::get() {
                activate(&a, None, None);
            }
        });
        app.add_action(&act);
    });
    // Ended from outside (a shutdown, a kill): quit cleanly, so the camera, the torch and the
    // interval notification don't outlive CameraCtrl (without polling for it).
    quit_on_term();
    app.connect_shutdown(|a| {
        a.withdraw_notification("interval");
        camera::controller::finish_films();
        interval::finish_film();
        camera::controller::close_all();
        camera::recorder::wait_for_all();
        camera::sensors::set_torch(false);
        data::paths::cleanup_test_dirs();
    });
    app.connect_command_line(|app, cl| {
        let args: Vec<String> = cl.arguments().iter().skip(1).map(|a| a.to_string_lossy().to_string()).collect();
        let mut mode = None;
        let mut take: Option<PathBuf> = None;
        let mut i = 0;
        while i < args.len() {
            match args[i].as_str() {
                "--photo" => mode = Some(Mode::Photo),
                "--night" => mode = Some(Mode::Night),
                "--video" => mode = Some(Mode::Video),
                "--interval" => mode = Some(Mode::Interval),
                "--scan" => mode = Some(Mode::Scan),
                "--take-photo" => {
                    let Some(f) = args.get(i + 1) else {
                        cl.printerr_literal("--take-photo needs a file\n");
                        return glib::ExitCode::FAILURE;
                    };
                    let Some(p) = cl.create_file_for_arg(f).path() else { return glib::ExitCode::FAILURE };
                    // Never into CameraCtrl's own library: another app can't make it overwrite a photo you took.
                    let inside = |d: PathBuf| p.parent().and_then(|x| x.canonicalize().ok()).zip(d.canonicalize().ok()).map(|(a, b)| a.starts_with(b)).unwrap_or(false);
                    if inside(data::paths::photos_dir()) || inside(data::paths::videos_dir()) || p.is_dir() {
                        cl.printerr_literal("refused: not into CameraCtrl's own folders\n");
                        return glib::ExitCode::FAILURE;
                    }
                    take = Some(p);
                    i += 1;
                }
                "--help" | "-h" => {
                    cl.print_literal(HELP);
                    return glib::ExitCode::SUCCESS;
                }
                _ => {}
            }
            i += 1;
        }
        if let Some(p) = take {
            if Window::current().is_some() {
                cl.printerr_literal("CameraCtrl is open; close it first\n");
                return glib::ExitCode::FAILURE;
            }
            let held = Rc::new(RefCell::new(Some(cl.clone())));
            let done: Rc<dyn Fn(Option<PathBuf>)> = Rc::new(move |r| {
                let Some(cl) = held.borrow_mut().take() else { return };
                match r {
                    Some(p) => {
                        cl.print_literal(&format!("{}\n", p.display()));
                        cl.set_exit_code(glib::ExitCode::SUCCESS);
                    }
                    None => cl.set_exit_code(glib::ExitCode::FAILURE),
                }
                cl.done();
            });
            activate(app, None, Some(Launch::Photo(p, done)));
            return glib::ExitCode::SUCCESS;
        }
        activate(app, mode, None);
        glib::ExitCode::SUCCESS
    });
    app.run_with_args(&args)
}

fn activate(app: &adw::Application, mode: Option<Mode>, launch: Option<Launch>) {
    if let Some(w) = Window::current() {
        // Locked before it's on the screen again, not once it is.
        if data::lock::needs_unlock() {
            w.show_lock();
        }
        w.present();
        if let Some(m) = mode {
            w.open_mode(m);
        }
        return;
    }
    let launch = launch.unwrap_or(Launch::Normal(mode.unwrap_or(Mode::Photo)));
    let w = Window::new(app, launch);
    w.start();
    w.present();
    if let Ok(p) = crate::test_env("CAMERACTRL_PAGE") {
        unsafe { std::env::remove_var("CAMERACTRL_PAGE") };
        let w2 = w.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(600), move || ui::you::open_named(&w2, &p));
    }
    // CAMERACTRL_TEST_SOAK=<secs> (test builds): every few seconds the next mode or screen, round and
    // round, for long runs (soak.rs).
    #[cfg(feature = "testhooks")]
    {
        let steps = ["photo", "you", "night", "settings", "video", "modes", "interval", "scan"]
            .into_iter()
            .map(|t| {
                let w2 = w.clone();
                let f: std::rc::Rc<dyn Fn()> = std::rc::Rc::new(move || match t {
                    "photo" => w2.open_mode(Mode::Photo),
                    "night" => w2.open_mode(Mode::Night),
                    "video" => w2.open_mode(Mode::Video),
                    "interval" => w2.open_mode(Mode::Interval),
                    "scan" => w2.open_mode(Mode::Scan),
                    _ => ui::you::open_named(&w2, t),
                });
                (t, f)
            })
            .collect();
        ui::soak::start(w.widget(), "CAMERACTRL_TEST_SOAK", "CAMERACTRL_TEST_FONT", steps);
    }
    if let Ok(a) = crate::test_env("CAMERACTRL_ACTIONS") {
        // Once per run of the app.
        unsafe { std::env::remove_var("CAMERACTRL_ACTIONS") };
        if let Some(c) = w.camera() {
            c.test_actions(&a);
        }
    }
}
