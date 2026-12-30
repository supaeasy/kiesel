//! Kiesel: die ganze Oberfläche des iPads in einem Programm.

mod block;
mod browser;
mod decoder;
mod jpeg;
mod keys;
mod player;
mod plex;
mod plex_ui;
mod screen;
mod sheet;
mod spring;
mod system;
mod turn;
mod names;
mod vpn;
mod wall;
#[path = "../vxd/driver.rs"]
mod vxd;

use gtk::{gdk, glib, prelude::*};
use std::{rc::Rc, time::Duration};

pub fn icon_button(icon: &str, name: &str) -> gtk::Button {
    let b = gtk::Button::new();
    let i = gtk::Image::from_icon_name(Some(&format!("{icon}-symbolic")), gtk::IconSize::Button);
    i.set_pixel_size(22);
    b.set_image(Some(&i));
    b.set_always_show_image(true);
    if let Some(a) = b.accessible() { a.set_name(name); }
    b
}

pub fn set_icon(b: &gtk::Button, icon: &str) {
    if let Some(i) = b.image().and_then(|w| w.downcast::<gtk::Image>().ok()) {
        i.set_icon_name(Some(&format!("{icon}-symbolic")));
    }
}

pub fn scroller(w: &impl IsA<gtk::Widget>) -> gtk::ScrolledWindow {
    let s = gtk::ScrolledWindow::new(gtk::Adjustment::NONE, gtk::Adjustment::NONE);
    s.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    s.set_kinetic_scrolling(true);
    s.add(w);
    s
}

fn tile(icon: &str, label: &str, class: &str) -> gtk::Button {
    let b = gtk::Button::new();
    let v = gtk::Box::new(gtk::Orientation::Vertical, 14);
    v.set_valign(gtk::Align::Center);
    let i = gtk::Image::from_icon_name(Some(&format!("{icon}-symbolic")), gtk::IconSize::Dialog);
    i.set_pixel_size(64);
    v.pack_start(&i, false, false, 0);
    v.pack_start(&gtk::Label::new(Some(label)), false, false, 0);
    b.add(&v);
    b.style_context().add_class("tile");
    b.style_context().add_class(class);
    b
}

/// Tastendruck der Bildschirmtastatur in ein eigenes Textfeld.
fn type_into(e: &gtk::Entry, i: &keys::Input) {
    match i {
        keys::Input::Text(t) => {
            e.delete_selection();
            let mut at = e.position();
            e.insert_text(t, &mut at);
            e.set_position(at);
        }
        keys::Input::Back if e.selection_bounds().is_some() => e.delete_selection(),
        keys::Input::Back => { let at = e.position(); if at > 0 { e.delete_text(at - 1, at); } }
        keys::Input::Enter => e.emit_activate(),
    }
}

