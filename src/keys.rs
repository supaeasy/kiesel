//! Deutsche Bildschirmtastatur. Liegt über dem Inhalt, statt ihn neu anzuordnen, und reagiert beim Berühren.

use crate::spring::Spring;
use gtk::{cairo, gdk, glib, pango, prelude::*};
use std::{cell::{Cell, RefCell}, rc::Rc, time::{Duration, Instant}};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Text, Address, Number, Password }

/// Was beim angesprochenen Feld ankommt.
#[derive(Clone, PartialEq, Debug)]
pub enum Input { Text(String), Back, Enter }

#[derive(Clone, Copy, PartialEq, Debug)]
enum Key { Char(char), Shift, Back, Layer(u8), Space, Enter, Hide }

#[derive(Clone, Copy, Debug)]
struct Place { x: f64, y: f64, w: f64, h: f64, key: Key }

/// Freier Streifen über den Tasten für die Vorschau der obersten Reihe.
const ABOVE: f64 = 70.0;
const EDGE: f64 = 5.0;
const HOLD: Duration = Duration::from_millis(380);

/// Reihen einer Ebene: Tasten mit ihrer Breite in Tastenbreiten.
fn rows(layer: u8, kind: Kind) -> Vec<Vec<(Key, f64)>> {
    let chars = |s: &str| s.chars().map(|c| (Key::Char(c), 1.0)).collect::<Vec<_>>();
    let mut out = match layer {
        0 => vec![chars("qwertzuiopü"), chars("asdfghjklöä"), chars("yxcvbnmß")],
        1 => vec![chars("1234567890'"), chars("-/:;()€&@\"!"), chars(".,?+*#%=")],
        _ => vec![chars("[]{}<>|\\~^_"), chars("$£¥§°•„“‚‘…"), chars(".,?!«»–=")],
    };
    let side = match layer { 0 => Key::Shift, 1 => Key::Layer(2), _ => Key::Layer(1) };
    out[2].insert(0, (side, 1.5));
    out[2].push((Key::Back, 1.5));
    let mut last = vec![(Key::Layer(if layer == 0 { 1 } else { 0 }), 1.5), (Key::Hide, 1.0)];
    // Bei Adressen sind Schrägstrich und Punkt wichtiger als eine breite Leertaste.
    if kind == Kind::Address { last.extend([(Key::Char('/'), 1.0), (Key::Char('-'), 1.0), (Key::Space, 3.0), (Key::Char('.'), 1.0)]); }
    else { last.extend([(Key::Char(','), 1.0), (Key::Space, 5.0), (Key::Char('.'), 1.0)]); }
    let used: f64 = last.iter().map(|k| k.1).sum();
    last.push((Key::Enter, 11.0 - used));
    out.push(last);
    out
}

fn places(layer: u8, kind: Kind, w: f64, h: f64) -> Vec<Place> {
    let (unit, high) = ((w - 2.0 * EDGE) / 11.0, (h - 8.0) / 4.0);
    let mut out = Vec::new();
    for (r, row) in rows(layer, kind).iter().enumerate() {
        let mut x = EDGE + (11.0 - row.iter().map(|k| k.1).sum::<f64>()) * unit / 2.0;
        for (key, n) in row {
            out.push(Place { x: x + 3.0, y: ABOVE + 6.0 + r as f64 * high + 3.0, w: n * unit - 6.0, h: high - 7.0, key: *key });
            x += n * unit;
        }
    }
    out
}

/// Beim Halten angeboten.
fn more(c: char) -> &'static str {
    match c {
        'a' => "àáâæ", 'e' => "éèêë", 'i' => "îïíì", 'o' => "ôóòœ", 'u' => "ûúù", 'c' => "ç", 'n' => "ñ", 's' => "ßš", 'z' => "ž",
        '-' => "–—", '.' => "…:?!", ',' => ";", '\'' => "’`", '"' => "„“", '/' => "\\", '€' => "$£", _ => "",
    }
}

