//! Plex-Schnittstelle: Anmeldung per Code, Server finden, Bibliothek, Abspiel-Adressen.

use gtk::{gio, glib::{self, translate::IntoGlib}};
use serde_json::Value;
use soup::prelude::*;

#[derive(Clone)]
pub struct Plex { http: soup::Session, client: String, base: String, token: String, pub proxy: Option<&'static str> }

/// Schafft das iPad diese Fassung in Echtzeit? Der Prozessor bis 720p (gemessen mit 84 % Last), der
/// Video-Baustein (`chip`) H.264 mit 8 bit bis 1080p.
fn fits(media: &Value, chip: bool) -> bool {
    let n = |k: &str| media[k].as_u64().unwrap_or(0);
    let ten = media["videoProfile"].as_str().is_some_and(|p| p.contains("10") || p.contains("4:"));
    n("width") <= 1280 || chip && n("width") <= 1920 && n("height") <= 1088 && media["videoCodec"] == "h264" && !ten
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Item {
    pub key: String,      // Pfad für die nächste Ebene
    pub rating: String,   // ratingKey, leer bei Bibliotheken
    pub kind: String,
    pub title: String,
    pub sub: String,
    pub thumb: String,
    pub part: String,     // Pfad der Originaldatei
    pub fits: bool,       // läuft auf dem iPad
    pub duration: u64,    // ms
    pub offset: u64,      // ms, zuletzt gesehen
    pub letter: char,     // fürs Register, Ziffern und Zeichen als #
}

impl Item {
    /// Auch Bibliotheken haben den Typ „movie“, aber keine eigene Nummer.
    pub fn playable(&self) -> bool { !self.rating.is_empty() && matches!(self.kind.as_str(), "movie" | "episode" | "track" | "clip") }
    pub fn is_video(&self) -> bool { self.playable() && self.kind != "track" }
}

fn enc(s: &str) -> String { glib::Uri::escape_string(s, None, false).to_string() }

fn text(v: &Value, k: &str) -> String {
    match &v[k] { Value::String(s) => s.clone(), Value::Number(n) => n.to_string(), _ => String::new() }
}

/// Anfangsbuchstabe zum Einsortieren, Umlaute beim Grundbuchstaben.
fn letter(title: &str) -> char {
    match title.chars().next().map(|c| c.to_uppercase().next().unwrap_or(c)) {
        Some('Ä') => 'A', Some('Ö') => 'O', Some('Ü') => 'U', Some(c) if c.is_ascii_uppercase() => c, _ => '#',
    }
}

pub fn parse_items(v: &Value, chip: bool) -> Vec<Item> {
    let c = &v["MediaContainer"];
    let list = c["Metadata"].as_array().or(c["Directory"].as_array());
    list.into_iter().flatten().map(|m| {
        let kind = text(m, "type");
        let library = m["ratingKey"].is_null();
        // Liegt der Film mehrfach vor, die erste Fassung nehmen, die das iPad schafft.
        let media = m["Media"].as_array().into_iter().flatten().find(|v| fits(v, chip)).unwrap_or(&m["Media"][0]);
        let ep = match (m["parentIndex"].as_u64(), m["index"].as_u64()) {
            (Some(s), Some(e)) => format!("S{s} · F{e}"),
            _ => String::new(),
        };
        let sub = match kind.as_str() {
            "episode" => [text(m, "grandparentTitle"), ep].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "),
            "track" => text(m, "grandparentTitle"),
            "album" => text(m, "parentTitle"),
            _ => text(m, "year"),
        };
        let thumb = if kind == "episode" { [text(m, "grandparentThumb"), text(m, "thumb")] } else { [text(m, "thumb"), text(m, "parentThumb")] };
        Item {
            key: if library { format!("/library/sections/{}/all", text(m, "key")) } else { text(m, "key") },
            rating: text(m, "ratingKey"),
            title: text(m, "title"),
            thumb: thumb.into_iter().find(|t| !t.is_empty()).unwrap_or_default(),
            part: text(&media["Part"][0], "key"),
            fits: fits(media, chip),
            duration: m["duration"].as_u64().unwrap_or(0),
            offset: m["viewOffset"].as_u64().unwrap_or(0),
            letter: letter(m["titleSort"].as_str().or(m["title"].as_str()).unwrap_or("")),
            kind, sub,
        }
    }).collect()
}

/// Server-Adressen in der Reihenfolge, in der sie probiert werden: Heimnetz, Internet, Relay.
pub fn parse_servers(v: &Value) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    for d in v.as_array().into_iter().flatten() {
        if !text(d, "provides").split(',').any(|p| p == "server") { continue; }
        for c in d["connections"].as_array().into_iter().flatten() {
            let rank = if c["relay"] == true { 2 } else if c["local"] == true { 0 } else { 1 };
            out.push((rank, (text(d, "name"), text(c, "uri"), text(d, "accessToken"))));
        }
    }
    out.sort_by_key(|(r, _)| *r);
    out.into_iter().map(|(_, s)| s).collect()
}

impl Plex {
    pub fn new(client: String) -> Self {
        let http = soup::Session::new();
        http.set_timeout(20);
        Plex { http, client, base: String::new(), token: String::new(), proxy: None }
    }

