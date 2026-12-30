//! Wand aus Plakaten und Zeilen. Zeichnet nur, was zu sehen ist, und rollt mit eigenem Schwung:
//! Fertige Karten liegen als Bild bereit, beim Rollen werden sie nur noch verschoben.

use crate::{jpeg, plex::{Item, Plex}, sheet::velocity, spring::{project, Glide, Spring}};
use gtk::{cairo, gio, glib, pango, prelude::*};
use std::{cell::RefCell, collections::{HashMap, HashSet}, rc::Rc, time::Duration};

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum Look { #[default] Posters, Rows, Buttons }

#[derive(Clone, Default)]
pub struct Section { pub title: String, pub items: Vec<Item>, pub look: Look }

#[derive(Clone, Copy, PartialEq, Debug)]
enum What { Head(usize), Card(usize, usize), Row(usize, usize), Button(usize, usize) }

#[derive(Clone, Copy, Debug)]
struct Cell { x: f64, y: f64, w: f64, h: f64, what: What }

const EDGE: f64 = 16.0;
const GAP: f64 = 16.0;
const TEXT: f64 = 46.0; // Titel und Jahr unter dem Plakat
const ROW: f64 = 60.0;
const BUTTON: f64 = 64.0;
const HEAD: f64 = 44.0;
const LETTERS: f64 = 34.0;
const LOADS: usize = 5; // so viele Plakate gleichzeitig holen
const BACK: (f64, f64, f64) = (0.063, 0.071, 0.086); // #101216 wie im Stil
const CARD: (f64, f64, f64) = (0.122, 0.137, 0.169); // #1f232b

/// Anordnung bei der Breite `width`: Zellen von oben nach unten und die Gesamthöhe.
fn arrange(sections: &[Section], width: f64) -> (Vec<Cell>, f64) {
    let (mut cells, mut y) = (Vec::new(), 12.0);
    for (s, sec) in sections.iter().enumerate() {
        if !sec.title.is_empty() { cells.push(Cell { x: EDGE, y, w: width - 2.0 * EDGE, h: HEAD, what: What::Head(s) }); y += HEAD; }
        if sec.look == Look::Buttons {
            // Gleich breite Knöpfe, mindestens 150 breit, die Reihen möglichst voll
            let (count, room) = (sec.items.len() as f64, width - 2.0 * EDGE + 12.0);
            let rows = (count / (room / 162.0).floor()).ceil().max(1.0);
            let n = (count / rows).ceil().max(1.0);
            let w = (room / n).floor() - 12.0;
            for i in 0..sec.items.len() {
                cells.push(Cell { x: EDGE + (i as f64 % n) * (w + 12.0), y: y + (i as f64 / n).floor() * (BUTTON + 12.0), w, h: BUTTON, what: What::Button(s, i) });
            }
            y += (count / n).ceil() * (BUTTON + 12.0);
        } else if sec.look == Look::Rows {
            for i in 0..sec.items.len() { cells.push(Cell { x: EDGE, y, w: width - 2.0 * EDGE, h: ROW, what: What::Row(s, i) }); y += ROW + 8.0; }
        } else {
            let right = if index(sections).is_empty() { EDGE } else { LETTERS + 6.0 };
            let room = width - EDGE - right;
            let n = ((room + GAP) / (156.0 + GAP)).floor().max(2.0);
            let w = ((room - (n - 1.0) * GAP) / n).floor();
            // Musik hat quadratische Hüllen
            let square = sec.items.first().is_some_and(|i| matches!(i.kind.as_str(), "artist" | "album"));
            let h = if square { w } else { (w * 1.5).round() } + TEXT;
            for i in 0..sec.items.len() {
                cells.push(Cell { x: EDGE + (i as f64 % n) * (w + GAP), y: y + (i as f64 / n).floor() * (h + GAP), w, h, what: What::Card(s, i) });
            }
            y += (sec.items.len() as f64 / n).ceil() * (h + GAP);
        }
        y += 12.0;
    }
    (cells, y)
}

/// Register: Buchstaben mit dem ersten Eintrag, nur bei langen Listen von Filmen, Serien oder Künstlern.
fn index(sections: &[Section]) -> Vec<(char, usize)> {
    let [s] = sections else { return Vec::new() };
    if s.look != Look::Posters || s.items.len() < 60 { return Vec::new(); }
    let mut out: Vec<(char, usize)> = Vec::new();
    for (i, it) in s.items.iter().enumerate() {
        // Nur aufsteigend: Einzelne Ausreisser in der Sortierung sollen das Register nicht zerlegen.
        if out.last().map_or(true, |l| it.letter > l.0) { out.push((it.letter, i)); }
    }
    out
}

#[derive(Default)]
struct State {
    sections: Vec<Section>,
    cells: Vec<Cell>,
    letters: Vec<(char, usize)>,
    strip: Option<(usize, cairo::ImageSurface)>, // fertiges Register mit hervorgehobenem Buchstaben
    size: (f64, f64),
    glide: Glide,
    done: HashMap<usize, cairo::ImageSurface>, // fertige Zellen
    posters: HashMap<String, cairo::ImageSurface>, // nach Adresse, damit sie einen Wechsel der Ebene überleben
    busy: HashSet<usize>,
    pressed: Option<usize>,
    ghosts: bool,
    ticking: bool,
    round: u32, // jede neue Liste macht ältere Plakate ungültig
    plex: Option<Plex>,
    slide: Option<Slide>,
    deep: bool, // es gibt eine Ebene darüber
}

/// Wechsel der Ebene: Hinein kommt die neue von rechts, zurück geht sie dorthin wieder weg.
struct Slide { old: cairo::ImageSurface, pos: f64, push: bool, spring: Option<Spring> }

/// Zurückwischen vom linken Rand.
pub enum Back { Begin, Commit, Cancel }

pub struct Wall { pub area: gtk::DrawingArea, state: RefCell<State>, tap: Box<dyn Fn(Vec<Item>, usize)>, back: RefCell<Option<Box<dyn Fn(Back)>>> }

pub fn rounded(c: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    c.new_path();
    c.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    c.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    c.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    c.arc(x + r, y + r, r, PI, PI + FRAC_PI_2);
    c.close_path();
}

fn rgb(c: &cairo::Context, v: (f64, f64, f64)) { c.set_source_rgb(v.0, v.1, v.2); }

impl Wall {
    pub fn new(tap: impl Fn(Vec<Item>, usize) + 'static) -> Rc<Self> {
        let area = gtk::DrawingArea::new();
        area.set_hexpand(true);
        area.set_vexpand(true);
        let w = Rc::new(Wall { area, state: RefCell::default(), tap: Box::new(tap), back: RefCell::new(None) });
        w.area.connect_size_allocate(glib::clone!(@weak w => move |_, a| w.resize(a.width() as f64, a.height() as f64)));
        w.area.connect_draw(glib::clone!(@weak w => @default-return glib::Propagation::Proceed, move |_, c| { w.draw(c); glib::Propagation::Stop }));
        w.gestures();
        w
    }

    pub fn on_back(&self, f: impl Fn(Back) + 'static) { *self.back.borrow_mut() = Some(Box::new(f)); }
    pub fn set_deep(&self, deep: bool) { self.state.borrow_mut().deep = deep; }
    fn tell(&self, b: Back) { if let Some(f) = self.back.borrow().as_ref() { f(b) } }

    /// Vor dem Wechsel der Liste rufen: hält das jetzige Bild fest und schiebt es danach weg.
    pub fn slide(self: &Rc<Self>, push: bool) {
        if !gtk::Settings::default().map_or(true, |s| s.is_gtk_enable_animations()) || !self.area.is_mapped() { return; }
        let w = self.state.borrow().size.0;
        if self.freeze(push) { if let Some(l) = &mut self.state.borrow_mut().slide { l.spring = Some(Spring::new(0.0, 0.0, w, 1.0, 0.35)); } self.animate(); }
    }

    fn freeze(self: &Rc<Self>, push: bool) -> bool {
        let mut s = self.state.borrow_mut();
        s.slide = None;
        let Ok(old) = cairo::ImageSurface::create(cairo::Format::Rgb24, s.size.0 as i32, s.size.1 as i32) else { return false };
        let Ok(c) = cairo::Context::new(&old) else { return false };
        self.paint(&mut s, &c);
        drop(c);
        s.slide = Some(Slide { old, pos: 0.0, push, spring: None });
        true
    }

    pub fn set_plex(&self, p: Plex) { self.state.borrow_mut().plex = Some(p); }

    /// Zeigt eine neue Liste ab der Stelle `y`.
    pub fn set(self: &Rc<Self>, sections: Vec<Section>, y: f64) {
        {
            let mut s = self.state.borrow_mut();
            s.round = s.round.wrapping_add(1);
            s.sections = sections;
            s.done.clear();
            s.busy.clear();
            s.pressed = None;
            s.ghosts = false;
            s.glide = Glide::default();
        }
        self.layout(None);
        { let mut s = self.state.borrow_mut(); s.glide.pos = y.clamp(0.0, s.glide.max); }
        self.fetch();
        self.area.queue_draw();
    }

    /// Ersetzt die Daten derselben Liste, ohne dass sich etwas bewegt.
    pub fn refresh(self: &Rc<Self>, sections: Vec<Section>) {
        let same = { let s = self.state.borrow(); s.sections.len() == sections.len() && s.sections.iter().zip(&sections).all(|(a, b)| a.items == b.items) };
        if !same { let y = self.position(); self.set(sections, y); }
    }

    /// Hängt weitere Einträge an die letzte Gruppe.
    pub fn append(self: &Rc<Self>, more: Vec<Item>) {
        if let Some(l) = self.state.borrow_mut().sections.last_mut() { l.items.extend(more); }
        let before = self.state.borrow().letters.is_empty();
        self.layout(None);
        // Mit dem Register werden die Karten schmaler
        if before && !self.state.borrow().letters.is_empty() { self.state.borrow_mut().done.clear(); }
        self.fetch();
        self.area.queue_draw();
    }

    /// Leere Karten, bis die Liste da ist.
    pub fn ghosts(self: &Rc<Self>) { self.set(Vec::new(), 0.0); self.state.borrow_mut().ghosts = true; }

    pub fn position(&self) -> f64 { self.state.borrow().glide.pos.max(0.0) }
    pub fn sections(&self) -> Vec<Section> { self.state.borrow().sections.clone() }

    fn resize(self: &Rc<Self>, w: f64, h: f64) {
        let old = self.state.borrow().size;
        if old == (w, h) { return; }
        // Beim Drehen bleibt oben stehen, was oben stand.
        let anchor = { let s = self.state.borrow(); s.cells.iter().find(|c| c.y + c.h > s.glide.pos).map(|c| (c.what, s.glide.pos - c.y)) };
        self.state.borrow_mut().size = (w, h);
        if old.0 != w { let mut s = self.state.borrow_mut(); s.done.clear(); }
        self.layout(anchor.filter(|_| old.0 != w));
        self.fetch();
    }

    fn layout(&self, anchor: Option<(What, f64)>) {
        let mut s = self.state.borrow_mut();
        let (cells, height) = arrange(&s.sections, s.size.0.max(320.0));
        s.letters = index(&s.sections);
        s.strip = None;
        s.cells = cells;
        s.glide.max = (height - s.size.1).max(0.0);
        if let Some((what, off)) = anchor {
            if let Some(c) = s.cells.iter().find(|c| c.what == what) { let y = c.y + off; s.glide.pos = y; }
        }
        s.glide.pos = s.glide.pos.clamp(0.0, s.glide.max);
    }

    fn draw(self: &Rc<Self>, c: &cairo::Context) {
        let mut s = self.state.borrow_mut();
        let Some(l) = s.slide.take() else { return self.paint(&mut s, c) };
        let (w, h) = s.size;
        let part = (l.pos / w).clamp(0.0, 1.0);
        // Die untere Ebene bewegt sich langsamer mit und liegt im Schatten der oberen.
        let (under, over) = if l.push { (-0.3 * l.pos, w - l.pos) } else { (-0.3 * (w - l.pos), l.pos) };
        let shade = 0.35 * if l.push { part } else { 1.0 - part };
        let live = |s: &mut State, x: f64| { let _ = c.save(); c.translate(x.round(), 0.0); c.rectangle(0.0, 0.0, w, h); c.clip(); self.paint(s, c); let _ = c.restore(); };
        let old = |x: f64| { let _ = c.set_source_surface(&l.old, x.round(), 0.0); let _ = c.paint(); };
        if l.push { old(under) } else { live(&mut s, under) }
        c.set_source_rgba(0.0, 0.0, 0.0, shade);
        c.rectangle(0.0, 0.0, over.max(0.0), h);
        let _ = c.fill();
        if l.push { live(&mut s, over) } else { old(over) }
        s.slide = Some(l);
    }

    fn paint(self: &Rc<Self>, s: &mut State, c: &cairo::Context) {
        rgb(c, BACK);
        let _ = c.paint();
        if s.ghosts {
            let fake = Section { items: vec![Item::default(); 24], ..Default::default() };
            for z in arrange(&[fake], s.size.0).0 { rgb(c, CARD); rounded(c, z.x, z.y, z.w, z.h - TEXT, 10.0); let _ = c.fill(); }
            return;
        }
        let (top, bottom) = (s.glide.pos, s.glide.pos + s.size.1);
        let mut fresh = 0;
        let mut again = false;
        for (i, z) in s.cells.iter().enumerate() {
            if z.y + z.h < top { continue; }
            if z.y > bottom { break; }
            let y = (z.y - top).round();
            if !s.done.contains_key(&i) {
                // Höchstens vier neue Karten je Bild, damit nichts stockt.
                if fresh < 4 { if let Some(p) = self.render(s, i) { s.done.insert(i, p); fresh += 1; } } else { again = true; }
            }
            match s.done.get(&i) {
                Some(p) => { let _ = c.set_source_surface(p, z.x, y); let _ = c.paint(); }
                None => { rgb(c, CARD); rounded(c, z.x, y, z.w, z.h - if matches!(z.what, What::Card(..)) { TEXT } else { 0.0 }, 10.0); let _ = c.fill(); }
            }
            if s.pressed == Some(i) {
                c.set_source_rgba(1.0, 1.0, 1.0, 0.18);
                rounded(c, z.x, y, z.w, z.h - if matches!(z.what, What::Card(..)) { TEXT } else { 0.0 }, 10.0);
                let _ = c.fill();
            }
        }
        self.letters(s, c);
        if again { glib::idle_add_local_once(glib::clone!(@weak self as w => move || w.area.queue_draw())); }
    }

    /// Register am rechten Rand.
    fn letters(&self, s: &mut State, c: &cairo::Context) {
        if s.letters.is_empty() { return; }
        let step = (s.size.1 / s.letters.len() as f64).min(34.0);
        let from = (s.size.1 - step * s.letters.len() as f64) / 2.0;
        let now = s.cells.iter().find(|z| z.y + z.h > s.glide.pos).map_or(0, |z| match z.what { What::Card(_, i) => i, _ => 0 });
        let here = s.letters.iter().rposition(|l| l.1 <= now).unwrap_or(0);
        if !s.strip.as_ref().is_some_and(|(h, p)| *h == here && p.height() == s.size.1 as i32) {
            let Ok(p) = cairo::ImageSurface::create(cairo::Format::Rgb24, LETTERS as i32, s.size.1 as i32) else { return };
            let Ok(q) = cairo::Context::new(&p) else { return };
            rgb(&q, BACK);
            let _ = q.paint();
            self.strip(s, &q, step, from, here);
            drop(q);
            s.strip = Some((here, p));
        }
        if let Some((_, p)) = &s.strip { let _ = c.set_source_surface(p, s.size.0 - LETTERS, 0.0); let _ = c.paint(); }
    }

    fn strip(&self, s: &State, c: &cairo::Context, step: f64, from: f64, here: usize) {
        for (k, (l, _)) in s.letters.iter().enumerate() {
            let t = self.text(&l.to_string(), if step < 22.0 { 12.0 } else { 14.0 }, k == here, LETTERS, false);
            let (w, h) = t.pixel_size();
            let class = if k == here { "here" } else { "sub" };
            self.show(c, &t, class, LETTERS / 2.0 - w as f64 / 2.0 - 2.0, from + step * k as f64 + (step - h as f64) / 2.0);
        }
    }

    fn text(&self, t: &str, px: f64, bold: bool, width: f64, cut: bool) -> pango::Layout {
        let l = self.area.create_pango_layout(Some(t));
        let mut f = pango::FontDescription::from_string("Inter");
        f.set_absolute_size(px * pango::SCALE as f64);
        if bold { f.set_weight(pango::Weight::Semibold); }
        l.set_font_description(Some(&f));
        if cut { l.set_width((width * pango::SCALE as f64) as i32); l.set_ellipsize(pango::EllipsizeMode::End); l.set_height(-1); }
        l
    }

    fn show(&self, c: &cairo::Context, l: &pango::Layout, class: &str, x: f64, y: f64) {
        let sc = self.area.style_context();
        sc.save();
        sc.add_class(class);
        gtk::render_layout(&sc, c, x, y, l);
        sc.restore();
    }

    /// Malt eine Zelle einmal fertig.
    fn render(&self, s: &State, i: usize) -> Option<cairo::ImageSurface> {
        let z = s.cells[i];
        let p = cairo::ImageSurface::create(cairo::Format::Rgb24, z.w as i32, z.h as i32).ok()?;
        let c = cairo::Context::new(&p).ok()?;
        rgb(&c, BACK);
        c.paint().ok()?;
        match z.what {
            What::Head(n) => { let t = self.text(&s.sections[n].title, 21.0, true, z.w, true); self.show(&c, &t, "title", 0.0, 8.0); }
            What::Button(n, k) => {
                rgb(&c, CARD);
                rounded(&c, 0.0, 0.0, z.w, z.h, 14.0);
                c.fill().ok()?;
                let t = self.text(&s.sections[n].items[k].title, 17.0, true, z.w - 20.0, true);
                t.set_alignment(pango::Alignment::Center);
                self.show(&c, &t, "title", 10.0, (z.h - t.pixel_size().1 as f64) / 2.0);
            }
            What::Row(n, k) => {
                let it = &s.sections[n].items[k];
                rgb(&c, CARD);
                rounded(&c, 0.0, 0.0, z.w, z.h, 12.0);
                c.fill().ok()?;
                let time = if it.duration > 0 && it.kind == "track" { crate::player::clock(it.duration) } else { String::new() };
                let r = self.text(&time, 15.0, false, 80.0, false);
                let rw = r.pixel_size().0 as f64;
                self.show(&c, &r, "sub", z.w - 16.0 - rw, (z.h - r.pixel_size().1 as f64) / 2.0);
                let room = z.w - 48.0 - rw;
                let t = self.text(&it.title, 17.0, true, room, true);
                let sub = if it.kind == "track" { "" } else { &it.sub };
                let u = self.text(sub, 14.0, false, room, true);
                let (th, uh) = (t.pixel_size().1 as f64, if sub.is_empty() { 0.0 } else { u.pixel_size().1 as f64 });
                self.show(&c, &t, "title", 16.0, (z.h - th - uh) / 2.0);
                if uh > 0.0 { self.show(&c, &u, "sub", 16.0, (z.h - th - uh) / 2.0 + th); }
            }
            What::Card(n, k) => {
                let it = &s.sections[n].items[k];
                let h = z.h - TEXT;
                rounded(&c, 0.0, 0.0, z.w, h, 10.0);
                c.save().ok()?;
                c.clip();
                rgb(&c, CARD);
                c.paint().ok()?;
                if let Some(q) = s.posters.get(&it.thumb) {
                    let (pw, ph) = (q.width() as f64, q.height() as f64);
                    let f = (z.w / pw).max(h / ph);
                    if (f - 1.0).abs() > 0.01 { c.scale(f, f); }
                    c.set_source_surface(q, ((z.w / f - pw) / 2.0).round(), ((h / f - ph) / 2.0).round()).ok()?;
                    c.paint().ok()?;
                }
                c.restore().ok()?;
                // Angefangenes: wie weit man ist
                if it.offset > 0 && it.duration > 0 {
                    let part = (it.offset as f64 / it.duration as f64).clamp(0.02, 1.0);
                    for (w, col) in [(1.0, (0.0, 0.0, 0.0)), (part, (0.353, 0.663, 1.0))] {
                        rgb(&c, col);
                        rounded(&c, 8.0, h - 13.0, (z.w - 16.0) * w, 5.0, 2.5);
                        c.fill().ok()?;
                    }
                }
                let t = self.text(&it.title, 15.0, true, z.w, true);
                self.show(&c, &t, "title", 1.0, h + 6.0);
                if !it.sub.is_empty() { let u = self.text(&it.sub, 13.0, false, z.w, true); self.show(&c, &u, "sub", 1.0, h + 26.0); }
            }
        }
        drop(c);
        Some(p)
    }

    /// Holt die Plakate, die zu sehen sind oder gleich kommen, und vergisst weit entfernte.
    fn fetch(self: &Rc<Self>) {
        let mut jobs = Vec::new();
        {
            let mut s = self.state.borrow_mut();
            let s = &mut *s;
            let (top, h) = (s.glide.pos, s.size.1);
            if h <= 1.0 { return; }
            let near = |z: &Cell, screens: f64| z.y + z.h > top - h * screens && z.y < top + h * (1.0 + screens);
            let cells = &s.cells;
            s.done.retain(|i, _| cells.get(*i).is_some_and(|z| near(z, 1.5)));
            // Rund 15 MB dürfen liegen bleiben, erst dann fliegt hinaus, was nicht in der Nähe ist.
            if s.posters.len() > 90 {
                let keep: HashSet<&str> = cells.iter().filter(|z| near(z, 1.5)).filter_map(|z| match z.what { What::Card(n, k) => Some(s.sections[n].items[k].thumb.as_str()), _ => None }).collect();
                s.posters.retain(|t, _| keep.contains(t.as_str()));
            }
            let have = |z: &Cell| match z.what { What::Card(n, k) => s.posters.contains_key(&s.sections[n].items[k].thumb), _ => true };
            // Schnell vorbeirauschende Reihen gar nicht erst laden.
            if s.glide.vel.abs() > 2500.0 { return; }
            let Some(plex) = s.plex.clone() else { return };
            let mut want: Vec<(f64, usize)> = s.cells.iter().enumerate()
                .filter(|(i, z)| near(z, 1.0) && !have(z) && !s.busy.contains(i))
                .map(|(i, z)| ((z.y + z.h / 2.0 - top - h / 2.0).abs(), i)).collect();
            want.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            for (_, i) in want {
                if s.busy.len() >= LOADS { break; }
                let What::Card(n, k) = s.cells[i].what else { continue };
                let thumb = s.sections[n].items[k].thumb.clone();
                if thumb.is_empty() { continue; }
                s.busy.insert(i);
                jobs.push((i, thumb, s.cells[i].w as i32, (s.cells[i].h - TEXT) as i32, plex.clone(), s.round));
            }
        }
        for (i, thumb, pw, ph, plex, round) in jobs {
            glib::MainContext::default().spawn_local(glib::clone!(@strong self as w => async move {
                let picture = match plex.poster(&thumb, pw, ph).await {
                    Ok(data) => gio::spawn_blocking(move || jpeg::decode(&data)).await.ok().flatten(),
                    Err(_) => None,
                };
                {
                    let mut s = w.state.borrow_mut();
                    if s.round != round { return; }
                    if let Some(q) = picture.and_then(|p| cairo::ImageSurface::create_for_data(p.data, cairo::Format::Rgb24, p.w, p.h, p.w * 4).ok()) {
                        s.busy.remove(&i);
                        s.posters.insert(thumb, q);
                        s.done.remove(&i);
                    } else {
                        // Ohne Bild bleibt die leere Karte; später noch einmal versuchen.
                        glib::timeout_add_local_once(Duration::from_secs(8), glib::clone!(@weak w => move || { let mut s = w.state.borrow_mut(); if s.round == round { s.busy.remove(&i); } }));
                    }
                }
                w.area.queue_draw();
                w.fetch();
            }));
        }
    }

    fn hit(&self, x: f64, y: f64) -> Option<usize> {
        let s = self.state.borrow();
        let y = y + s.glide.pos;
        s.cells.iter().position(|z| !matches!(z.what, What::Head(_)) && x >= z.x && x < z.x + z.w && y >= z.y && y < z.y + z.h)
    }

    /// Springt über das Register zu einem Buchstaben.
    fn jump(self: &Rc<Self>, y: f64) {
        {
            let mut s = self.state.borrow_mut();
            let n = s.letters.len();
            if n == 0 { return; } // ein zweiter Finger hat inzwischen die Ebene gewechselt
            let step = (s.size.1 / n as f64).min(34.0);
            let k = ((y - (s.size.1 - step * n as f64) / 2.0) / step).floor().clamp(0.0, n as f64 - 1.0) as usize;
            let first = s.letters[k].1;
            let to = s.cells.iter().find(|z| z.what == What::Card(0, first)).map_or(0.0, |z| z.y - 12.0);
            s.glide.stop();
            s.glide.pos = to.clamp(0.0, s.glide.max);
        }
        self.area.queue_draw();
        self.fetch();
    }

    fn animate(self: &Rc<Self>) {
        if std::mem::replace(&mut self.state.borrow_mut().ticking, true) { return; }
        let last = std::cell::Cell::new(None::<i64>);
        self.area.add_tick_callback(glib::clone!(@weak self as w => @default-return glib::ControlFlow::Break, move |_, clock| {
            let now = clock.frame_time();
            let dt = last.replace(Some(now)).map_or(1.0 / 60.0, |l| (now - l) as f64 / 1e6);
            let mut cancelled = false;
            let done = {
                let mut s = w.state.borrow_mut();
                // Ein Bild kann lange dauern, wenn gerade eine neue Ebene entsteht: nicht springen.
                let moving = if let Some((l, p)) = s.slide.as_mut().and_then(|l| { let p = l.spring.as_mut()?.step(dt.min(0.034)); Some((l, p)) }) {
                    let spring = l.spring.unwrap_or(Spring::new(0.0, 0.0, 0.0, 1.0, 1.0));
                    l.pos = spring.pos.max(0.0);
                    if p { cancelled = spring.target == 0.0; s.slide = None; }
                    !p
                } else { false };
                let still = !s.ticking || s.glide.step(dt);
                if still && !moving { s.ticking = false; }
                still && !moving
            };
            if cancelled { w.tell(Back::Cancel); }
            w.area.queue_draw();
            w.fetch();
            if done { glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
        }));
    }

    fn gestures(self: &Rc<Self>) {
        #[derive(Clone, Copy, PartialEq)]
        enum Mode { Idle, Press, Caught, Scroll, Letters, Edge }
        let g = gtk::GestureDrag::new(&self.area);
        let mode = Rc::new(std::cell::Cell::new(Mode::Idle));
        let grab = Rc::new(std::cell::Cell::new(0.0));
        let track = Rc::new(RefCell::new(Vec::<(u32, f64)>::new()));
        let side = Rc::new(RefCell::new(Vec::<(u32, f64)>::new()));
        fn time(g: &gtk::GestureDrag) -> u32 { g.last_event(g.current_sequence().as_ref()).map_or(0, |e| e.time()) }
        g.connect_drag_begin(glib::clone!(@weak self as w, @strong mode, @strong track, @strong side => move |g, x, y| {
            // Mitten im Wechsel berührt: gleich ans Ziel, die neue Ebene nimmt den Finger an.
            let finish = w.state.borrow_mut().slide.take().and_then(|l| l.spring).is_some_and(|s| s.target == 0.0);
            if finish { w.tell(Back::Cancel); }
            side.borrow_mut().clear();
            let moving = { let mut s = w.state.borrow_mut(); let m = s.ticking && s.glide.vel.abs() > 30.0; s.glide.stop(); s.ticking = false; m };
            track.borrow_mut().clear();
            track.borrow_mut().push((time(g), y));
            let letters = { let s = w.state.borrow(); !s.letters.is_empty() && x > s.size.0 - LETTERS };
            if letters { mode.set(Mode::Letters); return w.jump(y); }
            // Wer nur die laufende Bewegung anhält, will nichts öffnen.
            mode.set(if moving { Mode::Caught } else { Mode::Press });
            let hit = if moving { None } else { w.hit(x, y) };
            w.state.borrow_mut().pressed = None;
            if hit.is_some() {
                // Kurz warten, damit beim Rollen nichts aufblitzt.
                glib::timeout_add_local_once(Duration::from_millis(45), glib::clone!(@weak w, @strong mode => move || {
                    if mode.get() == Mode::Press { w.state.borrow_mut().pressed = hit; w.area.queue_draw(); }
                }));
            }
        }));
        g.connect_drag_update(glib::clone!(@weak self as w, @strong mode, @strong track, @strong grab, @strong side => move |g, dx, dy| {
            let Some((x0, y0)) = g.start_point() else { return };
            { let mut t = side.borrow_mut(); t.push((time(g), x0 + dx)); if t.len() > 6 { t.remove(0); } }
            // Vom linken Rand nach rechts: Die vorige Ebene kommt unter dem Finger hervor.
            if matches!(mode.get(), Mode::Press | Mode::Caught) && x0 < 28.0 && dx > 10.0 && dx > dy.abs() * 1.3 && w.state.borrow().deep {
                w.state.borrow_mut().pressed = None;
                if w.freeze(false) { mode.set(Mode::Edge); grab.set(dx); w.tell(Back::Begin); }
            }
            match mode.get() {
                Mode::Edge => {
                    { let mut s = w.state.borrow_mut(); let width = s.size.0; if let Some(l) = &mut s.slide { l.pos = (dx - grab.get()).clamp(0.0, width); } }
                    return w.area.queue_draw();
                }
                Mode::Letters => return w.jump(y0 + dy),
                Mode::Idle => return,
                Mode::Press | Mode::Caught => {
                    if dy.abs() < 10.0 { return; }
                    mode.set(Mode::Scroll);
                    let mut s = w.state.borrow_mut();
                    s.pressed = None;
                    grab.set(s.glide.pos + dy);
                }
                Mode::Scroll => {}
            }
            { let mut t = track.borrow_mut(); t.push((time(g), y0 + dy)); if t.len() > 6 { t.remove(0); } }
            { let mut s = w.state.borrow_mut(); let h = s.size.1; s.glide.drag(grab.get() - dy, h); }
            w.area.queue_draw();
            w.fetch();
        }));
        g.connect_drag_end(glib::clone!(@weak self as w, @strong mode => move |g, dx, dy| {
            match mode.replace(Mode::Idle) {
                Mode::Edge => {
                    let v = velocity(&side.borrow(), time(g));
                    let go = {
                        let mut s = w.state.borrow_mut();
                        let width = s.size.0;
                        let Some(l) = &mut s.slide else { return };
                        let go = l.pos + project(v) > width / 2.0;
                        l.spring = Some(Spring::new(l.pos, v, if go { width } else { 0.0 }, 1.0, 0.35));
                        go
                    };
                    if go { w.tell(Back::Commit); }
                    w.animate();
                }
                Mode::Scroll => {
                    let v = -velocity(&track.borrow(), time(g));
                    w.state.borrow_mut().glide.vel = v.clamp(-9000.0, 9000.0);
                    w.animate();
                }
                Mode::Press => {
                    let Some((x0, y0)) = g.start_point() else { return };
                    let was = w.state.borrow_mut().pressed.take();
                    let hit = w.hit(x0 + dx, y0 + dy);
                    w.area.queue_draw();
                    // Kurze Tipps enden, bevor die Karte aufleuchtet.
                    let quick = track.borrow().first().is_some_and(|f| time(g).wrapping_sub(f.0) < 45);
                    let Some(i) = hit.filter(|h| was == Some(*h) || was.is_none() && quick) else { return };
                    let open = { let s = w.state.borrow(); match s.cells[i].what { What::Card(n, k) | What::Row(n, k) | What::Button(n, k) => Some((s.sections[n].items.clone(), k)), _ => None } };
                    if let Some((items, k)) = open { glib::idle_add_local_once(move || (w.tap)(items, k)); }
                }
                // Angehalten, aber noch jenseits des Endes: zurückfedern
                Mode::Caught => w.animate(),
                _ => {}
            }
        }));
        // GTK-Gesten leben nur so lange wie ihre Referenz.
        unsafe { self.area.set_data("kiesel-drag", g) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn films(n: usize) -> Vec<Item> {
        (0..n).map(|i| Item { kind: "movie".into(), letter: char::from(b'A' + (i * 26 / n) as u8), title: i.to_string(), ..Default::default() }).collect()
    }

    #[test]
    fn arrangement() {
        for width in [768.0, 1024.0] {
            let secs = [Section { title: "Weiter".into(), items: films(7), look: Look::Posters }, Section { title: "Listen".into(), items: films(3), look: Look::Rows }, Section { items: films(5), look: Look::Buttons, ..Default::default() }];
            let (cells, height) = arrange(&secs, width);
            assert_eq!(cells.len(), 17);
            assert!(cells.windows(2).all(|w| w[0].y <= w[1].y), "von oben nach unten");
            assert!(cells.iter().all(|c| c.x >= EDGE && c.x + c.w <= width - EDGE + 0.1 && c.y + c.h <= height));
            // nichts überlappt
            for (i, a) in cells.iter().enumerate() { for b in &cells[i + 1..] { assert!(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y); } }
        }
    }

    #[test]
    fn register() {
        assert!(index(&[Section { items: films(59), ..Default::default() }]).is_empty());
        let mut items = films(260);
        items[100].letter = 'B'; // Ausreisser
        let l = index(&[Section { items, ..Default::default() }]);
        assert_eq!((l.len(), l[0], l[25].0), (26, ('A', 0), 'Z'));
        let secs = [Section { items: films(260), ..Default::default() }];
        assert!(arrange(&secs, 768.0).0.iter().all(|c| c.x + c.w <= 768.0 - LETTERS));
    }
}
