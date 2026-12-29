//! Kontrollblatt: folgt dem Finger vom oberen Rand und lässt sich jederzeit greifen.

use crate::spring::{project, rubberband, Spring};
use gtk::{gdk, glib, prelude::*};
use std::{cell::{Cell, RefCell}, rc::Rc};

pub struct Sheet {
    body: gtk::EventBox,
    catcher: gtk::EventBox,
    overlay: gtk::Overlay,
    pos: Cell<f64>,
    ticking: Cell<bool>,
    settled: Cell<bool>, // offen und in Ruhe
    spring: RefCell<Option<Spring>>,
}

impl Sheet {
    pub fn new(overlay: &gtk::Overlay, content: &impl IsA<gtk::Widget>) -> Rc<Self> {
        // Unsichtbare Fläche: ein Tipp neben das Blatt schliesst es.
        let catcher = gtk::EventBox::new();
        catcher.set_visible_window(false);
        catcher.set_above_child(true);
        let body = gtk::EventBox::new();
        body.style_context().add_class("sheet");
        body.add(content);
        content.show_all();
        overlay.add_overlay(&catcher);
        overlay.add_overlay(&body);
        catcher.set_no_show_all(true);
        body.set_no_show_all(true);

        let s = Rc::new(Sheet {
            body, catcher, overlay: overlay.clone(),
            pos: Cell::new(0.0), ticking: Cell::new(false), settled: Cell::new(false), spring: RefCell::new(None),
        });
        overlay.connect_get_child_position(glib::clone!(@weak s => @default-return None, move |o, w| {
            if w != s.body.upcast_ref::<gtk::Widget>() {
                return None;
            }
            let width = o.allocated_width();
            let h = s.height();
            // Inhalt gewachsen (WLAN-Liste): das offene Blatt fährt weiter aus.
            if s.settled.get() && s.pos.get() as i32 != h {
                s.settled.set(false);
                glib::idle_add_local_once(glib::clone!(@weak s => move || if s.is_open() { s.open() }));
            }
            // Über den Anschlag hinaus wird das Blatt länger statt oben eine Lücke zu lassen.
            let y = s.pos.get() as i32 - h;
            Some(gdk::Rectangle::new(0, y.min(0), width, h + y.max(0)))
        }));
        s.catcher.connect_button_press_event(glib::clone!(@weak s => @default-return glib::Propagation::Proceed, move |_, _| {
            s.close();
            glib::Propagation::Stop
        }));
        s.drag_from(&s.body);
        s
    }

    fn height(&self) -> i32 {
        self.body.preferred_height_for_width(self.overlay.allocated_width()).1.max(1)
    }

    pub fn is_open(&self) -> bool {
        self.spring.borrow().map_or(self.pos.get() > 0.0, |s| s.target > 0.0)
    }

    pub fn open(self: &Rc<Self>) { self.go(self.height() as f64, 0.0) }
    pub fn close(self: &Rc<Self>) { self.go(0.0, 0.0) }

    fn place(&self, pos: f64) {
        self.pos.set(pos);
        let shown = pos > 0.0;
        self.body.set_visible(shown);
        self.catcher.set_visible(shown);
        self.overlay.queue_allocate();
    }