fn german_date(d: &glib::DateTime) -> String {
    const DAYS: [&str; 7] = ["Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag", "Sonntag"];
    const MONTHS: [&str; 12] = ["Januar", "Februar", "März", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"];
    format!("{}, {}. {}", DAYS[d.day_of_week() as usize - 1], d.day_of_month(), MONTHS[d.month() as usize - 1])
}

/// Inhalt des Kontrollblatts: Helligkeit, Drehsperre, WLAN, Ausschalten.
struct Panel {
    root: gtk::Box, nets: gtk::Box, wifi: gtk::Button, tail: gtk::Button, lock: gtk::Button, light: gtk::Scale, off: gtk::Button,
    vpn: Rc<vpn::Vpn>,
    /// Was unter den Knöpfen gerade aufgeklappt ist.
    open: std::cell::Cell<Open>,
    /// Öffnet eine Adresse im Browser.
    visit: std::cell::RefCell<Option<Box<dyn Fn(&str)>>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Open { Nothing, Wifi, Tailscale }

impl Panel {
    fn new(vpn: Rc<vpn::Vpn>) -> Rc<Self> {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 14);
        root.style_context().add_class("inner");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let sun = gtk::Image::from_icon_name(Some("display-brightness-symbolic"), gtk::IconSize::Button);
        sun.set_pixel_size(22);
        let light = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.03, 1.0, 0.01);
        light.set_draw_value(false);
        row.pack_start(&sun, false, false, 0);
        row.pack_start(&light, true, true, 0);
        light.connect_value_changed(|s| system::set_brightness(s.value()));
        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        buttons.set_homogeneous(true);
        let wifi = gtk::Button::with_label("WLAN");
        let tail = gtk::Button::with_label("Tailscale");
        let lock = gtk::Button::with_label("Drehsperre");
        let off = gtk::Button::with_label("Ausschalten");
        for b in [&wifi, &tail, &lock, &off] { buttons.pack_start(b, true, true, 0); }
        let nets = gtk::Box::new(gtk::Orientation::Vertical, 8);
        let grip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        grip.style_context().add_class("grip");
        grip.set_halign(gtk::Align::Center);
        root.pack_start(&row, false, false, 0);
        root.pack_start(&buttons, false, false, 0);
        root.pack_start(&nets, false, false, 0);
        root.pack_start(&grip, false, false, 4);
        let p = Rc::new(Panel { root, nets, wifi, tail, lock, light, off, vpn, open: std::cell::Cell::new(Open::Nothing), visit: Default::default() });
        p.wifi.connect_clicked(glib::clone!(@weak p => move |_| {
            if p.open.replace(Open::Wifi) != Open::Wifi { p.scan() } else { p.fold() }
        }));
        p.tail.connect_clicked(glib::clone!(@weak p => move |_| {
            if p.open.replace(Open::Tailscale) == Open::Tailscale { return p.fold(); }
            // Ein Tipp genügt zum Einschalten; steht die Verbindung, zeigt er die Einzelheiten.
            p.vpn.start();
            p.tailscale();
        }));
        p.vpn.watch(glib::clone!(@weak p => move |s| {
            let c = p.tail.style_context();
            if matches!(s, vpn::State::On { .. }) { c.add_class("on") } else { c.remove_class("on") }
            if p.open.get() == Open::Tailscale { glib::idle_add_local_once(move || p.tailscale()); }
        }));
        p.lock.connect_clicked(glib::clone!(@weak p => move |_| {
            glib::MainContext::default().spawn_local(async move {
                if let Err(e) = system::run(&["rotation-lock", "toggle"]).await { eprintln!("Drehsperre: {e}"); }
                p.refresh();
            });
        }));
        // Ausschalten braucht einen zweiten Tipp innerhalb von vier Sekunden.
        p.off.connect_clicked(|b| {
            if b.style_context().has_class("danger") {
                glib::MainContext::default().spawn_local(async { if let Err(e) = system::run(&["poweroff"]).await { eprintln!("Ausschalten: {e}"); } });
                return;
            }
            b.style_context().add_class("danger");
            b.set_label("Wirklich aus?");
            glib::timeout_add_local_once(Duration::from_secs(4), glib::clone!(@weak b => move || {
                b.style_context().remove_class("danger");
                b.set_label("Ausschalten");
            }));
        });
        p.refresh();
        p
    }

    fn refresh(&self) {
        if let Some(b) = system::brightness() { self.light.set_value(b); }
        glib::MainContext::default().spawn_local(glib::clone!(@weak self.wifi as w => async move {
            let c = w.style_context();
            if system::wifi_ssid().await.is_some() { c.add_class("on") } else { c.remove_class("on") }
        }));
        let c = self.lock.style_context();
        if system::rotation_locked() { c.add_class("on") } else { c.remove_class("on") }
    }

    fn clear(&self) { self.nets.foreach(|w| self.nets.remove(w)); }

    /// Klappt zu, was unter den Knöpfen steht.
    fn fold(&self) { self.open.set(Open::Nothing); self.clear(); }

    fn tailscale(self: &Rc<Self>) {
        if self.open.get() != Open::Tailscale { return; }
        let buttons = |list: Vec<(&str, Box<dyn Fn(&Rc<Panel>)>)>| {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
            row.set_homogeneous(true);
            for (name, f) in list {
                let b = gtk::Button::with_label(name);
                b.connect_clicked(glib::clone!(@weak self as p => move |_| f(&p)));
                row.pack_start(&b, true, true, 0);
            }
            self.nets.pack_start(&row, false, false, 0);
            row.show_all();
        };
        match self.vpn.state() {
            vpn::State::Off => self.fold(),
            vpn::State::Starting => self.say("Tailscale startet …"),
            vpn::State::Login { url, qr } => {
                self.say("Nimm das iPad in dein Tailscale-Netz auf: Code mit dem Handy scannen oder gleich hier anmelden.");
                if let Some(s) = cairo::ImageSurface::create_from_png(&mut &qr[..]).ok() {
                    let i = gtk::Image::from_surface(Some(&s));
                    self.nets.pack_start(&i, false, false, 4);
                    i.show();
                }
                buttons(vec![("Hier anmelden", Box::new(move |p| if let Some(f) = p.visit.borrow().as_ref() { f(&url) })), ("Abbrechen", Box::new(|p| p.vpn.stop(false)))]);
            }
            vpn::State::On { name, ip } => {
                self.say(&format!("Verbunden als {name}\n{ip}"));
                buttons(vec![("Trennen", Box::new(|p| p.vpn.stop(false))), ("Gerät abmelden", Box::new(|p| p.vpn.stop(true)))]);
            }
            vpn::State::Failed(e) => {
                self.say(&e);
                buttons(vec![("Erneut versuchen", Box::new(|p| p.vpn.start())), ("Ausschalten", Box::new(|p| p.vpn.stop(false)))]);
            }
        }
    }

    fn say(&self, t: &str) {
        self.clear();
        let l = gtk::Label::new(Some(t));
        l.set_line_wrap(true);
        self.nets.pack_start(&l, false, false, 6);
        l.show();
    }

    fn scan(self: &Rc<Self>) {
        self.say("Suche Netze …");
        glib::MainContext::default().spawn_local(glib::clone!(@strong self as p => async move {
            let out = system::run(&["wifi", "scan"]).await;
            let cur = system::wifi_ssid().await;
            if p.open.get() != Open::Wifi { return; }
            let nets = match out { Ok(o) => system::parse_scan(&o), Err(e) => return p.say(&format!("Suche fehlgeschlagen: {}", e.trim())) };
            if nets.is_empty() { return p.say("Keine Netze in Reichweite"); }
            p.clear();
            // shortcut: die acht stärksten Netze, versteckte nur über `wifi connect`.
            for n in nets.into_iter().take(8) {
                let here = cur.as_deref() == Some(&n.ssid);
                let b = gtk::Button::with_label(&if here { format!("{}  ·  verbunden", n.ssid) } else { n.ssid.clone() });
                b.style_context().add_class("row");
                if here { b.style_context().add_class("current"); }
                b.connect_clicked(glib::clone!(@weak p => move |_| {
                    if here { return; }
                    let (ssid, open) = (n.ssid.clone(), n.open);
                    glib::idle_add_local_once(move || if open || system::wifi_known(&ssid) { p.join(ssid, None, open) } else { p.password(ssid, "") });
                }));
                p.nets.pack_start(&b, false, false, 0);
            }
            p.nets.show_all();
        }));
    }

    fn password(self: &Rc<Self>, ssid: String, why: &str) {
        self.say(&format!("{why}Passwort für „{ssid}“"));
        let e = gtk::Entry::new();
        e.set_visibility(false);
        e.set_input_purpose(gtk::InputPurpose::Password);
        e.connect_activate(glib::clone!(@weak self as p => move |e| {
            let (ssid, pass) = (ssid.clone(), e.text().to_string());
            if !pass.is_empty() { glib::idle_add_local_once(move || p.join(ssid, Some(pass), false)); }
        }));
        self.nets.pack_start(&e, false, false, 0);
        e.show();
        e.grab_focus();
    }

    fn join(self: &Rc<Self>, ssid: String, pass: Option<String>, open: bool) {
        self.say(&format!("Verbinde mit „{ssid}“ …"));
        glib::MainContext::default().spawn_local(glib::clone!(@strong self as p => async move {
            let mut args = vec!["wifi", "connect", &ssid];
            args.extend(pass.as_deref());
            match system::run(&args).await {
                Ok(_) => { let _ = system::run(&["wifi", "auto", "on"]).await; p.say(&format!("Verbunden mit „{ssid}“")) }
                // Ein bekanntes Netz: Vielleicht hat es ein neues Passwort.
                Err(_) if pass.is_none() && !open && p.open.get() == Open::Wifi => p.password(ssid.clone(), "Verbindung fehlgeschlagen. Hat sich das Passwort geändert?\n"),
                Err(_) => {
                    // Falsches Passwort nicht merken, sonst wird nie mehr danach gefragt.
                    if pass.is_some() { let _ = system::run(&["wifi", "forget", &ssid]).await; }
                    p.say(&format!("Verbindung mit „{ssid}“ fehlgeschlagen. Stimmt das Passwort?"))
                }
            }
        }));
    }
}

