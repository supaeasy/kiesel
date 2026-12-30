//! Plex-Ansicht: Anmeldung mit Code, Bibliotheken, Plakate.

use crate::{icon_button, plex::{Item, Plex}, system, wall::{Back, Look, Section, Wall}};
use gtk::{glib, prelude::*};
use std::{cell::{Cell, RefCell}, rc::Rc, time::Duration};

/// So viele Einträge kommen zuerst, der Rest im Hintergrund.
const FIRST: usize = 60;
const MORE: usize = 400;

/// Eine geöffnete Ebene. Beim Zurückgehen steht sie sofort wieder da.
#[derive(Default, Clone)]
struct Level { title: String, path: String, sections: Vec<Section>, y: f64, total: usize /* so viele Einträge hat der Server */ }

pub struct PlexUi {
    pub root: gtk::Box,
    head: gtk::Label,
    back: gtk::Button,
    logout: gtk::Button,
    stack: gtk::Stack,
    notes: gtk::Box,
    wall: Rc<Wall>,
    plex: RefCell<Plex>,
    ready: Cell<bool>,
    levels: RefCell<Vec<Level>>, // die erste ist die Übersicht
    load: Cell<u32>, // jede neue Seite macht ältere Antworten ungültig
    play: Box<dyn Fn(Plex, Vec<Item>, usize)>,
    pub vpn: Cell<Option<&'static str>>,
    popped: RefCell<Option<Level>>, // beim Zurückwischen, bis der Finger loslässt
}

/// Musiktitel als Zeilen, Bibliotheken als Knöpfe, alles andere mit Plakat.
fn section(title: &str, items: Vec<Item>) -> Section {
    let look = match items.first() {
        Some(i) if i.rating.is_empty() => Look::Buttons,
        Some(i) if i.kind == "track" => Look::Rows,
        _ => Look::Posters,
    };
    Section { title: title.into(), items, look }
}

impl PlexUi {
    pub fn new(play: impl Fn(Plex, Vec<Item>, usize) + 'static) -> Rc<Self> {
        let client = system::load("client").filter(|c| !c.is_empty()).unwrap_or_else(|| {
            let id = glib::uuid_string_random().to_string();
            system::save("client", &id);
            id
        });
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        bar.style_context().add_class("toolbar");
        let back = icon_button("go-previous", "Zurück");
        let head = gtk::Label::new(Some("Plex"));
        head.style_context().add_class("heading");
        head.set_xalign(0.0);
        head.set_ellipsize(gtk::pango::EllipsizeMode::End);
        let logout = gtk::Button::with_label("Abmelden");
        bar.pack_start(&back, false, false, 0);
        bar.pack_start(&head, true, true, 4);
        bar.pack_start(&logout, false, false, 0);
        let notes = gtk::Box::new(gtk::Orientation::Vertical, 12);
        notes.style_context().add_class("page");
        let stack = gtk::Stack::new();
        root.pack_start(&bar, false, false, 0);
        root.pack_start(&stack, true, true, 0);
        let u = Rc::new_cyclic(|me: &std::rc::Weak<PlexUi>| {
            let me = me.clone();
            PlexUi {
                root, head, back, logout, stack, notes,
                wall: Wall::new(move |items, i| if let Some(u) = me.upgrade() { u.tap(items, i) }),
                plex: RefCell::new(Plex::new(client)), ready: Cell::new(false),
                levels: RefCell::new(vec![Level { title: "Plex".into(), ..Default::default() }]), load: Cell::new(0), play: Box::new(play), vpn: Cell::new(None), popped: RefCell::new(None),
            }
        });
        u.stack.add_named(&u.wall.area, "wall");
        u.stack.add_named(&u.notes, "notes");
        u.back.connect_clicked(glib::clone!(@weak u => move |_| {
            if u.levels.borrow().len() < 2 { return; }
            u.wall.slide(false);
            u.levels.borrow_mut().pop();
            u.open();
        }));
        u.wall.on_back(glib::clone!(@weak u => move |b| match b {
            Back::Begin => {
                u.keep();
                let top = u.levels.borrow_mut().pop();
                *u.popped.borrow_mut() = top;
                u.load.set(u.load.get() + 1); // was noch lädt, gehört nicht in die Ebene darunter
                let l = u.levels.borrow().last().cloned().unwrap_or_default();
                u.wall.set(l.sections, l.y);
            }
            Back::Commit => { *u.popped.borrow_mut() = None; u.open(); }
            Back::Cancel => {
                let Some(l) = u.popped.borrow_mut().take() else { return };
                u.levels.borrow_mut().push(l);
                u.open();
            }
        }));
        // Abmelden braucht einen zweiten Tipp innerhalb von vier Sekunden: danach muss man wieder einen Code eintippen.
        u.logout.connect_clicked(glib::clone!(@weak u => move |b| {
            if !b.style_context().has_class("danger") {
                b.style_context().add_class("danger");
                b.set_label("Wirklich abmelden?");
                glib::timeout_add_local_once(Duration::from_secs(4), glib::clone!(@weak b => move || { b.style_context().remove_class("danger"); b.set_label("Abmelden"); }));
                return;
            }
            system::save("plex", "");
            u.ready.set(false);
            *u.levels.borrow_mut() = vec![Level { title: "Plex".into(), ..Default::default() }];
            u.show();
        }));
        u
    }

