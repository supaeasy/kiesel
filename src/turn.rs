//! Dreht das Bild nach der Lage des iPads. Ersetzt Cascadias `autorotate`, das als Shell-Skript bis zu einer
//! Sekunde brauchte. Dieselben Regeln und Dateien, damit Drehsperre und Home-Taste unverändert gehen.

use crate::{screen::Turn, system::rotation_locked};
use std::{fs, path::PathBuf, process::Command, time::Duration};

/// Lage aus der Schwerkraft in der Bildschirmebene (x nach rechts, y nach oben) und senkrecht dazu.
/// `None`: flach oder zu schräg, dann bleibt alles, wie es ist.
fn sense(x: f64, y: f64, z: f64) -> Option<Turn> {
    let (a, b) = (x.abs().max(y.abs()), x.abs().min(y.abs()));
    if x.hypot(y) * 2.0 < (x * x + y * y + z * z).sqrt() || b * 3.0 > a * 2.0 { return None; }
    Some(if y.abs() >= x.abs() { if y > 0.0 { Turn::Normal } else { Turn::Inverted } } else if x < 0.0 { Turn::Left } else { Turn::Right })
}

fn sensor() -> Option<PathBuf> {
    fs::read_dir("/sys/bus/iio/devices").ok()?.flatten().map(|e| e.path()).find(|p| p.join("in_accel_x_raw").exists())
}

fn turn(t: Turn) -> bool {
    let (transform, name) = match t { Turn::Normal => ("normal", "normal"), Turn::Left => ("90", "left"), Turn::Inverted => ("180", "inverted"), Turn::Right => ("270", "right") };
    // Das eingebaute Display heisst unter diesem Kernel immer so.
    let done = Command::new("wlr-randr").args(["--output", "Unknown-1", "--transform", transform]).status().is_ok_and(|s| s.success());
    if done { let _ = fs::write("/run/cascadia-rotation", format!("{name}\n")); }
    done
}

pub fn start() {
    let Some(dir) = sensor() else { return };
    // Ohne das wacht der Sensor nur dreimal je Sekunde auf.
    let _ = fs::write(dir.join("sampling_frequency"), "100");
    std::thread::spawn(move || {
        let read = |axis: &str| fs::read_to_string(dir.join(format!("in_accel_{axis}_raw"))).ok()?.trim().parse::<f64>().ok();
        let (mut last, mut shown) = (None, Turn::now());
        loop {
            std::thread::sleep(Duration::from_millis(if rotation_locked() { 700 } else { 160 }));
            if rotation_locked() { last = None; continue; }
            let (Some(x), Some(y), Some(z)) = (read("x"), read("y"), read("z")) else { continue };
            let now = sense(x, y, z);
            // Zweimal dasselbe, damit eine Bewegung aus dem Handgelenk nichts auslöst.
            if let Some(t) = now.filter(|t| now == last && *t != shown) { if turn(t) { shown = t; } }
            last = now;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn senses() {
        assert_eq!(sense(100.0, 16000.0, 3000.0), Some(Turn::Normal));
        assert_eq!(sense(100.0, -16000.0, 3000.0), Some(Turn::Inverted));
        assert_eq!(sense(-15000.0, 2000.0, 5000.0), Some(Turn::Left));
        assert_eq!(sense(15000.0, 2000.0, 5000.0), Some(Turn::Right));
        assert_eq!(sense(473.0, 1616.0, 16091.0), None); // liegt flach
        assert_eq!(sense(11000.0, 11000.0, 1000.0), None); // schräg
    }
}
