//! Tailscale. Der Kernel hat kein TUN-Gerät, deshalb läuft der Dienst im eigenen Speicher und bietet einen lokalen
//! SOCKS-Zugang. Browser und Plex benutzen ihn, solange Tailscale verbunden ist. Zugriffe von aussen sind gesperrt.

use crate::system::{self, data_dir, run};
use gtk::{gio, glib, prelude::*};
use serde_json::Value;
use std::{cell::{Cell, RefCell}, rc::Rc, time::Duration};

const PROXY: &str = "socks5://127.0.0.1:1055";
const SOCKET: &str = "--socket=/run/tailscale/kiesel.sock";

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Off,
    Starting,
    /// Adresse und QR-Code (PNG), mit denen man das iPad ins eigene Netz aufnimmt.
    Login { url: String, qr: Vec<u8> },
    On { name: String, ip: String },
    Failed(String),
}

pub struct Vpn { state: RefCell<State>, round: Cell<u32>, watch: RefCell<Vec<Box<dyn Fn(&State)>>> }

/// Name und Adresse aus `tailscale status --json`, wenn verbunden.
fn status(v: &Value) -> Option<(String, String)> {
    if v["BackendState"] != "Running" { return None; }
    let name = v["Self"]["DNSName"].as_str().unwrap_or("").trim_end_matches('.').to_string();
    let ip = v["Self"]["TailscaleIPs"][0].as_str()?.to_string();
    Some((if name.is_empty() { v["Self"]["HostName"].as_str().unwrap_or("iPad").into() } else { name }, ip))
}

/// Alle vollständigen JSON-Objekte, die `tailscale up --json` bisher ausgegeben hat.
fn objects(text: &str) -> Vec<Value> { serde_json::Deserializer::from_str(text.find('{').map_or("", |i| &text[i..])).into_iter::<Value>().map_while(Result::ok).collect() }

/// Adressen, die immer direkt gehen: das Gerät selbst und das WLAN, in dem es gerade ist.
async fn direct() -> Vec<String> {
    let mut out = vec!["localhost".to_string(), "127.0.0.0/8".into()];
    if let Ok(o) = run(&["ip", "-4", "addr", "show", "wlan0"]).await {
        out.extend(o.lines().filter_map(|l| l.trim().strip_prefix("inet ")?.split(' ').next()).filter_map(subnet));
    }
    out
}

/// "192.168.1.72/24" → "192.168.1.0/24"
fn subnet(a: &str) -> Option<String> {
    let (ip, bits) = a.split_once('/')?;
    let (ip, bits) = (u32::from(ip.parse::<std::net::Ipv4Addr>().ok()?), bits.parse::<u32>().ok().filter(|b| (8..=32).contains(b))?);
    Some(format!("{}/{bits}", std::net::Ipv4Addr::from(ip & (!0u32 << (32 - bits)))))
}

impl Vpn {
    pub fn new() -> Rc<Self> { Rc::new(Vpn { state: RefCell::new(State::Off), round: Cell::new(0), watch: RefCell::default() }) }

    pub fn state(&self) -> State { self.state.borrow().clone() }

