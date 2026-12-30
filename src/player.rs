//! Vollbild-Player für Film und Musik (GStreamer), Bedienung blendet sich aus.

use crate::{decoder, icon_button, plex::{Item, Plex}, screen::{clear, Frame, Painter, Screen, Turn}, set_icon, vxd::h264::NEVER};
use gst::prelude::*;
use gtk::{glib, prelude::*};
use std::{cell::{Cell, RefCell}, rc::Rc, sync::{atomic::{AtomicUsize, Ordering::Relaxed}, Arc, Mutex}, time::Duration};

pub struct Player {
    pub root: gtk::Overlay,
    bin: gst::Element,
    controls: gtk::Box,
    bottom: Arc<AtomicUsize>, // so viele Zeilen darf der Film belegen, darunter liegt die Bedienung
    title: gtk::Label,
    time: gtk::Label,
    left: gtk::Label,
    scale: gtk::Scale,
    play: gtk::Button,
    spinner: gtk::Spinner,
    plex: RefCell<Option<Plex>>,
    proxy: Arc<Mutex<Option<&'static str>>>,
    queue: RefCell<Vec<Item>>,
    at: Cell<usize>,
    session: RefCell<String>,
    dragging: Cell<bool>,
    resume: Cell<u64>,
    playing: Cell<bool>,
    idle: Cell<u32>,  // Sekunden seit der letzten Berührung
    ticks: Cell<u32>,
    on_close: RefCell<Option<Box<dyn Fn()>>>,
}

pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// Malt Filmbilder am Fenstersystem vorbei direkt aufs Display. Ohne passendes Display: `None`.
fn direct(bottom: Arc<AtomicUsize>) -> Option<gst::Element> {
    let screen = Screen::open().ok()?;
    // Bilder, die mehr als ein Bild zu spät kommen, fallen weg, damit der Ton nicht davonläuft.
    let bin = gst::parse_bin_from_description("videoconvert ! video/x-raw,format=I420 \
        ! fakesink name=ziel sync=true qos=true max-lateness=40000000 enable-last-sample=false signal-handoffs=true", true).ok()?;
    let state = Arc::new(Mutex::new((screen, Painter::default(), Turn::Normal, 0u32)));
    for signal in ["handoff", "preroll-handoff"] {
        let (state, bottom) = (state.clone(), bottom.clone());
        bin.by_name("ziel")?.connect(signal, false, move |a| {
            let (buf, pad) = (a[1].get::<gst::Buffer>().ok()?, a[2].get::<gst::Pad>().ok()?);
            let caps = pad.current_caps()?;
            let s = caps.structure(0)?;
            let (w, h) = (s.get::<i32>("width").ok()? as usize, s.get::<i32>("height").ok()? as usize);
            let par = s.get::<gst::Fraction>("pixel-aspect-ratio").map_or((1, 1), |f| (f.numer() as usize, f.denom() as usize));
            let hd = decoder::hd(s.get::<&str>("colorimetry").ok(), h as u32);
            // Aufbau eines I420-Bildes in GStreamer: Zeilen auf vier Byte, Höhe auf zwei gerundet.
            let (sy, sc, rows) = (w.next_multiple_of(4), w.div_ceil(2).next_multiple_of(4), h.next_multiple_of(2));
            let map = buf.map_readable().ok()?;
            if map.len() < sy * rows + sc * rows { return None; }
            let (y, c) = map.split_at(sy * rows);
            let (u, v) = c.split_at(sc * rows / 2);
            let (screen, painter, turn, n) = &mut *state.lock().ok()?;
            let bottom = bottom.load(Relaxed);
            if *n % 12 == 0 {
                let now = Turn::now();
                // Bis eben kam das Bild noch in der alten Lage aufs schon gedrehte Display.
                if now != *turn { for mut t in screen.targets(true) { clear(&mut t, now, bottom); } }
                *turn = now;
            }
            *n = n.wrapping_add(1);
            // Liegt die Bedienung darüber, wechselt das Fenstersystem die Speicher: dann in alle malen.
            for mut t in screen.targets(bottom != usize::MAX) {
                painter.paint(&Frame { w, h, planes: [y, u, v], strides: [sy, sc, sc], hd }, par, &mut t, *turn, bottom);
            }
            None
        });
    }
    Some(bin.upcast())
}

