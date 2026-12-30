//! Namensauskunft für Tailscale. Ohne TUN-Gerät fragt dessen SOCKS-Zugang immer das DNS aus /etc/resolv.conf, unterwegs also
//! das des fremden WLANs. Namen aus dem eigenen Netz kennen aber nur die DNS-Server, die im Tailnet eingetragen sind.
//! Deshalb bekommt der Dienst eine eigene resolv.conf, die hierher zeigt; gefragt wird durch den Tunnel, ersatzweise direkt.

use serde_json::Value;
use std::{io::{self, Read, Write}, net::{Ipv4Addr, TcpStream, UdpSocket}, sync::{Mutex, OnceLock}, thread, time::{Duration, Instant}};

/// Mehr als eine wartet Tailscale nicht ab: zwei Server durch den Tunnel und einer direkt müssen hineinpassen.
pub const CONF: &str = "nameserver 127.0.0.1\noptions timeout:8 attempts:1\n";
const WAIT: Duration = Duration::from_secs(2);

static TAILNET: Mutex<Vec<Ipv4Addr>> = Mutex::new(Vec::new());

/// DNS-Server des Tailnets setzen, leer: nur direkt fragen.
pub fn set(servers: Vec<Ipv4Addr>) { if let Ok(mut t) = TAILNET.lock() { *t = servers; } }

/// Aus `tailscale dns status --json`. shortcut: nur IPv4 und keine geteilten Zonen, bis ein Tailnet das braucht.
pub fn servers(v: &Value) -> Vec<Ipv4Addr> {
    v["Resolvers"].as_array().into_iter().flatten().filter_map(|r| r["Addr"].as_str()?.parse().ok()).collect()
}

/// Einmal starten, danach läuft sie mit Kiesel. Falsch: der Anschluss ist besetzt.
pub fn serve() -> bool {
    static RUNS: OnceLock<bool> = OnceLock::new();
    *RUNS.get_or_init(|| {
        let Ok(s) = UdpSocket::bind("127.0.0.1:53") else { return false };
        thread::spawn(move || {
            let mut b = [0; 1500];
            loop {
                let (Ok((n, from)), Ok(out)) = (s.recv_from(&mut b), s.try_clone()) else { continue };
                let q = b[..n].to_vec();
                thread::spawn(move || if let Some(a) = answer(&q) { let _ = out.send_to(&a, from); });
            }
        });
        true
    })
}

/// „Gibt es nicht“ gilt als Antwort, „Fehler“ (2) und „verweigert“ (5) nicht.
fn valid(a: &[u8]) -> bool { a.len() >= 12 && !matches!(a[3] & 15, 2 | 5) }

fn answer(q: &[u8]) -> Option<Vec<u8>> {
    static SILENT: Mutex<Option<Instant>> = Mutex::new(None);
    let tailnet = TAILNET.lock().ok()?.clone();
    choose(&SILENT, || tailnet.iter().find_map(|s| tunnel("127.0.0.1:1055", *s, q).ok().filter(|a| valid(a))),
        || nameservers(&std::fs::read_to_string("/etc/resolv.conf").ok()?).into_iter().find_map(|s| direct(s, q).ok()))
}

/// Erst durch den Tunnel, dann direkt. Schweigt das Tailnet, eine halbe Minute lang umgekehrt, sonst wartet jede Seite im Internet
/// darauf. Was es draussen nicht gibt, fragt sie auch dann noch durch den Tunnel.
fn choose(silent: &Mutex<Option<Instant>>, through: impl Fn() -> Option<Vec<u8>>, plain: impl Fn() -> Option<Vec<u8>>) -> Option<Vec<u8>> {
    let first = if silent.lock().ok()?.is_some_and(|t| t.elapsed() < Duration::from_secs(30)) { plain() } else { None };
    if first.as_ref().is_some_and(|a| a.len() >= 12 && a[3] & 15 == 0) { return first; }
    let a = through();
    *silent.lock().ok()? = if a.is_none() { Some(Instant::now()) } else { None };
    a.or(first).or_else(plain)
}