    /// Über Tailscale (`Some`) oder direkt.
    fn through(&self, proxy: Option<&'static str>) -> Self {
        let http = soup::Session::new();
        http.set_timeout(20);
        if let Some(p) = proxy { http.set_proxy_resolver(Some(&gio::SimpleProxyResolver::new(Some(p), Vec::<&str>::new()))); }
        Plex { http, proxy, ..self.clone() }
    }

    pub fn set_server(&mut self, base: &str, token: &str) {
        self.base = base.trim_end_matches('/').into();
        self.token = token.into();
    }

    pub async fn bytes(&self, method: &str, url: &str, token: &str) -> Result<glib::Bytes, String> {
        let msg = soup::Message::new(method, url).map_err(|_| "Ungültige Adresse".to_string())?;
        let h = msg.request_headers().ok_or("Anfrage nicht möglich")?;
        h.append("Accept", "application/json");
        h.append("X-Plex-Product", "Kiesel");
        h.append("X-Plex-Version", env!("CARGO_PKG_VERSION"));
        h.append("X-Plex-Client-Identifier", &self.client);
        h.append("X-Plex-Platform", "Linux");
        h.append("X-Plex-Device", "iPad mini");
        h.append("X-Plex-Device-Name", "Kiesel");
        if !token.is_empty() { h.append("X-Plex-Token", token); }
        let body = self.http.send_and_read_future(&msg, glib::Priority::DEFAULT).await.map_err(|e| {
            eprintln!("Plex: {e}");
            "Plex ist gerade nicht erreichbar. Sind WLAN und Server an?".to_string()
        })?;
        match msg.status() {
            soup::Status::Unauthorized => Err("Anmeldung abgelaufen".into()),
            s if (200..300).contains(&s.into_glib()) => Ok(body),
            s => Err(format!("Plex antwortet mit Fehler {}", s.into_glib())),
        }
    }

    async fn json(&self, method: &str, url: &str, token: &str) -> Result<Value, String> {
        serde_json::from_slice(&self.bytes(method, url, token).await?).map_err(|_| "Unerwartete Antwort von Plex".into())
    }

    /// Anfrage an plex.tv. Immer direkt: Der Weg zum letzten Server kann ein Tunnel sein, den es nicht mehr gibt.
    async fn tv(&self, method: &str, path: &str, token: &str) -> Result<Value, String> {
        // Nur für Tests umleitbar.
        let base = std::env::var("KIESEL_PLEX_TV").unwrap_or_else(|_| "https://plex.tv".into());
        self.through(None).json(method, &format!("{base}{path}"), token).await
    }

    /// (Id, Code zum Eintippen auf plex.tv/link)
    pub async fn pin(&self) -> Result<(String, String), String> {
        let v = self.tv("POST", "/api/v2/pins", "").await?;
        Ok((text(&v, "id"), text(&v, "code")))
    }

    pub async fn pin_token(&self, id: &str) -> Result<Option<String>, String> {
        let v = self.tv("GET", &format!("/api/v2/pins/{id}"), "").await?;
        Ok(Some(text(&v, "authToken")).filter(|t| !t.is_empty()))
    }

    /// Ersten erreichbaren Server wählen. Direkt hat Vorrang, `vpn` hilft unterwegs.
    pub async fn connect(&mut self, account: &str, vpn: Option<&'static str>) -> Result<(), String> {
        let v = self.tv("GET", "/api/v2/resources?includeHttps=1&includeRelay=1", account).await?;
        let servers = parse_servers(&v);
        if servers.is_empty() { return Err("Kein Plex-Server in deinem Konto gefunden".into()); }
        for proxy in [None, vpn] {
            let p = self.through(proxy);
            // Der erste Weg durch den Tunnel dauert: Beide Seiten müssen sich erst finden.
            let wait = match (proxy, vpn) { (Some(_), _) => 10, (None, Some(_)) => 2, _ => 4 };
            for (_, uri, token) in &servers {
                let url = format!("{uri}/identity");
                let probe = p.bytes("GET", &url, token);
                if let Ok(Ok(_)) = glib::future_with_timeout(std::time::Duration::from_secs(wait), probe).await {
                    *self = p.clone();
                    self.set_server(uri, token);
                    return Ok(());
                }
            }
            if vpn.is_none() { break; }
        }
        Err("Dein Plex-Server ist gerade nicht erreichbar.".into())
    }

    /// Einträge ab `start` und wie viele es insgesamt sind.
    pub async fn items(&self, path: &str, start: usize, count: usize) -> Result<(Vec<Item>, usize), String> {
        let sep = if path.contains('?') { '&' } else { '?' };
        // Beschreibungen und Mitwirkende zeigt Kiesel nicht: weglassen halbiert die Datenmenge.
        let url = format!("{}{path}{sep}X-Plex-Container-Start={start}&X-Plex-Container-Size={count}\
            &excludeElements=Genre,Country,Director,Writer,Role,Collection,Producer,Guid,Rating&excludeFields=summary,tagline,studio,art,file", self.base);
        let body = self.bytes("GET", &url, &self.token).await?;
        // Nebenher auswerten, sonst stockt die Bewegung.
        gio::spawn_blocking(move || {
            let v: Value = serde_json::from_slice(&body).ok()?;
            let items = parse_items(&v, crate::vxd::available());
            let total = v["MediaContainer"]["totalSize"].as_u64().map_or(items.len(), |t| t as usize);
            Some((items, total))
        }).await.ok().flatten().ok_or_else(|| "Unerwartete Antwort von Plex".into())
    }