    /// Kopfzeile der obersten Ebene; ältere Antworten verlieren ihre Gültigkeit.
    fn page(&self) -> u32 {
        let l = self.levels.borrow();
        self.head.set_text(l.last().map_or("Plex", |p| &p.title));
        self.back.set_visible(l.len() > 1);
        self.wall.set_deep(l.len() > 1);
        self.logout.set_visible(l.len() == 1 && self.ready.get());
        self.load.set(self.load.get() + 1);
        self.load.get()
    }

    fn say(&self, text: &str) {
        self.notes.foreach(|w| self.notes.remove(w));
        self.add_note(text);
        self.stack.set_visible_child_name("notes");
    }

    fn add_note(&self, text: &str) {
        let l = gtk::Label::new(Some(text));
        l.set_line_wrap(true);
        l.style_context().add_class("note");
        self.notes.pack_start(&l, false, false, 24);
        l.show();
    }

    fn retry(self: &Rc<Self>, why: &str) {
        self.page();
        self.say(why);
        let b = gtk::Button::with_label("Erneut versuchen");
        b.set_halign(gtk::Align::Center);
        b.connect_clicked(glib::clone!(@weak self as u => move |_| { glib::idle_add_local_once(move || u.show()); }));
        self.notes.pack_start(&b, false, false, 0);
        b.show();
    }

    /// Der Server antwortet nicht: Gemerktes bleibt stehen, aber man soll es wissen. Der nächste Versuch sucht ihn neu,
    /// vielleicht ist das iPad inzwischen in einem anderen Netz.
    fn missing(self: &Rc<Self>, level: &Level, why: &str) {
        self.ready.set(false);
        if self.wall.sections().is_empty() { self.retry(why) } else { self.head.set_text(&format!("{}  ·  Server nicht erreichbar", level.title)) }
    }

    /// Stelle und Inhalt der Ebene merken, die gerade zu sehen ist.
    fn keep(&self) {
        if self.stack.visible_child_name().as_deref() != Some("wall") { return; }
        if let Some(l) = self.levels.borrow_mut().last_mut() {
            l.y = self.wall.position();
            let s = self.wall.sections();
            if !s.is_empty() { l.sections = s; }
        }
    }

    /// Beim Wechsel zu Plex und nach einem Film: Bekanntes sofort zeigen, dann auffrischen.
    pub fn show(self: &Rc<Self>) { self.keep(); self.open(); }

    /// Tailscale kam dazu oder ging weg: den Server neu suchen, auch wenn gerade „nicht erreichbar“ dasteht.
    pub fn route(self: &Rc<Self>, proxy: Option<&'static str>) {
        if self.vpn.replace(proxy) != proxy { self.moved(); }
    }

    /// Das iPad ist in einem anderen Netz: Die Adresse des Servers von vorhin gilt nicht mehr.
    pub fn moved(self: &Rc<Self>) {
        self.ready.set(false);
        if system::load("plex").is_some_and(|t| !t.is_empty()) { self.show(); }
    }

    /// Beim Start im Hintergrund: anmelden und die Übersicht holen, damit der erste Tipp nicht warten muss.
    pub fn warm(self: &Rc<Self>) {
        if !self.ready.get() && self.load.get() == 0 && system::load("plex").is_some_and(|t| !t.is_empty()) { self.open(); }
    }