    fn go(self: &Rc<Self>, target: f64, vel: f64) {
        self.settled.set(false);
        // Ein Feld im Blatt verliert die Eingabe, sonst bliebe die Tastatur stehen.
        if target == 0.0 { if let Some(w) = self.overlay.toplevel().and_then(|w| w.downcast::<gtk::Window>().ok()) { if w.focused_widget().is_some_and(|f| f.is_ancestor(&self.body)) { w.set_focus(None::<&gtk::Widget>); } } }
        let animate = gtk::Settings::default().map_or(true, |s| s.is_gtk_enable_animations());
        if !animate {
            *self.spring.borrow_mut() = None;
            self.place(target);
            return self.settled.set(target > 0.0);
        }
        // Start immer beim sichtbaren Wert, nie beim alten Ziel. Nur ein Schubs mit dem Finger federt leicht nach;
        // das Blatt wird dabei länger, damit oben keine Lücke entsteht.
        let (damping, response) = if vel > 300.0 && target > 0.0 { (0.8, 0.3) } else { (1.0, 0.35) };
        *self.spring.borrow_mut() = Some(Spring::new(self.pos.get(), vel, target, damping, response));
        if self.ticking.replace(true) {
            return;
        }
        let last = Cell::new(None::<i64>);
        self.overlay.add_tick_callback(glib::clone!(@weak self as s => @default-return glib::ControlFlow::Break, move |_, clock| {
            let now = clock.frame_time();
            let dt = last.replace(Some(now)).map_or(1.0 / 60.0, |l| (now - l) as f64 / 1e6);
            let stepped = s.spring.borrow_mut().as_mut().map(|sp| (sp.step(dt), sp.pos));
            let Some((done, pos)) = stepped else {
                // Der Finger hat übernommen.
                s.ticking.set(false);
                return glib::ControlFlow::Break;
            };
            s.place(pos.max(0.0));
            if done {
                *s.spring.borrow_mut() = None;
                s.settled.set(pos > 0.0);
                s.ticking.set(false);
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        }));
    }

    /// Ziehen auf `w` bewegt das Blatt 1:1; ein Tipp ohne Bewegung wird nicht verbraucht.
    pub fn drag_from(self: &Rc<Self>, w: &impl IsA<gtk::Widget>) {
        let g = gtk::GestureDrag::new(w);
        g.set_propagation_phase(gtk::PropagationPhase::Capture);
        let start = Rc::new(Cell::new((0.0, 0.0))); // (Finger, Blatt) beim Greifen
        let track = Rc::new(RefCell::new(Vec::<(u32, f64)>::new()));
        let active = Rc::new(Cell::new(false));

        // Fensterkoordinaten: das Blatt selbst wandert ja unter dem Finger mit.
        fn finger(g: &gtk::GestureDrag) -> Option<(u32, f64)> {
            let ev = g.last_event(g.current_sequence().as_ref())?;
            Some((ev.time(), ev.root_coords()?.1))
        }
        g.connect_drag_begin(glib::clone!(@weak self as s, @strong start, @strong track, @strong active => move |g, _, _| {
            active.set(false);
            track.borrow_mut().clear();
            if let Some(f) = finger(g) {
                start.set((f.1, s.pos.get()));
                track.borrow_mut().push(f);
            }
        }));
        g.connect_drag_update(glib::clone!(@weak self as s, @strong start, @strong track, @strong active => move |g, dx, dy| {
            let Some(f) = finger(g) else { return };
            if !active.get() {
                // Erst ab 10 px entscheiden; seitliche Züge gehören den Reglern.
                if dy.abs() < 10.0 || dx.abs() > dy.abs() { return; }
                active.set(true);
                s.settled.set(false);
                g.set_state(gtk::EventSequenceState::Claimed);
                *s.spring.borrow_mut() = None;
                start.set((f.1, s.pos.get()));
            }
            let mut t = track.borrow_mut();
            t.push(f);
            if t.len() > 5 { t.remove(0); }
            let h = s.height() as f64;
            let raw = start.get().1 + f.1 - start.get().0;
            let over = raw - h;
            s.place(if over > 0.0 { h + rubberband(over, h) } else { raw.max(0.0) });
        }));
        g.connect_drag_end(glib::clone!(@weak self as s => move |g, _, _| {
            if !active.get() { return; }
            let end = finger(g).map_or(0, |f| f.0);
            let v = velocity(&track.borrow(), end);
            let h = s.height() as f64;
            let end = s.pos.get() + project(v);
            s.go(if end > h / 2.0 { h } else { 0.0 }, v);
        }));
        // GTK-Gesten leben nur so lange wie ihre Referenz.
        unsafe { w.set_data("kiesel-drag", g) };
    }
}

/// px/s über die letzten Bewegungen; 0, wenn der Finger vor dem Loslassen (`end`, in ms) stand.
pub fn velocity(t: &[(u32, f64)], end: u32) -> f64 {
    match (t.first(), t.last()) {
        (Some(a), Some(b)) if b.0 > a.0 && b.0 - a.0 < 300 && end.wrapping_sub(b.0) < 70 => (b.1 - a.1) * 1000.0 / (b.0 - a.0) as f64,
        _ => 0.0,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn velocity_from_history() {
        assert_eq!(super::velocity(&[(100, 0.0), (150, 50.0)], 160), 1000.0);
        assert_eq!(super::velocity(&[(100, 0.0), (150, 50.0)], 400), 0.0); // angehalten, dann losgelassen
        assert_eq!(super::velocity(&[(100, 0.0)], 100), 0.0);
        assert_eq!(super::velocity(&[(100, 0.0), (900, 50.0)], 900), 0.0);
    }
}