fn upper(c: char) -> String { if c == 'ß' { "ẞ".into() } else { c.to_uppercase().collect() } }

/// Die Taste, die dem Punkt am nächsten liegt: Zwischenräume gehören der Nachbartaste.
fn nearest(places: &[Place], x: f64, y: f64) -> Option<usize> {
    if y < ABOVE - 12.0 { return None; }
    let far = |p: &Place| { let (dx, dy) = ((p.x - x).max(x - p.x - p.w).max(0.0), (p.y - y).max(y - p.y - p.h).max(0.0)); dx * dx + dy * dy };
    (0..places.len()).min_by(|a, b| far(&places[*a]).total_cmp(&far(&places[*b])))
}

#[derive(Clone, Copy, PartialEq)]
enum Shift { Off, Once, Lock }

struct Touch { id: usize, at: usize, choice: Option<usize>, held: bool }

struct State { layer: u8, kind: Kind, shift: Shift, shifted: Instant, spaced: Option<Instant>, places: Vec<Place>, size: (f64, f64), touch: Option<Touch>, face: Option<cairo::ImageSurface> }

pub struct Keyboard {
    pub area: gtk::DrawingArea,
    overlay: gtk::Overlay,
    state: RefCell<State>,
    pos: Cell<f64>, // so weit ragt sie herein
    spring: RefCell<Option<Spring>>,
    ticking: Cell<bool>,
    press: Cell<u32>, // jede Berührung macht ältere Wecker ungültig
    send: Box<dyn Fn(Input)>,
    settled: RefCell<Option<Box<dyn Fn(i32)>>>,
}

fn rounded(c: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    use std::f64::consts::{FRAC_PI_2, PI};
    c.new_path();
    c.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    c.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    c.arc(x + r, y + h - r, r, FRAC_PI_2, PI);
    c.arc(x + r, y + r, r, PI, PI + FRAC_PI_2);
    c.close_path();
}

impl Keyboard {
    /// Muss als letzte Schicht ins Overlay, damit auch das Kontrollblatt darunter liegt.
    pub fn new(overlay: &gtk::Overlay, send: impl Fn(Input) + 'static) -> Rc<Self> {
        let area = gtk::DrawingArea::new();
        area.set_no_show_all(true);
        area.set_can_focus(false);
        area.add_events(gdk::EventMask::TOUCH_MASK | gdk::EventMask::BUTTON_PRESS_MASK | gdk::EventMask::BUTTON_RELEASE_MASK | gdk::EventMask::BUTTON1_MOTION_MASK);
        overlay.add_overlay(&area);
        let k = Rc::new(Keyboard {
            area, overlay: overlay.clone(),
            state: RefCell::new(State { layer: 0, kind: Kind::Text, shift: Shift::Off, shifted: Instant::now(), spaced: None, places: Vec::new(), size: (0.0, 0.0), touch: None, face: None }),
            pos: Cell::new(0.0), spring: RefCell::new(None), ticking: Cell::new(false), press: Cell::new(0), send: Box::new(send), settled: RefCell::new(None),
        });
        overlay.connect_get_child_position(glib::clone!(@weak k => @default-return None, move |o, w| {
            if w != k.area.upcast_ref::<gtk::Widget>() { return None; }
            let h = k.height() + ABOVE;
            Some(gdk::Rectangle::new(0, (o.allocated_height() as f64 - k.pos.get()  - ABOVE) as i32, o.allocated_width(), h as i32))
        }));
        k.area.connect_draw(glib::clone!(@weak k => @default-return glib::Propagation::Proceed, move |_, c| { k.draw(c); glib::Propagation::Stop }));
        k.area.connect_size_allocate(glib::clone!(@weak k => move |a, r| {
            { let mut s = k.state.borrow_mut(); let size = (r.width() as f64, r.height() as f64 - ABOVE); if s.size != size { s.size = size; k.rebuild(&mut s); } }
            // Der Streifen für die Vorschau lässt Berührungen durch.
            let r = cairo::Region::create_rectangle(&cairo::RectangleInt::new(0, ABOVE as i32 - 12, r.width(), r.height()));
            a.input_shape_combine_region(Some(&r));
        }));
        k.area.connect_touch_event(glib::clone!(@weak k => @default-return glib::Propagation::Stop, move |_, e| {
            let id = e.event_sequence().map_or(0, |s| glib::translate::ToGlibPtr::<*const gdk::ffi::GdkEventSequence>::to_glib_none(&s).0 as usize);
            if let Some((x, y)) = e.coords() {
                match e.event_type() {
                    gdk::EventType::TouchBegin => k.down(id, x, y),
                    gdk::EventType::TouchUpdate => k.motion(id, x, y),
                    gdk::EventType::TouchEnd => k.up(id),
                    _ => k.cancel(),
                }
            }
            glib::Propagation::Stop
        }));
        k.area.connect_button_press_event(glib::clone!(@weak k => @default-return glib::Propagation::Stop, move |_, e| { let (x, y) = e.position(); k.down(1, x, y); glib::Propagation::Stop }));
        k.area.connect_motion_notify_event(glib::clone!(@weak k => @default-return glib::Propagation::Stop, move |_, e| { let (x, y) = e.position(); k.motion(1, x, y); glib::Propagation::Stop }));
        k.area.connect_button_release_event(glib::clone!(@weak k => @default-return glib::Propagation::Stop, move |_, _| { k.up(1); glib::Propagation::Stop }));
        k
    }