/// Einstellungen für die Bibliotheken, bevor sie starten. Schon gesetzte Werte bleiben.
fn environment() {
    for (name, value) in [
        // GTK und WebKit finden den Grafikchip nur über OpenGL ES.
        ("GDK_GL", "gles"),
        // Kacheln malt der Prozessor, der Chip verschiebt sie nur: so rollen Webseiten am flüssigsten.
        ("WEBKIT_SKIA_ENABLE_CPU_RENDERING", "1"),
        // Ohne umsortierte Zweitkopie jeder Kachel: halber Grafikspeicher. Verkleinert der Chip doch einmal, wird es gröber.
        ("SGX_LINEAR_TEX", "1"),
        // Ohne Vorleseprogramm auf dem Gerät kostet die Anbindung nur Zeit und Speicher.
        ("NO_AT_BRIDGE", "1"),
    ] {
        if std::env::var_os(name).is_none() { std::env::set_var(name, value); }
    }
    // Verschlüsselung: ChaCha20 vor AES. Beides ist gleich sicher, aber diesem Prozessor fehlen AES-Befehle:
    // Ein Film mit 30 Mbit/s kostet so 31 statt 48 % Last. Vor dem ersten Faden setzen.
    std::env::set_var("G_TLS_GNUTLS_PRIORITY", "NORMAL:-CIPHER-ALL:+CHACHA20-POLY1305:+AES-128-GCM:+AES-256-GCM:+AES-128-CCM:+AES-256-CCM:+AES-128-CBC:+AES-256-CBC");
}