    fn open(self: &Rc<Self>) {
        let me = self.page();
        let level = self.levels.borrow().last().cloned().unwrap_or_default();
        self.stack.set_visible_child_name("wall");
        if level.sections.is_empty() { self.wall.ghosts() } else { self.wall.set(level.sections.clone(), level.y) }
        glib::MainContext::default().spawn_local(glib::clone!(@strong self as u => async move {
            if !u.ready.get() {
                let Some(token) = system::load("plex").filter(|t| !t.is_empty()) else { return u.login(me).await };
                let mut p = u_clone(&u.plex);
                let r = p.connect(&token, u.vpn.get()).await;
                if u.load.get() != me { return; }
                match r {
                    Ok(()) => { u.wall.set_plex(p.clone()); *u.plex.borrow_mut() = p; u.ready.set(true); u.logout.set_visible(level.path.is_empty()); }
                    Err(e) if e == "Anmeldung abgelaufen" => return u.login(me).await,
                    Err(e) => return u.missing(&level, &e),
                }
            }
            let plex = u_clone(&u.plex);
            if level.path.is_empty() {
                // Beide Anfragen gleichzeitig
                let p = plex.clone();
                let deck = glib::MainContext::default().spawn_local(async move { p.items("/library/onDeck", 0, FIRST).await });
                let libraries = plex.items("/library/sections", 0, FIRST).await;
                let deck = deck.await.ok().and_then(Result::ok);
                if u.load.get() != me { return; }
                let libraries = match libraries { Ok(l) => l.0, Err(e) => return u.missing(&level, &e) };
                // Die Bibliotheken zuerst: Unter vielen angefangenen Filmen fände man sie nicht.
                let mut all = vec![section("", libraries)];
                if let Some(d) = deck.map(|d| d.0).filter(|d| !d.is_empty()) { all.push(section("Weiterschauen", d)); }
                return u.wall.refresh(all);
            }
            // Eine schon geladene lange Liste ändert sich kaum: nicht noch einmal holen, nur, was ihr noch fehlt.
            let (mut have, mut total) = (level.sections.first().map_or(0, |s| s.items.len()), level.total);
            if have <= FIRST {
                let r = plex.items(&level.path, 0, FIRST).await;
                if u.load.get() != me { return; }
                let (first, all) = match r { Ok(r) => r, Err(e) => return u.missing(&level, &e) };
                if first.is_empty() { return u.say("Hier ist nichts."); }
                (have, total) = (first.len(), all);
                if let Some(l) = u.levels.borrow_mut().last_mut() { l.total = all; }
                u.wall.refresh(vec![section("", first)]);
            }
            while have < total {
                let r = plex.items(&level.path, have, MORE).await;
                if u.load.get() != me { return; }
                let more = match r { Ok(r) => r.0, Err(e) => return u.missing(&level, &e) };
                if more.is_empty() { return; }
                have += more.len();
                u.wall.append(more);
            }
        }));
    }

    async fn login(self: &Rc<Self>, me: u32) {
        let plex = u_clone(&self.plex);
        let (id, code) = match plex.pin().await {
            Ok(p) => p,
            Err(e) => return if self.load.get() == me { self.retry(&format!("Anmeldung nicht möglich: {e}")) },
        };
        if self.load.get() != me { return; }
        let me = self.page();
        self.say("Öffne auf dem Handy oder PC die Seite plex.tv/link und gib diesen Code ein:");
        let l = gtk::Label::new(Some(&code));
        l.style_context().add_class("code");
        self.notes.pack_start(&l, false, false, 0);
        l.show();
        // Der Code gilt 15 Minuten.
        for _ in 0..300 {
            glib::timeout_future(Duration::from_secs(3)).await;
            if self.load.get() != me || !self.root.is_mapped() { return; }
            if let Ok(Some(token)) = plex.pin_token(&id).await {
                system::save("plex", &token);
                return self.show();
            }
        }
        self.retry("Der Code ist abgelaufen.");
    }

    fn tap(self: &Rc<Self>, items: Vec<Item>, i: usize) {
        let it = &items[i];
        if it.playable() {
            // Folgen und Titel laufen weiter, ein Film steht für sich.
            let q: Vec<Item> = if it.kind == "movie" { vec![it.clone()] } else {
                items[i..].iter().enumerate().map(|(n, x)| Item { offset: if n == 0 { x.offset } else { 0 }, ..x.clone() }).collect()
            };
            return (self.play)(u_clone(&self.plex), q, 0);
        }
        self.keep();
        self.wall.slide(true);
        self.levels.borrow_mut().push(Level { title: it.title.clone(), path: it.key.clone(), ..Default::default() });
        self.open();
    }
}

fn u_clone(p: &RefCell<Plex>) -> Plex { p.borrow().clone() }
