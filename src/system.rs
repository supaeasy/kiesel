//! Alles, was das Gerät selbst betrifft: Akku, Helligkeit, WLAN, Ausschalten.

use gtk::{gio, glib};
use std::{fs, path::{Path, PathBuf}};

fn read(p: impl AsRef<Path>) -> Option<String> {
    fs::read_to_string(p).ok().map(|s| s.trim().to_string())
}

/// (Prozent, lädt)
pub fn battery() -> Option<(u8, bool)> {
    let d = Path::new("/sys/class/power_supply/battery");
    Some((read(d.join("capacity"))?.parse().ok()?, read(d.join("status"))? == "Charging"))
}

fn backlight() -> Option<PathBuf> {
    fs::read_dir("/sys/class/backlight").ok()?.flatten().next().map(|e| e.path())
}

/// Helligkeit 0..=1
pub fn brightness() -> Option<f64> {
    let d = backlight()?;
    let v: f64 = read(d.join("brightness"))?.parse().ok()?;
    let max: f64 = read(d.join("max_brightness"))?.parse().ok()?;
    Some(v / max)
}

pub fn set_brightness(f: f64) {
    let Some(d) = backlight() else { return };
    let Some(max) = read(d.join("max_brightness")).and_then(|m| m.parse::<f64>().ok()) else { return };
    // Nie ganz dunkel: sonst fände man den Regler nicht wieder.
    let v = (f.clamp(0.03, 1.0) * max) as u32;
    if let Err(e) = fs::write(d.join("brightness"), v.to_string()) {
        eprintln!("Helligkeit: {e}");
    }
}

pub fn rotation_locked() -> bool { Path::new("/run/rotation-lock").exists() }

/// Programm ohne Shell starten; `Ok(Ausgabe)` nur bei Erfolg.
pub async fn run(args: &[&str]) -> Result<String, String> {
    let args: Vec<&std::ffi::OsStr> = args.iter().map(|a| a.as_ref()).collect();
    let flags = gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_MERGE;
    let p = gio::Subprocess::newv(&args, flags).map_err(|e| e.message().to_string())?;
    let (out, _) = p.communicate_utf8_future(None).await.map_err(|e| e.message().to_string())?;
    let out = out.map(|s| s.to_string()).unwrap_or_default();
    if p.is_successful() { Ok(out) } else { Err(out) }
}

#[derive(Debug, PartialEq)]
pub struct Net { pub dbm: i32, pub open: bool, pub ssid: String }

/// Ausgabe von `wifi scan`: "  -48 dBm  2437 MHz  WPA2  Name mit Leerzeichen"
pub fn parse_scan(out: &str) -> Vec<Net> {
    let mut nets: Vec<Net> = Vec::new();
    for line in out.lines() {
        let mut rest = line;
        let mut word = || {
            rest = rest.trim_start();
            let (w, r) = rest.split_at(rest.find(' ').unwrap_or(rest.len()));
            rest = r;
            w
        };
        let (dbm, u1, _, u2, sec) = (word(), word(), word(), word(), word());
        let ssid = rest.trim();
        let Ok(dbm) = dbm.parse() else { continue };
        if u1 != "dBm" || u2 != "MHz" || ssid.is_empty() || ssid == "(hidden)" { continue; }
        if nets.iter().any(|n| n.ssid == ssid) { continue; }
        nets.push(Net { dbm, open: sec == "open", ssid: ssid.into() });
    }
    nets
}

/// Dasselbe Namensschema wie das `wifi`-Skript: SSID in Hex.
pub fn wifi_known(ssid: &str) -> bool {
    let hex: String = ssid.bytes().map(|b| format!("{b:02x}")).collect();
    Path::new("/etc/wifi/networks").join(hex + ".conf").exists()
}

pub async fn wifi_ssid() -> Option<String> {
    let out = run(&["iw", "dev", "wlan0", "link"]).await.ok()?;
    out.lines().find_map(|l| l.trim().strip_prefix("SSID: ").map(String::from))
}

/// Adressbereich des WLANs, etwa "192.168.1.0/24".
pub fn wifi_subnet() -> Option<String> { subnet(&fs::read_to_string("/proc/net/route").ok()?) }

/// Die Zeile von wlan0 ohne Router. Adressen stehen in der Zahlenfolge des Prozessors, also verkehrt herum.
fn subnet(routes: &str) -> Option<String> {
    routes.lines().map(|l| l.split_whitespace().collect::<Vec<_>>()).find_map(|w| {
        if w.len() < 8 || w[0] != "wlan0" || w[2] != "00000000" { return None; }
        let (net, mask) = (u32::from_str_radix(w[1], 16).ok()?, u32::from_str_radix(w[7], 16).ok()?);
        (mask != 0).then(|| format!("{}/{}", std::net::Ipv4Addr::from(net.swap_bytes()), mask.count_ones()))
    })
}

/// Ordner für eigene Daten (Tabs, Plex-Anmeldung), nur für den Benutzer lesbar.
pub fn data_dir() -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let d = glib::user_data_dir().join("kiesel");
    let _ = fs::create_dir_all(&d);
    let _ = fs::set_permissions(&d, fs::Permissions::from_mode(0o700));
    d
}

/// Erst daneben schreiben, dann umbenennen: ein leerer Akku zerstört nichts.
pub fn save(name: &str, data: &str) {
    let f = data_dir().join(name);
    let tmp = f.with_extension("neu");
    if let Err(e) = fs::write(&tmp, data).and_then(|_| fs::rename(&tmp, &f)) {
        eprintln!("{}: {e}", f.display());
    }
}

pub fn load(name: &str) -> Option<String> { fs::read_to_string(data_dir().join(name)).ok() }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn subnets() {
        let head = "Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT\n";
        let usb = "usb0\t0000370A\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0\n";
        let wlan = "wlan0\t00000000\t0101A8C0\t0003\t0\t0\t304\t00000000\t0\t0\t0\nwlan0\t0001A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0\n";
        assert_eq!(subnet(&[head, usb, wlan].concat()).as_deref(), Some("192.168.1.0/24"));
        assert_eq!(subnet(&[head, usb].concat()), None);
    }
    #[test]
    fn scan() {
        let n = parse_scan("  -48 dBm  2437 MHz  WPA2  Mein Netz\n  -80 dBm  5180 MHz  open  Gast\n\
                            -90 dBm  2437 MHz  WPA2  Mein Netz\n -50 dBm  2412 MHz  WPA2  (hidden)\nMüll\n");
        assert_eq!(n, vec![
            Net { dbm: -48, open: false, ssid: "Mein Netz".into() },
            Net { dbm: -80, open: true, ssid: "Gast".into() }]);
    }
}
