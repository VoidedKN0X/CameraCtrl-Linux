// SPDX-License-Identifier: GPL-3.0-only
//! The flash LED and the accelerometer (Android's flash modes and OrientationEventListener /
//! gravity sensor), straight from sysfs: the LED's brightness (writable for the feedbackd group,
//! which the phone user is in) and the IIO accelerometer with its mount matrix.

use std::path::PathBuf;
use std::sync::OnceLock;

fn led() -> Option<PathBuf> {
    static LED: OnceLock<Option<PathBuf>> = OnceLock::new();
    LED.get_or_init(|| {
        if let Ok(p) = crate::test_env("CAMERACTRL_FLASH_LED") {
            return Some(PathBuf::from(p)).filter(|p| p.join("brightness").exists());
        }
        let dir = std::fs::read_dir("/sys/class/leds").ok()?;
        let mut names: Vec<PathBuf> = dir.flatten().map(|e| e.path()).collect();
        names.sort();
        names.into_iter().find(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            (n.contains(":flash") || n.contains(":torch")) && p.join("brightness").exists()
        })
    })
    .clone()
}

/// There is a flash LED CameraCtrl may switch (its brightness is writable).
pub fn flash_available() -> bool {
    if crate::camera::test_source() && crate::test_env_os("CAMERACTRL_FLASH_LED").is_none() {
        // The test camera has a pretend flash: the buttons show, nothing lights up.
        return true;
    }
    led().map(|p| {
        let b = p.join("brightness");
        std::fs::OpenOptions::new().write(true).open(&b).is_ok()
    })
    .unwrap_or(false)
}

/// Turns the LED on (as bright as it goes as a torch) or off.
pub fn set_torch(on: bool) {
    let Some(p) = led() else { return };
    let max = std::fs::read_to_string(p.join("max_brightness")).ok().and_then(|s| s.trim().parse::<u32>().ok()).unwrap_or(1);
    let _ = std::fs::write(p.join("brightness"), if on { max.to_string() } else { "0".into() });
}

fn accel_dir() -> Option<PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::fs::read_dir("/sys/bus/iio/devices").ok()?;
        let mut list: Vec<PathBuf> = dir.flatten().map(|e| e.path()).collect();
        list.sort();
        list.into_iter().find(|p| p.join("in_accel_x_raw").exists())
    })
    .clone()
}

fn mount_matrix(d: &std::path::Path) -> [[f32; 3]; 3] {
    let id = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let Ok(s) = std::fs::read_to_string(d.join("mount_matrix")).or_else(|_| std::fs::read_to_string(d.join("in_accel_mount_matrix"))) else { return id };
    let rows: Vec<Vec<f32>> = s.trim().split(';').map(|r| r.split(',').filter_map(|v| v.trim().parse().ok()).collect()).collect();
    if rows.len() != 3 || rows.iter().any(|r| r.len() != 3) {
        return id;
    }
    [[rows[0][0], rows[0][1], rows[0][2]], [rows[1][0], rows[1][1], rows[1][2]], [rows[2][0], rows[2][1], rows[2][2]]]
}

/// Gravity in the phone's screen axes (x right, y up, z out of the screen, as Android reports it):
/// about +9.8 on y when the phone stands upright. None without an accelerometer.
pub fn gravity() -> Option<[f32; 3]> {
    if let Ok(v) = crate::test_env("CAMERACTRL_TEST_GRAVITY") {
        let p: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        return (p.len() == 3).then(|| [p[0], p[1], p[2]]);
    }
    let d = accel_dir()?;
    let read = |a: &str| std::fs::read_to_string(d.join(format!("in_accel_{a}_raw"))).ok()?.trim().parse::<f32>().ok();
    let raw = [read("x")?, read("y")?, read("z")?];
    let scale = std::fs::read_to_string(d.join("in_accel_scale")).ok().and_then(|s| s.trim().parse::<f32>().ok()).unwrap_or(1.0);
    let m = mount_matrix(&d);
    let mut g = [0.0f32; 3];
    // IIO reports the opposite sign to Android (about -1 g on y when the phone stands upright,
    // as iio-sensor-proxy reads it), so turn it round to Android's convention.
    for (i, gi) in g.iter_mut().enumerate() {
        *gi = -(m[i][0] * raw[0] + m[i][1] * raw[1] + m[i][2] * raw[2]) * scale;
    }
    Some(g)
}

/// How far the phone is turned clockwise from upright, in steps of 90° (OrientationEventListener,
/// rounded): 0, 90, 180 or 270. None when it lies flat or there is no accelerometer.
pub fn device_rotation() -> Option<i32> {
    let [x, y, z] = gravity()?;
    let g = (x * x + y * y + z * z).sqrt();
    if g <= 0.0 || (x * x + y * y).sqrt() < g * 0.35 {
        return None;
    }
    // Android: orientation = 90 - atan2(-Y, X) with X = -x, Y = -y.
    let o = 90.0 - (y).atan2(-x).to_degrees();
    let o = o.rem_euclid(360.0);
    Some((((o + 45.0) / 90.0).floor() as i32 * 90).rem_euclid(360))
}

/// The level (Level.tilt): degrees from the nearest upright or sideways position, negative when
/// turned clockwise; None when the phone lies nearly flat.
pub fn tilt() -> Option<f32> {
    let [x, y, z] = gravity()?;
    let g = (x * x + y * y + z * z).sqrt();
    if g <= 0.0 || (x * x + y * y).sqrt() < g * 0.35 {
        return None;
    }
    let angle = x.atan2(y).to_degrees();
    let mut d = angle % 90.0;
    if d > 45.0 {
        d -= 90.0;
    }
    if d < -45.0 {
        d += 90.0;
    }
    Some(d)
}

#[cfg(test)]
mod tests {
    #[test]
    fn rotation_from_gravity() {
        let rot = |x: f32, y: f32| {
            unsafe { std::env::set_var("CAMERACTRL_TEST_GRAVITY", format!("{x},{y},0")) };
            super::device_rotation()
        };
        assert_eq!(rot(0.0, 9.8), Some(0));
        assert_eq!(rot(-9.8, 0.0), Some(90));
        assert_eq!(rot(0.0, -9.8), Some(180));
        assert_eq!(rot(9.8, 0.0), Some(270));
        unsafe { std::env::set_var("CAMERACTRL_TEST_GRAVITY", "0,0,9.8") };
        assert_eq!(super::device_rotation(), None);
        unsafe { std::env::remove_var("CAMERACTRL_TEST_GRAVITY") };
    }
}