    /// Meldet jede Änderung, auch den jetzigen Stand.
    pub fn watch(&self, f: impl Fn(&State) + 'static) { f(&self.state()); self.watch.borrow_mut().push(Box::new(f)); }

    fn set(&self, s: State) {
        if *self.state.borrow() == s { return; }
        *self.state.borrow_mut() = s.clone();
        for f in self.watch.borrow().iter() { f(&s); }
    }

    /// Beim Start von Kiesel: nur, wenn es beim letzten Mal an war.
    pub fn resume(self: &Rc<Self>) { if system::load("vpn").is_some_and(|v| v == "an") { self.start(); } }

    pub fn start(self: &Rc<Self>) {
        if !matches!(self.state(), State::Off | State::Failed(_)) { return; }
        self.set(State::Starting);
        self.round.set(self.round.get() + 1);
        system::save("vpn", "an");
        let me = self.round.get();
        glib::MainContext::default().spawn_local(glib::clone!(@strong self as v => async move {
            if let Err(e) = v.connect(me).await { if v.round.get() == me { let _ = run(&["pkill", "-x", "tailscaled"]).await; v.set(State::Failed(e)); } }
        }));
    }

    async fn connect(&self, me: u32) -> Result<(), String> {
        // Ein übrig gebliebener Dienst aus einer früheren Sitzung hält sonst den Zugang besetzt.
        let _ = run(&["pkill", "-x", "tailscaled"]).await;
        let dir = data_dir().join("tailscale");
        std::fs::create_dir_all(&dir).and_then(|_| std::fs::create_dir_all("/run/tailscale")).map_err(|e| e.to_string())?;
        let l = gio::SubprocessLauncher::new(gio::SubprocessFlags::STDOUT_SILENCE | gio::SubprocessFlags::STDERR_SILENCE);
        // 470 MB für alles: der Dienst soll sparsam aufräumen.
        l.setenv("GOMEMLIMIT", "40MiB", true);
        l.setenv("GOGC", "40", true);
        let state = format!("--statedir={}", dir.display());
        let daemon = l.spawn(&["tailscaled", "--tun=userspace-networking", "--socks5-server=127.0.0.1:1055", "--no-logs-no-support", &state, SOCKET].map(|s| s.as_ref()))
            .map_err(|_| "Tailscale ist nicht installiert".to_string())?;
        let up = {
            let mut args = vec!["tailscale", SOCKET, "up", "--json", "--hostname=ipad-mini", "--shields-up", "--accept-routes", "--accept-dns=false", "--netfilter-mode=off"];
            let server = std::env::var("KIESEL_TAILSCALE").map(|s| format!("--login-server={s}")).unwrap_or_default(); // nur für Tests
            if !server.is_empty() { args.push(&server); }
            let args: Vec<&std::ffi::OsStr> = args.iter().map(|a| a.as_ref()).collect();
            // Der Dienst braucht einen Moment, bis er antwortet.
            for _ in 0..40 {
                if std::path::Path::new("/run/tailscale/kiesel.sock").exists() { break; }
                glib::timeout_future(Duration::from_millis(250)).await;
            }
            gio::Subprocess::newv(&args, gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE).map_err(|e| e.message().to_string())?
        };
        let out = up.stdout_pipe().ok_or("Tailscale antwortet nicht")?;
        let mut text = Vec::new();
        loop {
            let b = out.read_bytes_future(16384, glib::Priority::DEFAULT).await.map_err(|e| e.message().to_string())?;
            if self.round.get() != me { up.force_exit(); return Ok(()); }
            if b.is_empty() { break; }
            text.extend_from_slice(&b);
            if let Some(o) = objects(&String::from_utf8_lossy(&text)).last() {
                if let Some(url) = o["AuthURL"].as_str().filter(|u| u.starts_with("http")) {
                    let qr = o["QR"].as_str().and_then(|q| q.split_once("base64,")).map(|q| glib::base64_decode(q.1)).unwrap_or_default();
                    self.set(State::Login { url: url.into(), qr });
                }
            }
        }
        for _ in 0..20 {
            if self.round.get() != me { return Ok(()); }
            if let Some((name, ip)) = self.query().await { self.set(State::On { name, ip }); return self.guard(me, daemon).await; }
            glib::timeout_future(Duration::from_millis(500)).await;
        }
        Err("Tailscale kommt nicht ins Netz".into())
    }

    async fn query(&self) -> Option<(String, String)> {
        status(&serde_json::from_str(&run(&["tailscale", SOCKET, "status", "--json", "--peers=false"]).await.ok()?).ok()?)
    }

    /// Bleibt dran, solange der Dienst läuft: Wer das iPad in Tailscale löscht, muss sich neu anmelden.
    async fn guard(&self, me: u32, daemon: gio::Subprocess) -> Result<(), String> {
        let _ = daemon.wait_future().await;
        if self.round.get() == me { Err("Tailscale hat sich beendet".into()) } else { Ok(()) }
    }

    /// Trennen. Mit `forget` auch abmelden, dann braucht es beim nächsten Mal wieder den QR-Code.
    pub fn stop(self: &Rc<Self>, forget: bool) {
        self.round.set(self.round.get() + 1);
        system::save("vpn", "");
        self.set(State::Off);
        glib::MainContext::default().spawn_local(async move {
            if forget { let _ = run(&["tailscale", SOCKET, "logout"]).await; }
            let _ = run(&["pkill", "-x", "tailscaled"]).await;
        });
    }

    /// Zugang und Ausnahmen, wenn verbunden.
    pub async fn route(&self) -> Option<(&'static str, Vec<String>)> {
        if matches!(self.state(), State::On { .. }) { Some((PROXY, direct().await)) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_status() {
        assert_eq!(status(&json!({"BackendState": "Running", "Self": {"DNSName": "ipad-mini.tail1.ts.net.", "TailscaleIPs": ["100.64.0.2", "fd7a::2"]}})),
            Some(("ipad-mini.tail1.ts.net".into(), "100.64.0.2".into())));
        assert_eq!(status(&json!({"BackendState": "NeedsLogin", "Self": {"TailscaleIPs": null}})), None);
    }

    #[test]
    fn reads_login() {
        let o = objects("Warning: x\n{\n\"AuthURL\": \"https://a\"}\n{\"BackendState\": \"Run");
        assert_eq!((o.len(), o[0]["AuthURL"].as_str()), (1, Some("https://a")));
        assert!(objects("").is_empty());
    }

    #[test]
    fn subnets() {
        assert_eq!(subnet("192.168.1.72/24").as_deref(), Some("192.168.1.0/24"));
        assert_eq!(subnet("10.9.8.7/16").as_deref(), Some("10.9.0.0/16"));
        assert_eq!((subnet("x/24"), subnet("1.2.3.4")), (None, None));
    }
}
