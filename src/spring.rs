//! Bewegung: Feder mit Geschwindigkeit, Schwung-Projektion, Gummiband.

#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub pos: f64,
    pub vel: f64,
    pub target: f64,
    damping: f64,
    omega: f64,
}

impl Spring {
    /// `damping` 1.0 = ohne Überschwingen, `response` in Sekunden.
    pub fn new(pos: f64, vel: f64, target: f64, damping: f64, response: f64) -> Self {
        Spring { pos, vel, target, damping, omega: std::f64::consts::TAU / response }
    }

    /// Ein Bild weiter; `true`, sobald die Feder ruht.
    pub fn step(&mut self, dt: f64) -> bool {
        // Kleine Teilschritte: bleibt auch stabil, wenn das iPad Bilder auslässt.
        let n = (dt / 0.004).ceil().clamp(1.0, 64.0);
        let h = dt.min(0.256) / n;
        for _ in 0..n as u32 {
            let acc = self.omega * self.omega * (self.target - self.pos)
                - 2.0 * self.damping * self.omega * self.vel;
            self.vel += acc * h;
            self.pos += self.vel * h;
        }
        let rest = (self.target - self.pos).abs() < 0.5 && self.vel.abs() < 10.0;
        if rest {
            self.pos = self.target;
            self.vel = 0.0;
        }
        rest
    }
}

/// Rollen mit Schwung: läuft aus wie auf iOS und federt an den Enden zurück.
#[derive(Default, Clone, Copy, Debug)]
pub struct Glide { pub pos: f64, pub vel: f64, pub max: f64, spring: Option<Spring> }

impl Glide {
    /// Der Finger greift zu: sofort stehen bleiben.
    pub fn stop(&mut self) { self.vel = 0.0; self.spring = None; }

    /// Folgt dem Finger. Jenseits der Enden mit Widerstand, `size` ist die Höhe des Fensters.
    pub fn drag(&mut self, raw: f64, size: f64) {
        self.pos = if raw < 0.0 { -rubberband(-raw, size) } else if raw > self.max { self.max + rubberband(raw - self.max, size) } else { raw };
    }

    /// Springt oder gleitet zu einer Stelle.
    pub fn go(&mut self, to: f64) { self.spring = Some(Spring::new(self.pos, self.vel, to.clamp(0.0, self.max), 1.0, 0.4)); }

    /// Ein Bild weiter; `true`, sobald alles ruht.
    pub fn step(&mut self, dt: f64) -> bool {
        const FADE: f64 = 2.002; // je Sekunde, entspricht iOS' 0.998 je Millisekunde
        if self.spring.is_none() {
            let keep = (-FADE * dt.min(0.1)).exp();
            self.pos += self.vel * (1.0 - keep) / FADE;
            self.vel *= keep;
            if (0.0..=self.max).contains(&self.pos) { return if self.vel.abs() < 12.0 { self.vel = 0.0; true } else { false }; }
            // Über das Ende hinaus: Die Feder übernimmt mit dem Schwung, den es noch hat.
            self.go(self.pos);
        }
        let Some(s) = &mut self.spring else { return true };
        let done = s.step(dt);
        (self.pos, self.vel) = (s.pos, s.vel);
        if done { self.spring = None; }
        done
    }
}

/// Wie weit eine Geste mit dieser Geschwindigkeit (px/s) noch gleiten würde.
pub fn project(velocity: f64) -> f64 {
    const RATE: f64 = 0.998;
    velocity / 1000.0 * RATE / (1.0 - RATE)
}

/// Widerstand jenseits einer Grenze: folgt immer weniger, je weiter man zieht.
pub fn rubberband(over: f64, dim: f64) -> f64 {
    over * dim * 0.55 / (dim + 0.55 * over.abs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settle(mut s: Spring, dt: f64) -> (f64, f64) {
        let mut max = s.pos;
        for _ in 0..(3.0 / dt) as usize {
            if s.step(dt) {
                return (s.pos, max);
            }
            max = max.max(s.pos);
        }
        panic!("Feder kommt nicht zur Ruhe: {s:?}");
    }

    #[test]
    fn settles_without_overshoot_at_any_frame_rate() {
        for dt in [1.0 / 60.0, 1.0 / 20.0, 0.2] {
            let (end, max) = settle(Spring::new(0.0, 0.0, 300.0, 1.0, 0.35), dt);
            assert_eq!(end, 300.0);
            assert!(max <= 300.5, "{max}");
        }
    }

    #[test]
    fn keeps_finger_velocity() {
        let mut s = Spring::new(100.0, 900.0, 300.0, 1.0, 0.35);
        s.step(0.001);
        assert!(s.vel > 850.0);
    }

    #[test]
    fn glides_and_bounces() {
        let run = |mut g: Glide| { let mut out: f64 = 0.0; for _ in 0..1200 { let done = g.step(1.0 / 60.0); out = out.max(g.pos - g.max).max(-g.pos); if done { return (g.pos, out) } } panic!("{g:?}") };
        // Läuft so weit, wie die Projektion sagt, wenn genug Platz ist
        let (end, over) = run(Glide { vel: 1000.0, max: 5000.0, ..Default::default() });
        assert!((end - project(1000.0)).abs() < 10.0 && over <= 0.0, "{end}");
        // Am Ende: etwas darüber hinaus, dann genau aufs Ende zurück
        let (end, over) = run(Glide { pos: 450.0, vel: 3000.0, max: 500.0, ..Default::default() });
        assert!(end == 500.0 && over > 10.0 && over < 300.0, "{end} {over}");
        let (end, _) = run(Glide { pos: -80.0, max: 500.0, ..Default::default() });
        assert_eq!(end, 0.0);
        let mut g = Glide { max: 500.0, ..Default::default() };
        g.drag(-200.0, 900.0);
        assert!(g.pos < -60.0 && g.pos > -120.0);
    }

    #[test]
    fn flick_and_rubberband() {
        assert!(project(1000.0) > 400.0 && project(-1000.0) < -400.0);
        assert!(rubberband(100.0, 400.0) < 55.0);
        assert!(rubberband(5000.0, 400.0) < 400.0);
    }
}