    /// Meldet nach der Bewegung, wie hoch die Tastatur den Inhalt verdeckt.
    pub fn on_settled(&self, f: impl Fn(i32) + 'static) { *self.settled.borrow_mut() = Some(Box::new(f)); }

    fn height(&self) -> f64 { if self.overlay.allocated_width() > self.overlay.allocated_height() { 256.0 } else { 292.0 } }

    pub fn show(self: &Rc<Self>, kind: Kind) {
        {
            let mut s = self.state.borrow_mut();
            let fresh = self.pos.get() == 0.0;
            if s.kind != kind || fresh { s.kind = kind; s.layer = (kind == Kind::Number) as u8; s.shift = Shift::Off; self.rebuild(&mut s); }
        }
        self.area.show();
        self.go(self.height());
    }

    pub fn hide(self: &Rc<Self>) {
        if self.pos.get() <= 0.0 && self.spring.borrow().is_none() { return; }
        // Der Inhalt bekommt seinen Platz sofort zurück, sonst käme beim Wegfahren eine Lücke zum Vorschein.
        if let Some(f) = self.settled.borrow().as_ref() { f(0) }
        self.cancel();
        self.go(0.0);
    }

    fn go(self: &Rc<Self>, target: f64) {
        if self.pos.get() == target && self.spring.borrow().is_none() { return; }
        let vel = self.spring.borrow().map_or(0.0, |s| s.vel);
        if !gtk::Settings::default().map_or(true, |s| s.is_gtk_enable_animations()) { return self.rest(target); }
        *self.spring.borrow_mut() = Some(Spring::new(self.pos.get(), vel, target, 1.0, 0.3));
        if self.ticking.replace(true) { return; }
        let last = Cell::new(None::<i64>);
        self.overlay.add_tick_callback(glib::clone!(@weak self as k => @default-return glib::ControlFlow::Break, move |_, clock| {
            let now = clock.frame_time();
            let dt = last.replace(Some(now)).map_or(1.0 / 60.0, |l| (now - l) as f64 / 1e6);
            let Some((done, s)) = k.spring.borrow_mut().as_mut().map(|s| (s.step(dt), *s)) else { k.ticking.set(false); return glib::ControlFlow::Break };
            k.pos.set(s.pos.max(0.0));
            k.overlay.queue_allocate();
            if !done { return glib::ControlFlow::Continue; }
            k.ticking.set(false);
            k.rest(s.target);
            glib::ControlFlow::Break
        }));
    }

    fn rest(&self, target: f64) {
        *self.spring.borrow_mut() = None;
        self.pos.set(target);
        if target == 0.0 { self.area.hide(); }
        self.overlay.queue_allocate();
        if let (true, Some(f)) = (target > 0.0, self.settled.borrow().as_ref()) { f(target as i32) }
    }

    fn rebuild(&self, s: &mut State) {
        s.places = places(s.layer, s.kind, s.size.0.max(320.0), s.size.1.max(150.0));
        s.face = None;
        self.area.queue_draw();
    }

    fn label(&self, s: &State, k: Key) -> String {
        match k {
            Key::Char(c) => if s.shift == Shift::Off { c.into() } else { upper(c) },
            Key::Shift => if s.shift == Shift::Lock { "⇪" } else { "⇧" }.into(),
            Key::Back => "⌫".into(),
            Key::Layer(0) => "ABC".into(),
            Key::Layer(1) => "123".into(),
            Key::Layer(_) => "#+=".into(),
            Key::Space => String::new(),
            Key::Enter => if s.kind == Kind::Address { "Öffnen" } else { "Eingabe" }.into(),
            Key::Hide => "⌄".into(),
        }
    }

    fn text(&self, c: &cairo::Context, t: &str, px: f64, x: f64, y: f64, w: f64, h: f64, dark: bool) {
        let l = self.area.create_pango_layout(Some(t));
        let mut f = pango::FontDescription::from_string("Inter");
        f.set_absolute_size(px * pango::SCALE as f64);
        l.set_font_description(Some(&f));
        let (tw, th) = l.pixel_size();
        let sc = self.area.style_context();
        sc.save();
        sc.add_class(if dark { "dark" } else { "title" });
        gtk::render_layout(&sc, c, (x + (w - tw as f64) / 2.0).round(), (y + (h - th as f64) / 2.0).round(), &l);
        sc.restore();
    }

    fn draw(&self, c: &cairo::Context) {
        let mut s = self.state.borrow_mut();
        if s.face.is_none() {
            let (w, h) = s.size;
            let Ok(p) = cairo::ImageSurface::create(cairo::Format::Rgb24, w.max(1.0) as i32, h.max(1.0) as i32) else { return };
            let Ok(q) = cairo::Context::new(&p) else { return };
            q.set_source_rgb(0.082, 0.09, 0.11);
            let _ = q.paint();
            q.translate(0.0, -ABOVE);
            for k in &s.places {
                let plain = matches!(k.key, Key::Char(_) | Key::Space);
                let on = k.key == Key::Shift && s.shift != Shift::Off;
                let v = if on { (0.95, 0.95, 0.96) } else if k.key == Key::Enter { (0.184, 0.435, 0.71) } else if plain { (0.29, 0.31, 0.36) } else { (0.176, 0.192, 0.231) };
                q.set_source_rgb(v.0, v.1, v.2);
                rounded(&q, k.x, k.y, k.w, k.h, 8.0);
                let _ = q.fill();
                let px = match k.key { Key::Char(_) => 25.0, Key::Shift | Key::Back | Key::Hide => 24.0, _ => 17.0 };
                self.text(&q, &self.label(&s, k.key), px, k.x, k.y, k.w, k.h, on);
            }
            drop(q);
            s.face = Some(p);
        }
        if let Some(p) = &s.face { let _ = c.set_source_surface(p, 0.0, ABOVE); let _ = c.paint(); }
        let Some(t) = &s.touch else { return };
        let k = s.places[t.at];
        c.set_source_rgba(1.0, 1.0, 1.0, 0.25);
        rounded(c, k.x, k.y, k.w, k.h, 8.0);
        let _ = c.fill();
        let Key::Char(ch) = k.key else { return };
        // Vorschau über dem Finger, beim Halten mit Varianten
        let list: Vec<String> = if t.choice.is_some() { self.choices(&s, ch) } else { vec![self.label(&s, k.key)] };
        let (cw, h) = (k.w.max(54.0), 62.0);
        let w = cw * list.len() as f64;
        let (x, y) = (self.bubble(&s, k, list.len()), k.y - h - 6.0);
        c.set_source_rgb(0.95, 0.95, 0.96);
        rounded(c, x, y, w, h, 12.0);
        let _ = c.fill();
        for (i, l) in list.iter().enumerate() {
            let at = x + i as f64 * cw;
            let chosen = t.choice == Some(i);
            if chosen { c.set_source_rgb(0.184, 0.435, 0.71); rounded(c, at + 4.0, y + 4.0, cw - 8.0, h - 8.0, 9.0); let _ = c.fill(); }
            self.text(c, l, 32.0, at, y, cw, h, !chosen);
        }
    }

    fn choices(&self, s: &State, c: char) -> Vec<String> { std::iter::once(c).chain(more(c).chars()).map(|c| if s.shift == Shift::Off { c.into() } else { upper(c) }).collect() }

    /// Linke Kante der Vorschau, sie bleibt im Bild.
    fn bubble(&self, s: &State, k: Place, n: usize) -> f64 {
        let cw = k.w.max(54.0);
        (k.x + (k.w - cw) / 2.0).clamp(4.0, (s.size.0 - cw * n as f64 - 4.0).max(4.0))
    }

    fn down(self: &Rc<Self>, id: usize, x: f64, y: f64) {
        // Wer schnell tippt, setzt den nächsten Finger auf, bevor der vorige weg ist.
        let old = self.state.borrow().touch.as_ref().map(|t| t.id);
        if let Some(o) = old { self.up(o); }
        let at = { let s = self.state.borrow(); nearest(&s.places, x, y) };
        let Some(at) = at else { return };
        let key = self.state.borrow().places[at].key;
        self.state.borrow_mut().touch = Some(Touch { id, at, choice: None, held: false });
        self.press.set(self.press.get().wrapping_add(1));
        self.area.queue_draw();
        let me = self.press.get();
        match key {
            Key::Back => {
                (self.send)(Input::Back);
                if let Some(t) = &mut self.state.borrow_mut().touch { t.held = true; }
                glib::timeout_add_local_once(HOLD, glib::clone!(@weak self as k => move || {
                    glib::timeout_add_local(Duration::from_millis(55), move || {
                        if k.press.get() != me || k.state.borrow().touch.is_none() { return glib::ControlFlow::Break; }
                        (k.send)(Input::Back);
                        glib::ControlFlow::Continue
                    });
                }));
            }
            Key::Char(c) if !more(c).is_empty() => {
                glib::timeout_add_local_once(HOLD, glib::clone!(@weak self as k => move || {
                    if k.press.get() != me { return; }
                    if let Some(t) = &mut k.state.borrow_mut().touch { t.choice = Some(0); }
                    k.area.queue_draw();
                }));
            }
            _ => {}
        }
    }

    fn motion(&self, id: usize, x: f64, y: f64) {
        let mut s = self.state.borrow_mut();
        let Some((at, choice)) = s.touch.as_ref().filter(|t| t.id == id && !t.held).map(|t| (t.at, t.choice)) else { return };
        if choice.is_some() {
            let k = s.places[at];
            let Key::Char(c) = k.key else { return };
            let n = more(c).chars().count() + 1;
            let i = ((x - self.bubble(&s, k, n)) / k.w.max(54.0)).floor().clamp(0.0, n as f64 - 1.0) as usize;
            if choice != Some(i) { if let Some(t) = &mut s.touch { t.choice = Some(i); } self.area.queue_draw(); }
            return;
        }
        // Auf eine andere Taste rutschen ändert die Wahl, solange der Finger liegt.
        if let Some(n) = nearest(&s.places, x, y).filter(|n| *n != at) {
            let p = s.places[at];
            // Erst deutlich ausserhalb, sonst flackert es an der Grenze.
            if x > p.x - 14.0 && x < p.x + p.w + 14.0 && y > p.y - 14.0 && y < p.y + p.h + 14.0 { return; }
            self.press.set(self.press.get().wrapping_add(1));
            if let Some(t) = &mut s.touch { t.at = n; }
            self.area.queue_draw();
        }
    }

    fn cancel(&self) {
        self.press.set(self.press.get().wrapping_add(1));
        if self.state.borrow_mut().touch.take().is_some() { self.area.queue_draw(); }
    }

    fn up(self: &Rc<Self>, id: usize) {
        let Some(t) = ({ let mut s = self.state.borrow_mut(); if s.touch.as_ref().is_some_and(|t| t.id == id) { s.touch.take() } else { None } }) else { return };
        self.press.set(self.press.get().wrapping_add(1));
        self.area.queue_draw();
        let key = self.state.borrow().places[t.at].key;
        let mut s = self.state.borrow_mut();
        let spaced = s.spaced.take();
        let out = match key {
            Key::Char(c) => {
                let text = match t.choice { Some(i) => self.choices(&s, c)[i].clone(), None => self.label(&s, key) };
                if s.shift == Shift::Once { s.shift = Shift::Off; self.rebuild(&mut s); }
                Some(vec![Input::Text(text)])
            }
            Key::Space if s.kind == Kind::Text && spaced.is_some_and(|t| t.elapsed() < Duration::from_millis(600)) => Some(vec![Input::Back, Input::Text(". ".into())]),
            Key::Space => { s.spaced = Some(Instant::now()); Some(vec![Input::Text(" ".into())]) }
            Key::Enter => Some(vec![Input::Enter]),
            Key::Shift => {
                // Zweimal schnell hintereinander stellt fest.
                s.shift = match s.shift { Shift::Off => Shift::Once, Shift::Once if s.shifted.elapsed() < Duration::from_millis(400) => Shift::Lock, _ => Shift::Off };
                s.shifted = Instant::now();
                self.rebuild(&mut s);
                None
            }
            Key::Layer(n) => { s.layer = n; s.shift = Shift::Off; self.rebuild(&mut s); None }
            Key::Back => None, // schon beim Berühren gelöscht
            Key::Hide => { drop(s); return self.hide(); }
        };
        drop(s);
        for i in out.into_iter().flatten() { (self.send)(i); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_fill_the_width() {
        for layer in 0..3 { for kind in [Kind::Text, Kind::Address, Kind::Number, Kind::Password] {
            for r in rows(layer, kind) { assert!((r.iter().map(|k| k.1).sum::<f64>() - 11.0).abs() < 1e-9, "{layer} {kind:?}"); }
            for (w, h) in [(768.0, 292.0), (1024.0, 256.0)] {
                let p = places(layer, kind, w, h);
                assert!(p.iter().all(|k| k.x >= 0.0 && k.x + k.w <= w && k.y + k.h <= h + ABOVE && k.w >= 44.0 && k.h >= 44.0), "Tasten gross genug und im Bild");
                for (i, a) in p.iter().enumerate() { for b in &p[i + 1..] { assert!(a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y); } }
            }
        } }
    }

    #[test]
    fn umlauts_and_gaps() {
        let p = places(0, Kind::Text, 768.0, 292.0);
        for c in "abcdefghijklmnopqrstuvwxyzäöüß".chars() { assert!(p.iter().any(|k| k.key == Key::Char(c)), "{c}"); }
        let q = p[0];
        assert_eq!(nearest(&p, 0.0, q.y + 1.0), Some(0)); // Rand gehört zur ersten Taste
        assert_eq!(nearest(&p, 100.0, 10.0), None); // Streifen darüber gehört dem Inhalt
        assert_eq!((upper('ß'), upper('ü')), ("ẞ".to_string(), "Ü".to_string()));
    }
}