fn main() {
    environment();
    screen::prefetch();
    if let Err(e) = gtk::init() { eprintln!("Keine Anzeige: {e}"); std::process::exit(1); }
    let css = gtk::CssProvider::new();
    css.load_from_data(include_bytes!("style.css")).expect("style.css");
    gtk::StyleContext::add_provider_for_screen(&gdk::Screen::default().expect("Anzeige"), &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    if let Some(s) = gtk::Settings::default() { s.set_gtk_application_prefer_dark_theme(true); }

    let win = gtk::Window::new(gtk::WindowType::Toplevel);
    win.set_title("Kiesel");
    win.set_decorated(false);
    win.set_default_size(1024, 768);
    // Maximiert statt Vollbild: so macht das Fenster der Bildschirmtastatur Platz.
    win.maximize();

    let status = gtk::EventBox::new();
    status.style_context().add_class("status");
    let bar = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    let time = gtk::Label::new(None);
    let net = gtk::Label::new(None);
    let bat = gtk::Label::new(None);
    bar.pack_start(&time, false, false, 0);
    bar.pack_end(&bat, false, false, 0);
    bar.pack_end(&net, false, false, 0);
    bar.set_margin_start(16);
    bar.set_margin_end(16);
    status.add(&bar);

    let home = gtk::Box::new(gtk::Orientation::Vertical, 4);
    home.set_valign(gtk::Align::Center);
    let clock = gtk::Label::new(None);
    clock.style_context().add_class("clock");
    let date = gtk::Label::new(None);
    date.style_context().add_class("date");
    let tiles = gtk::Box::new(gtk::Orientation::Horizontal, 24);
    tiles.set_halign(gtk::Align::Center);
    let t_web = tile("web-browser", "Browser", "browser");
    let t_plex = tile("video-x-generic", "Plex", "plex");
    tiles.pack_start(&t_web, false, false, 0);
    tiles.pack_start(&t_plex, false, false, 0);
    home.pack_start(&clock, false, false, 0);
    home.pack_start(&date, false, false, 0);
    home.pack_start(&tiles, false, false, 44);

    turn::start();
    block::prepare();
    let stack = gtk::Stack::new();
    let web = browser::Browser::new();
    let player = player::Player::new();
    if let Err(e) = &player { eprintln!("Player: {e}"); }
    let player = player.ok();

    let show = {
        let (stack, status, win) = (stack.clone(), status.clone(), win.clone());
        Rc::new(move |name: &str| {
            let full = name == "player";
            // Kein Feld bleibt angesprochen, das man nicht mehr sieht.
            win.set_focus(None::<&gtk::Widget>);
            status.set_visible(!full);
            if full { win.fullscreen() } else { win.unfullscreen() }
            stack.set_visible_child_name(name);
        })
    };
    let plex = plex_ui::PlexUi::new(glib::clone!(@strong player, @strong show, @strong web => move |p, items, at| {
        let Some(player) = &player else { return };
        web.sleep(); // Speicher für den Film
        show("player");
        player.start(p, items, at);
    }));

    stack.add_named(&home, "home");
    stack.add_named(&web.root, "web");
    stack.add_named(&plex.root, "plex");
    if let Some(p) = &player {
        stack.add_named(&p.root, "player");
        p.on_close(glib::clone!(@strong show, @strong web, @weak plex, @weak p => move || {
            show("plex");
            glib::timeout_add_local_once(Duration::from_secs(4), glib::clone!(@strong web => move || if !p.active() { web.warm() }));
            // Neu laden, damit „Weiterschauen“ stimmt; Plex braucht dafür einen Moment.
            glib::timeout_add_local_once(Duration::from_millis(600), move || plex.show());
        }));
    }

    let main = gtk::Box::new(gtk::Orientation::Vertical, 0);
    main.pack_start(&status, false, false, 0);
    main.pack_start(&stack, true, true, 0);
    let overlay = gtk::Overlay::new();
    overlay.add(&main);
    win.add(&overlay);
    let tailscale = vpn::Vpn::new();
    let panel = Panel::new(tailscale.clone());
    let sheet = sheet::Sheet::new(&overlay, &panel.root);
    *panel.visit.borrow_mut() = Some(Box::new(glib::clone!(@weak sheet, @strong show, @strong web => move |url| { sheet.close(); show("web"); web.open_tab(url); })));
    let route = glib::clone!(@weak tailscale, @strong web, @weak plex => move || {
        let r = tailscale.route();
        plex.route(r.as_ref().map(|r| r.0));
        web.route(r);
    });
    // Erst nach dem Wechsel selbst: Wer zuhört, darf den Zustand schon wieder ändern.
    tailscale.watch(glib::clone!(@strong route => move |_| { glib::idle_add_local_once(route.clone()); }));
    glib::timeout_add_local_once(Duration::from_secs(6), glib::clone!(@strong tailscale => move || tailscale.resume()));
    sheet.drag_from(&status);
    // Zuletzt, damit sie auch über dem Kontrollblatt liegt.
    let keyboard = keys::Keyboard::new(&overlay, glib::clone!(@weak win, @strong web => move |i| {
        match win.focused_widget().map(|w| w.downcast::<gtk::Entry>()) {
            Some(Ok(e)) => type_into(&e, &i),
            _ => web.input(&i),
        }
    }));
    let above: Rc<Vec<gtk::Widget>> = Rc::new(overlay.children().into_iter().filter(|w| w != main.upcast_ref::<gtk::Widget>()).collect());
    for w in above.iter() {
        w.connect_visible_notify(glib::clone!(@strong web, @weak above => move |_| web.covered(above.iter().any(|w| w.is_visible()))));
    }
    keyboard.on_settled(glib::clone!(@weak win, @strong web => move |h| {
        // Die Felder von Kiesel selbst liegen oben, nur Webseiten müssen ausweichen.
        let page = win.focused_widget().is_some_and(|w| !w.is::<gtk::Entry>());
        web.cover(if page { h } else { 0 });
    }));
    win.connect_set_focus(glib::clone!(@weak keyboard => move |_, w| match w.and_then(|w| w.downcast_ref::<gtk::Entry>()) {
        Some(e) => keyboard.show(match e.input_purpose() { gtk::InputPurpose::Url => keys::Kind::Address, gtk::InputPurpose::Password => keys::Kind::Password, _ => keys::Kind::Text }),
        None => keyboard.hide(),
    }));
    web.on_field(glib::clone!(@weak win, @weak keyboard => move |kind| {
        if win.focused_widget().is_some_and(|w| w.is::<gtk::Entry>()) { return; }
        match kind {
            "" => keyboard.hide(),
            "tel" | "number" => keyboard.show(keys::Kind::Number),
            "url" | "email" => keyboard.show(keys::Kind::Address),
            "password" => keyboard.show(keys::Kind::Password),
            _ => keyboard.show(keys::Kind::Text),
        }
    }));
    status.connect_button_release_event(glib::clone!(@strong sheet, @strong panel => move |_, _| {
        if !sheet.is_open() { panel.refresh(); sheet.open(); }
        glib::Propagation::Proceed
    }));

    t_web.connect_clicked(glib::clone!(@strong show, @strong web => move |_| { show("web"); web.wake(); }));
    t_plex.connect_clicked(glib::clone!(@strong show, @strong plex => move |_| { show("plex"); plex.show(); }));

    // Die Home-Taste kommt als Tastendruck XF86HomePage von Cascadias p105-keys.
    win.connect_key_press_event(glib::clone!(@strong show, @strong sheet, @strong player => move |_, ev| {
        if ev.keyval() != gdk::keys::constants::HomePage { return glib::Propagation::Proceed; }
        sheet.close();
        if let Some(p) = &player { p.close(); }
        show("home");
        glib::Propagation::Stop
    }));

    let place = Rc::new(std::cell::RefCell::new(None)); // Name und Adressbereich des WLANs
    let tick = glib::clone!(@weak plex => move || {
        if let Ok(now) = glib::DateTime::now_local() {
            let t = format!("{:02}:{:02}", now.hour(), now.minute());
            time.set_text(&t);
            clock.set_text(&t);
            date.set_text(&german_date(&now));
        }
        bat.set_text(&system::battery().map_or(String::new(), |(p, c)| format!("{}{p} %", if c { "⚡ " } else { "" })));
        let vpn = if matches!(tailscale.state(), vpn::State::On { .. }) { "  ·  Tailscale" } else { "" };
        glib::MainContext::default().spawn_local(glib::clone!(@weak net, @weak plex, @strong place, @strong route => async move {
            let ssid = system::wifi_ssid().await;
            net.set_text(&(ssid.clone().unwrap_or_else(|| "Kein WLAN".into()) + vpn));
            // Anderes Netz? Kurz ohne WLAN zu sein ändert nichts.
            let Some(now) = ssid.zip(system::wifi_subnet()) else { return };
            let old = place.replace(Some(now.clone()));
            if old.as_ref() == Some(&now) { return; }
            route();
            if old.is_some() { plex.moved(); }
        }));
    });
    tick();
    glib::timeout_add_local(Duration::from_secs(10), move || { tick(); glib::ControlFlow::Continue });

    win.connect_delete_event(|_, _| { gtk::main_quit(); glib::Propagation::Proceed });
    win.show_all();
    show("home");
    // Den Browser schon bereitlegen, solange niemand wartet: sein Programmcode ist gross und die Platte langsam.
    glib::timeout_add_local_once(Duration::from_secs(3), move || web.warm());
    glib::timeout_add_local_once(Duration::from_secs(8), move || plex.warm());
    glib::timeout_add_local_once(Duration::from_secs(10), player::warm);
    gtk::main();
}