    pub async fn poster(&self, thumb: &str, w: i32, h: i32) -> Result<glib::Bytes, String> {
        let url = format!("{}/photo/:/transcode?width={w}&height={h}&minSize=1&upscale=1&url={}", self.base, enc(thumb));
        self.bytes("GET", &url, &self.token).await
    }

    /// Immer die Originaldatei: Umrechnen ist auf dem Server mit Absicht abgeschaltet.
    pub fn stream(&self, it: &Item) -> String { format!("{}{}?X-Plex-Token={}", self.base, it.part, enc(&self.token)) }

    /// Position melden: merkt „Weiterschauen“.
    pub async fn progress(&self, it: &Item, state: &str, ms: u64, session: &str) {
        let url = format!(
            "{}/:/timeline?ratingKey={}&key={}&state={state}&time={ms}&duration={}&X-Plex-Session-Identifier={}",
            self.base, enc(&it.rating), enc(&format!("/library/metadata/{}", it.rating)), it.duration, enc(session));
        if let Err(e) = self.bytes("GET", &url, &self.token).await { eprintln!("Plex-Position: {e}"); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn items() {
        let v = json!({"MediaContainer": {"Metadata": [
            {"ratingKey": "7", "key": "/library/metadata/7", "type": "episode", "title": "Pilot", "grandparentTitle": "Serie",
             "parentIndex": 1, "index": 2, "duration": 60000, "viewOffset": 5000, "grandparentThumb": "/t", "Media": [{"Part": [{"key": "/p"}]}]}]}});
        let i = &parse_items(&v, false)[0];
        assert_eq!((i.sub.as_str(), i.offset, i.thumb.as_str()), ("Serie · S1 · F2", 5000, "/t"));
        assert!(i.playable() && i.is_video() && i.letter == 'P');
        assert_eq!([letter("ärger"), letter("2001"), letter("")], ['A', '#', '#']);
        let v = json!({"MediaContainer": {"Directory": [{"key": "3", "type": "movie", "title": "Filme"}]}});
        assert_eq!(parse_items(&v, false)[0].key, "/library/sections/3/all");
        assert!(!parse_items(&v, false)[0].playable());
        assert!(parse_items(&json!({"MediaContainer": {"size": 0}}), false).is_empty());
        let film = |media: Value, chip| { let i = parse_items(&json!({"MediaContainer": {"Metadata": [{"ratingKey": "1", "Media": media}]}}), chip).remove(0); (i.part, i.fits) };
        let (gross, klein) = (json!({"width": 1920, "height": 1080, "videoCodec": "h264", "videoProfile": "high", "Part": [{"key": "/g"}]}), json!({"width": 1280, "Part": [{"key": "/k"}]}));
        assert_eq!(film(json!([gross, klein]), false), ("/k".into(), true));
        assert_eq!(film(json!([gross]), false), ("/g".into(), false));
        assert_eq!(film(json!([gross, klein]), true), ("/g".into(), true));
        for (k, v) in [("videoCodec", "hevc"), ("videoProfile", "high 10")] {
            let mut m = gross.clone();
            m[k] = v.into();
            assert!(!film(json!([m]), true).1, "{v}");
        }
    }

    /// Zuletzt über Tailscale verbunden, der Tunnel ist inzwischen weg: Die Suche muss trotzdem gehen.
    #[test]
    fn connects_after_tunnel_is_gone() {
        use std::io::{Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        std::env::set_var("KIESEL_PLEX_TV", &base);
        let body = json!([{"name": "NAS", "provides": "server", "accessToken": "t", "connections": [{"uri": base, "local": true}]}]).to_string();
        std::thread::spawn(move || for s in l.incoming() {
            let mut s = s.unwrap();
            let _ = s.read(&mut [0; 4096]);
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        });
        let c = glib::MainContext::new();
        let found = c.with_thread_default(|| c.block_on(async {
            let mut p = Plex::new("test".into()).through(Some("socks5://127.0.0.1:1"));
            p.connect("konto", None).await.map(|_| (p.base, p.proxy))
        })).unwrap();
        assert_eq!(found, Ok((base, None)));
    }

    #[test]
    fn local_server_first() {
        let v = json!([{"name": "TV", "provides": "player", "connections": [{"uri": "x"}]},
            {"name": "NAS", "provides": "server", "accessToken": "t", "connections": [
                {"uri": "relay", "relay": true, "local": false}, {"uri": "wan", "local": false}, {"uri": "lan", "local": true}]}]);
        let uris: Vec<_> = parse_servers(&v).into_iter().map(|s| s.1).collect();
        assert_eq!(uris, ["lan", "wan", "relay"]);
    }
}