fn nameservers(conf: &str) -> Vec<Ipv4Addr> { conf.lines().filter_map(|l| l.strip_prefix("nameserver")?.trim().parse().ok()).collect() }

fn direct(server: Ipv4Addr, q: &[u8]) -> io::Result<Vec<u8>> {
    let s = UdpSocket::bind("0.0.0.0:0")?;
    s.set_read_timeout(Some(WAIT))?;
    s.connect((server, 53))?;
    s.send(q)?;
    let mut b = vec![0; 4096];
    let n = s.recv(&mut b)?;
    b.truncate(n);
    Ok(b)
}

/// DNS über TCP durch den SOCKS-Zugang (`proxy`).
fn tunnel(proxy: &str, server: Ipv4Addr, q: &[u8]) -> io::Result<Vec<u8>> {
    let mut s = TcpStream::connect(proxy)?;
    s.set_read_timeout(Some(WAIT))?;
    s.write_all(&[5, 1, 0])?;
    let mut head = [0; 4];
    s.read_exact(&mut head[..2])?;
    s.write_all(&[&[5, 1, 0, 1], &server.octets()[..], &[0, 53]].concat())?;
    s.read_exact(&mut head)?;
    if head[1] != 0 { return Err(io::ErrorKind::HostUnreachable.into()); }
    s.read_exact(&mut vec![0; if head[3] == 4 { 18 } else { 6 }])?;
    s.write_all(&[&(q.len() as u16).to_be_bytes()[..], q].concat())?;
    let mut len = [0; 2];
    s.read_exact(&mut len)?;
    let mut a = vec![0; u16::from_be_bytes(len) as usize];
    s.read_exact(&mut a)?;
    Ok(a)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_servers() {
        let v = json!({"Resolvers": [{"Addr": "10.0.0.53"}, {"Addr": "https://dns.example/x"}, {"Addr": "2620::1"}]});
        assert_eq!(servers(&v), [Ipv4Addr::new(10, 0, 0, 53)]);
        assert!(servers(&json!({})).is_empty());
        assert_eq!(nameservers("search home\nnameserver 10.0.0.1\nnameserver fe80::1\n"), [Ipv4Addr::new(10, 0, 0, 1)]);
    }

    #[test]
    fn judges_answers() {
        let a = |code: u8| { let mut a = vec![0; 12]; a[3] = 0x80 | code; a };
        assert!(valid(&a(0)) && valid(&a(3)) && !valid(&a(2)) && !valid(&a(5)) && !valid(&[0; 4]));
    }

    #[test]
    fn prefers_who_answers() {
        let a = |code: u8, mark: u8| { let mut a = vec![mark; 12]; a[3] = code; Some(a) };
        let silent = Mutex::new(None);
        assert_eq!(choose(&silent, || a(0, 1), || panic!()), a(0, 1));
        assert_eq!(choose(&silent, || None, || a(0, 2)), a(0, 2)); // Tailnet schweigt
        assert_eq!(choose(&silent, || panic!(), || a(0, 2)), a(0, 2)); // deshalb gleich direkt
        assert_eq!(choose(&silent, || a(0, 1), || a(3, 2)), a(0, 1)); // draussen unbekannt: doch durch den Tunnel, und der geht wieder
        assert_eq!(choose(&silent, || a(3, 1), || panic!()), a(3, 1));
    }

    #[test]
    fn asks_through_socks() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let at = l.local_addr().unwrap().to_string();
        let t = thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut b = [0; 3]; s.read_exact(&mut b).unwrap(); s.write_all(&[5, 0]).unwrap();
            let mut r = [0; 10]; s.read_exact(&mut r).unwrap(); s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).unwrap();
            let mut q = [0; 5]; s.read_exact(&mut q).unwrap(); s.write_all(&[0, 2, 7, 8]).unwrap();
            (r, q)
        });
        assert_eq!(tunnel(&at, Ipv4Addr::new(10, 0, 0, 53), &[1, 2, 3]).unwrap(), [7, 8]);
        assert_eq!(t.join().unwrap(), ([5, 1, 0, 1, 10, 0, 0, 53, 0, 53], [0, 3, 1, 2, 3]));
    }
}