/// Lädt im Hintergrund, was fast jeder Film braucht. Die Platte ist langsam, sonst wartet der erste Film darauf.
pub fn warm() {
    std::thread::spawn(|| {
        for name in ["souphttpsrc", "typefind", "matroskademux", "qtdemux", "h264parse", "ac3parse", "dcaparse", "aacparse", "multiqueue", "queue2", "avdec_ac3",
            "audioconvert", "audioresample", "volume", "videoconvert", "autoaudiosink", "alsasink"] {
            if let Some(f) = gst::ElementFactory::find(name) { let _ = f.load(); }
        }
        // Von den Decodern reicht es nicht, sie einzublenden: einmal ganz lesen.
        for dir in std::fs::read_dir("/usr/lib").into_iter().flatten().flatten() {
            let name = dir.file_name().to_string_lossy().into_owned();
            if ["libavcodec.so.", "libavutil.so.", "libswresample.so."].iter().any(|n| name.starts_with(n)) && dir.file_type().is_ok_and(|t| t.is_file()) { let _ = std::fs::read(dir.path()); }
        }
    });
}

impl Player {
    pub fn new() -> Result<Rc<Self>, String> {
        gst::init().map_err(|e| e.to_string())?;
        decoder::register();
        let make = |n: &str| gst::ElementFactory::make(n).build().map_err(|_| format!("GStreamer-Baustein „{n}“ fehlt"));
        // Nicht playbin3: das bleibt bei AVI-Dateien aus dem Netz schon beim Start hängen.
        let bin = make("playbin")?;
        // Nur Bild und Ton: Untertitel und Farbregler kosten auf diesem Prozessor zu viel.
        bin.set_property_from_str("flags", "video+audio+soft-volume");
        // Szenen in 1080p brauchen minutenlang fast so viel, wie das WLAN schafft: 48 MB Vorrat überbrücken das.
        // Los geht es trotzdem schon ab 4 MB, der Rest füllt sich beim Abspielen.
        bin.set_property("buffer-size", 48 << 20);
        bin.connect("deep-element-added", false, |a| {
            let e = a.get(2)?.get::<gst::Element>().ok()?;
            if e.factory()?.name() == "queue2" {
                e.set_property("max-size-bytes", 48u32 << 20);
                e.set_property("max-size-time", 0u64);
                e.set_property("low-watermark", 0.005);
                e.set_property("high-watermark", 0.0833);
            }
            None
        });
        // Unterwegs holt auch der Film seine Daten über Tailscale.
        let proxy = Arc::new(Mutex::new(None::<&'static str>));
        bin.connect("source-setup", false, glib::clone!(@strong proxy => move |a| {
            let s = a.get(1)?.get::<gst::Element>().ok()?;
            if let (Some(p), true) = (*proxy.lock().ok()?, s.has_property("proxy", None)) { s.set_property("proxy", p); }
            None
        }));
        let bottom = Arc::new(AtomicUsize::new(usize::MAX));
        let video = match direct(bottom.clone()) {
            Some(sink) => { bin.set_property("video-sink", &sink); gtk::DrawingArea::new().upcast() }
            None => {
                let sink = make("gtksink")?;
                bin.set_property("video-sink", &sink);
                sink.property::<gtk::Widget>("widget")
            }
        };

        let root = gtk::Overlay::new();
        root.style_context().add_class("player");
        let touch = gtk::EventBox::new();
        touch.set_above_child(true);
        touch.style_context().add_class("player");
        touch.add(&video);
        root.add(&touch);
        let spinner = gtk::Spinner::new();
        spinner.set_size_request(48, 48);
        spinner.set_halign(gtk::Align::Center);
        spinner.set_valign(gtk::Align::Center);
        root.add_overlay(&spinner);
        root.set_overlay_pass_through(&spinner, true);

        let close = icon_button("window-close", "Schliessen");
        // Zahlen statt Pfeile: So sieht man, was der Tipp tut.
        let jump = |t: &str| { let b = gtk::Button::with_label(t); b.style_context().add_class("jump"); b };
        let back = jump("−10 s");
        let play = icon_button("media-playback-pause", "Pause oder weiter");
        let skip = jump("+30 s");
        let title = gtk::Label::new(None);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title.set_xalign(0.0);
        let time = gtk::Label::new(Some("0:00"));
        let left = gtk::Label::new(Some("0:00"));
        for l in [&time, &left] { l.style_context().add_class("time"); l.set_width_chars(8); }
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1000.0);
        scale.set_draw_value(false);
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        top.pack_start(&close, false, false, 0);
        top.pack_start(&title, true, true, 4);
        let low = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        for b in [&back, &play, &skip] { low.pack_start(b, false, false, 0); }
        low.pack_start(&time, false, false, 0);
        low.pack_start(&scale, true, true, 0);
        low.pack_start(&left, false, false, 0);
        let controls = gtk::Box::new(gtk::Orientation::Vertical, 4);
        controls.style_context().add_class("controls");
        controls.set_valign(gtk::Align::End);
        controls.pack_start(&top, false, false, 0);
        controls.pack_start(&low, false, false, 0);
        root.add_overlay(&controls);
        root.show_all();

        let p = Rc::new(Player {
            root, bin, controls, bottom, title, time, left, scale, play, spinner,
            plex: RefCell::new(None), proxy, queue: RefCell::default(), at: Cell::new(0), session: RefCell::default(),
            dragging: Cell::new(false), resume: Cell::new(0), playing: Cell::new(false),
            idle: Cell::new(0), ticks: Cell::new(0), on_close: RefCell::new(None),
        });
        // Die Leiste hat ein eigenes Fenster, ihre y-Lage wäre immer null: von unten rechnen.
        let limit = glib::clone!(@weak p => move |h: i32| p.bottom.store((p.root.allocated_height() - h).max(0) as usize, Relaxed));
        p.controls.connect_size_allocate(glib::clone!(@strong limit => move |_, a| limit(a.height())));
        p.controls.connect_show(move |c| limit(c.allocated_height()));
        p.controls.connect_hide(glib::clone!(@weak p => move |_| p.bottom.store(usize::MAX, Relaxed)));
        close.connect_clicked(glib::clone!(@weak p => move |_| p.close()));
        back.connect_clicked(glib::clone!(@weak p => move |_| p.jump(-10_000)));
        skip.connect_clicked(glib::clone!(@weak p => move |_| p.jump(30_000)));
        p.play.connect_clicked(glib::clone!(@weak p => move |_| p.set_playing(!p.playing.get())));
        touch.connect_button_press_event(glib::clone!(@weak p => @default-return glib::Propagation::Proceed, move |_, _| {
            let show = !p.controls.is_visible();
            p.idle.set(0);
            p.controls.set_visible(show);
            glib::Propagation::Stop
        }));
        // Beim Ziehen läuft die Zeit mit, gesprungen wird erst beim Loslassen.
        p.scale.connect_button_press_event(glib::clone!(@weak p => @default-return glib::Propagation::Proceed, move |_, _| {
            p.dragging.set(true);
            glib::Propagation::Proceed
        }));
        p.scale.connect_button_release_event(glib::clone!(@weak p => @default-return glib::Propagation::Proceed, move |s, _| {
            p.dragging.set(false);
            p.idle.set(0);
            p.seek(s.value() as u64);
            glib::Propagation::Proceed
        }));
        p.scale.connect_value_changed(glib::clone!(@weak p => move |s| {
            p.time.set_text(&clock(s.value() as u64));
            p.left.set_text(&format!("-{}", clock((s.adjustment().upper() - s.value()).max(0.0) as u64)));
        }));
        let bus = p.bin.bus().ok_or("Kein GStreamer-Bus")?;
        let guard = bus.add_watch_local(glib::clone!(@weak p => @default-return glib::ControlFlow::Break, move |_, m| {
            p.message(m);
            glib::ControlFlow::Continue
        })).map_err(|e| e.to_string())?;
        std::mem::forget(guard); // lebt so lange wie das Programm
        glib::timeout_add_local(Duration::from_secs(1), glib::clone!(@weak p => @default-return glib::ControlFlow::Break, move || {
            p.tick();
            glib::ControlFlow::Continue
        }));
        Ok(p)
    }

    pub fn on_close(&self, f: impl Fn() + 'static) { *self.on_close.borrow_mut() = Some(Box::new(f)); }
    pub fn active(&self) -> bool { !self.queue.borrow().is_empty() }

    pub fn start(self: &Rc<Self>, plex: Plex, queue: Vec<Item>, at: usize) {
        if let Ok(mut p) = self.proxy.lock() { *p = plex.proxy; }
        *self.plex.borrow_mut() = Some(plex);
        *self.queue.borrow_mut() = queue;
        self.load(at);
    }

    fn item(&self) -> Option<Item> { self.queue.borrow().get(self.at.get()).cloned() }

    fn load(self: &Rc<Self>, at: usize) {
        self.at.set(at);
        let (Some(it), Some(plex)) = (self.item(), self.plex.borrow().clone()) else { return };
        *self.session.borrow_mut() = glib::uuid_string_random().to_string();
        self.title.set_text(&if it.sub.is_empty() { it.title.clone() } else { format!("{}  –  {}", it.title, it.sub) });
        self.scale.set_range(0.0, it.duration.max(1000) as f64);
        self.scale.set_value(it.offset as f64);
        self.resume.set(it.offset);
        let _ = self.bin.set_state(gst::State::Null);
        self.bin.set_property("uri", plex.stream(&it));
        self.spinner.start();
        self.controls.show();
        self.idle.set(0);
        // Wer trotzdem auf Weiter tippt, bekommt es zu sehen.
        if !it.fits { return self.fail("Dieses Format schafft das iPad nicht: H.264 geht bis 1080p, anderes bis 720p"); }
        self.set_playing(true);
    }

    fn set_playing(&self, on: bool) {
        self.playing.set(on);
        self.idle.set(0);
        set_icon(&self.play, if on { "media-playback-pause" } else { "media-playback-start" });
        if self.bin.set_state(if on { gst::State::Playing } else { gst::State::Paused }).is_err() {
            self.fail("Wiedergabe lässt sich nicht starten");
        }
        self.report(if on { "playing" } else { "paused" });
    }

    fn position(&self) -> u64 {
        self.bin.query_position::<gst::ClockTime>().map_or(self.scale.value() as u64, |t| t.mseconds())
    }

    fn seek(&self, ms: u64) {
        let flags = gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT;
        if self.bin.seek_simple(flags, gst::ClockTime::from_mseconds(ms)).is_ok() {
            self.scale.set_value(ms as f64);
        }
    }

    fn jump(&self, by: i64) {
        self.idle.set(0);
        let max = self.scale.adjustment().upper() as i64;
        self.seek((self.position() as i64 + by).clamp(0, (max - 1000).max(0)) as u64);
    }

    fn report(&self, state: &'static str) {
        let (Some(it), Some(plex)) = (self.item(), self.plex.borrow().clone()) else { return };
        let (ms, session) = (self.scale.value() as u64, self.session.borrow().clone());
        glib::MainContext::default().spawn_local(async move { plex.progress(&it, state, ms, &session).await });
    }

    fn tick(&self) {
        if !self.active() { return; }
        if self.playing.get() && !self.dragging.get() && self.resume.get() == 0 {
            let pos = self.position() as f64;
            // Läuft der Film, darf der Kringel nicht weiterdrehen: er übermalt sonst die Bildmitte.
            if pos > self.scale.value() { self.spinner.stop(); }
            self.scale.set_value(pos);
            let video = self.item().is_some_and(|i| i.is_video());
            self.idle.set(self.idle.get() + 1);
            if self.idle.get() >= 4 && video { self.controls.hide(); }
        }
        self.ticks.set(self.ticks.get() + 1);
        if self.ticks.get() % 10 == 0 { self.report(if self.playing.get() { "playing" } else { "paused" }); }
    }

    fn message(self: &Rc<Self>, m: &gst::Message) {
        use gst::MessageView::*;
        match m.view() {
            AsyncDone(_) => {
                self.spinner.stop();
                // Der Video-Baustein liefert höchstens Displaygrösse. Grössere Bilder kommen vom Prozessor, etwa bei Halbbildern.
                if self.item().is_some_and(|i| i.fits) && self.frame_width() > 1280 {
                    let _ = self.bin.set_state(gst::State::Null);
                    return self.fail(&format!("{NEVER}1080p in diesem Format"));
                }
                let ms = self.resume.replace(0);
                if ms > 5000 { self.seek(ms); }
            }
            Buffering(b) => {
                // Beim Puffern anhalten, sonst ruckelt es im Sekundentakt.
                let full = b.percent() >= 100;
                if full { self.spinner.stop() } else { self.spinner.start() }
                if self.playing.get() {
                    // Fürs Protokoll: Der Film hat angehalten, weil das Netz nicht nachkam.
                    if !full && self.bin.current_state() == gst::State::Playing { eprintln!("Film lädt nach"); }
                    let _ = self.bin.set_state(if full { gst::State::Playing } else { gst::State::Paused });
                }
            }
            DurationChanged(_) | StreamStart(_) => {
                if let Some(d) = self.bin.query_duration::<gst::ClockTime>() { self.scale.set_range(0.0, d.mseconds().max(1000) as f64); }
            }
            Eos(_) => {
                self.scale.set_value(self.scale.adjustment().upper());
                self.end_session();
                if self.at.get() + 1 < self.queue.borrow().len() { self.load(self.at.get() + 1) } else { self.close() }
            }
            Error(e) => {
                eprintln!("Player: {} ({:?})", e.error(), e.debug());
                // Anhalten: sonst folgen weitere Fehler und verdecken den eigentlichen.
                let _ = self.bin.set_state(gst::State::Null);
                // Wer danach weiterspielt, macht dort weiter. Sonst begänne der Film von vorn, und Plex vergässe die Stelle.
                self.resume.set(self.scale.value() as u64);
                let why = e.error().to_string();
                self.fail(if why.starts_with(NEVER) { &why } else { "Wiedergabe nicht möglich" });
            }
            _ => {}
        }
    }

    /// Breite der Bilder, die gerade ankommen, 0 ohne Bild.
    fn frame_width(&self) -> i32 {
        self.bin.downcast_ref::<gst::Bin>().and_then(|b| b.by_name("ziel")).and_then(|z| z.static_pad("sink")).and_then(|p| p.current_caps())
            .and_then(|c| c.structure(0)?.get::<i32>("width").ok()).unwrap_or(0)
    }

    fn fail(&self, why: &str) {
        self.playing.set(false);
        self.spinner.stop();
        self.title.set_text(why);
        self.controls.show();
        set_icon(&self.play, "media-playback-start");
    }

    fn end_session(&self) {
        self.report("stopped");
        // Fürs Protokoll: So viele Bilder hat das iPad geschafft.
        if let Some(s) = self.bin.downcast_ref::<gst::Bin>().and_then(|b| b.by_name("ziel")).map(|z| z.property::<gst::Structure>("stats")) {
            let n = |k| s.get::<u64>(k).unwrap_or(0);
            eprintln!("Film: {} Bilder gezeigt, {} ausgelassen", n("rendered"), n("dropped"));
        }
    }

    pub fn close(&self) {
        if !self.active() { return; }
        self.end_session();
        let _ = self.bin.set_state(gst::State::Null);
        self.playing.set(false);
        self.queue.borrow_mut().clear();
        if let Some(f) = self.on_close.borrow().as_ref() { f() }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn clock() {
        assert_eq!(super::clock(65_000), "1:05");
        assert_eq!(super::clock(3_725_000), "1:02:05");
    }
}
