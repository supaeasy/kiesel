//! Filmbilder direkt in den Bildspeicher des Displays schreiben.
//!
//! Der Weg über GTK, Fenstersystem und OpenGL schafft auf dem iPad mini nur wenige Bilder je
//! Sekunde. Hier wird das Bild in einem Durchgang verkleinert, umgefärbt und gedreht. Der Speicher
//! gehört dem Fenstersystem; das zeichnet nur, wenn sich in einem Fenster etwas ändert.

use std::{ffi::{c_int, c_ulong, c_void}, fs::File, os::fd::AsRawFd};

extern "C" {
    fn ioctl(fd: c_int, req: c_ulong, ...) -> c_int;
    fn mmap(a: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
    fn munmap(a: *mut c_void, len: usize) -> c_int;
}

/// Schaltet das Vorausladen im L2-Cache ein, sonst reicht das Tempo nicht für 720p (etwa 10 statt 24 Bilder je Sekunde).
/// Neuere Cascadia-Kernel setzen für dieses iPad dieselben Werte (dts/p105ap.dts), dann ändert das hier nichts.
pub fn prefetch() {
    use std::os::unix::fs::OpenOptionsExt;
    if !std::fs::read("/proc/device-tree/compatible").is_ok_and(|c| c.starts_with(b"apple,p105ap\0")) { return; }
    const O_SYNC: i32 = 0x101000;
    let Ok(mem) = File::options().read(true).write(true).custom_flags(O_SYNC).open("/dev/mem") else { return };
    // Sicher: nur auf diesem Modell, dort liegt an der Adresse der Cache-Baustein (die Kennung wird geprüft).
    unsafe {
        let p = mmap(std::ptr::null_mut(), 4096, 3, 1, mem.as_raw_fd(), 0x3e00_0000);
        if p as isize == -1 { return; }
        let (id, ctrl) = (p.cast::<u32>(), p.cast::<u32>().add(0xf60 / 4));
        if id.read_volatile() == 0x4100_c4c7 { ctrl.write_volatile(ctrl.read_volatile() & !0x1f | 0x3000_0005); }
        munmap(p, 4096);
    }
}

/// Ein Bild im Format I420.
/// `hd`: Farben nach BT.709 statt BT.601.
pub struct Frame<'a> { pub w: usize, pub h: usize, pub planes: [&'a [u8]; 3], pub strides: [usize; 3], pub hd: bool }

/// Lage des Displays, wie Cascadias autorotate sie nennt.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Turn { Normal, Left, Inverted, Right }

impl Turn {
    pub fn now() -> Self {
        match std::fs::read_to_string("/run/cascadia-rotation").unwrap_or_default().trim() {
            "left" => Turn::Left, "right" => Turn::Right, "inverted" => Turn::Inverted, _ => Turn::Normal,
        }
    }
}

/// Zielspeicher: Hochformat, 32 Bit je Punkt, `pitch` in Punkten.
pub struct Target<'a> { pub px: &'a mut [u32], pub w: usize, pub h: usize, pub pitch: usize }

const LINES: usize = 8;

#[derive(Default)]
pub struct Painter { xs: Vec<u32>, luma: Vec<Eight>, chroma: Vec<Eight>, y: Vec<u8>, u: Vec<u8>, v: Vec<u8>, strip: Vec<u32> }

/// Acht Bildpunkte auf einmal holen: ab `base` in der Zeile, von dort die Abstände `idx`.
#[repr(C)]
struct Eight { base: u32, idx: [u8; 8] }

/// Grösse des Films im Display, Seitenverhältnis `num/den` je Bildpunkt eingerechnet.
pub fn fit(w: usize, h: usize, par: (usize, usize), dw: usize, dh: usize) -> (usize, usize) {
    // In 64 bit: `par` kann sechsstellig sein, und das iPad rechnet `usize` mit 32.
    let (aw, ah, sw, sh) = (w as u64 * par.0.max(1) as u64, h as u64 * par.1.max(1) as u64, dw as u64, dh as u64);
    if aw * sh >= ah * sw { (dw, ((sw * ah / aw) as usize).clamp(1, dh)) } else { (((sh * aw / ah) as usize).clamp(1, dw), dh) }
}

impl Painter {
    /// Malt `f` mittig ins Display, höchstens bis zur Zeile `bottom` (aus Sicht des Betrachters).
    pub fn paint(&mut self, f: &Frame, par: (usize, usize), t: &mut Target, turn: Turn, bottom: usize) {
        let side = matches!(turn, Turn::Left | Turn::Right);
        let (sw, sh) = if side { (t.h, t.w) } else { (t.w, t.h) };
        let (dw, dh) = fit(f.w, f.h, par, sw, sh);
        let (x0, y0) = ((sw - dw) / 2, (sh - dh) / 2);
        self.xs.clear();
        self.xs.extend((0..dw).map(|x| (x * f.w / dw) as u32));
        eights(&self.xs, 0, &mut self.luma);
        eights(&self.xs, 1, &mut self.chroma);
        for b in [&mut self.y, &mut self.u, &mut self.v] { b.resize(dw, 0); }
        self.strip.resize(dw * LINES, 0);
        let fac = factors(f.hd);
        let end = dh.min(bottom.saturating_sub(y0));
        let mut chroma = usize::MAX;
        for line in (0..end).step_by(LINES) {
            let n = LINES.min(end - line);
            for k in 0..n {
                let sy = (line + k) * f.h / dh;
                let row = |p: usize, y: usize| &f.planes[p][y * f.strides[p]..];
                pick(&mut self.y, row(0, sy), &self.xs, 0, &self.luma);
                // Zwei Zeilen teilen sich die Farbe.
                if sy / 2 != chroma {
                    chroma = sy / 2;
                    pick(&mut self.u, row(1, chroma), &self.xs, 1, &self.chroma);
                    pick(&mut self.v, row(2, chroma), &self.xs, 1, &self.chroma);
                }
                color(&self.y, &self.u, &self.v, &mut self.strip[k * dw..(k + 1) * dw], &fac);
            }
            let vy = y0 + line;
            if side { columns(&self.strip, dw, n, t, turn == Turn::Left, x0, vy); continue; }
            for k in 0..n {
                let l = &mut self.strip[k * dw..(k + 1) * dw];
                let at = if turn == Turn::Normal { (vy + k) * t.pitch + x0 } else {
                    l.reverse();
                    (t.h - 1 - vy - k) * t.pitch + t.w - x0 - dw
                };
                t.px[at..at + dw].copy_from_slice(l);
            }
        }
    }
}

/// Schwärzt das Display bis zur Zeile `bottom` (aus Sicht des Betrachters), etwa nach dem Drehen.
pub fn clear(t: &mut Target, turn: Turn, bottom: usize) {
    let side = matches!(turn, Turn::Left | Turn::Right);
    let n = bottom.min(if side { t.w } else { t.h });
    let (rows, columns) = match turn {
        Turn::Normal => (0..n, 0..t.w), Turn::Inverted => (t.h - n..t.h, 0..t.w),
        Turn::Left => (0..t.h, 0..n), Turn::Right => (0..t.h, t.w - n..t.w),
    };
    for y in rows { t.px[y * t.pitch + columns.start..y * t.pitch + columns.end].fill(0); }
}

/// Querformat: `n` fertige Zeilen als Spalten ins Display schreiben.
fn columns(strip: &[u32], dw: usize, n: usize, t: &mut Target, left: bool, x0: usize, vy: usize) {
    assert!(strip.len() >= dw * LINES && x0 + dw <= t.h && vy + n <= t.w && t.w <= t.pitch && t.px.len() >= t.h * t.pitch);
    #[allow(unused_mut)]
    let mut from = 0;
    #[cfg(target_arch = "arm")]
    while n == LINES && from + 8 <= dw {
        // Sicher: acht Zeilen mit je acht Punkten ab `from` und das Zielfeld liegen in den oben geprüften Grenzen.
        unsafe {
            let (s, step) = if left { (strip.as_ptr().add(from), dw as isize * 4) } else { (strip.as_ptr().add(7 * dw + from), dw as isize * -4) };
            let x = x0 + from;
            let (at, down) = if left { ((t.h - 1 - x) * t.pitch + vy, t.pitch as isize * -4) } else { (x * t.pitch + t.w - vy - 8, t.pitch as isize * 4) };
            turn8(s, step, t.px.as_mut_ptr().add(at), down);
        }
        from += 8;
    }
    for x in from..dw {
        for k in 0..n {
            let at = if left { (t.h - 1 - x0 - x) * t.pitch + vy + k } else { (x0 + x) * t.pitch + t.w - 1 - vy - k };
            t.px[at] = strip[k * dw + x];
        }
    }
}

/// Acht mal acht Punkte kippen: Zeilen werden Spalten. Schrittweiten in Byte.
#[cfg(target_arch = "arm")]
#[inline(always)]
unsafe fn turn8(src: *const u32, step: isize, out: *mut u32, down: isize) {
    std::arch::asm!(
        "vld1.32 {{d0, d1, d2, d3}}, [{p}], {s}", "vld1.32 {{d4, d5, d6, d7}}, [{p}], {s}",
        "vld1.32 {{d8, d9, d10, d11}}, [{p}], {s}", "vld1.32 {{d12, d13, d14, d15}}, [{p}], {s}",
        "vld1.32 {{d16, d17, d18, d19}}, [{p}], {s}", "vld1.32 {{d20, d21, d22, d23}}, [{p}], {s}",
        "vld1.32 {{d24, d25, d26, d27}}, [{p}], {s}", "vld1.32 {{d28, d29, d30, d31}}, [{p}]",
        "vtrn.32 q0, q2", "vtrn.32 q4, q6", "vtrn.32 q1, q3", "vtrn.32 q5, q7",
        "vtrn.32 q8, q10", "vtrn.32 q12, q14", "vtrn.32 q9, q11", "vtrn.32 q13, q15",
        "vswp d1, d8", "vswp d5, d12", "vswp d3, d10", "vswp d7, d14",
        "vswp d17, d24", "vswp d21, d28", "vswp d19, d26", "vswp d23, d30",
        "vst1.32 {{d0, d1}}, [{a}], {w}", "vst1.32 {{d16, d17}}, [{b}], {w}", "vst1.32 {{d4, d5}}, [{a}], {w}", "vst1.32 {{d20, d21}}, [{b}], {w}",
        "vst1.32 {{d8, d9}}, [{a}], {w}", "vst1.32 {{d24, d25}}, [{b}], {w}", "vst1.32 {{d12, d13}}, [{a}], {w}", "vst1.32 {{d28, d29}}, [{b}], {w}",
        "vst1.32 {{d2, d3}}, [{a}], {w}", "vst1.32 {{d18, d19}}, [{b}], {w}", "vst1.32 {{d6, d7}}, [{a}], {w}", "vst1.32 {{d22, d23}}, [{b}], {w}",
        "vst1.32 {{d10, d11}}, [{a}], {w}", "vst1.32 {{d26, d27}}, [{b}], {w}", "vst1.32 {{d14, d15}}, [{a}]", "vst1.32 {{d30, d31}}, [{b}]",
        p = inout(reg) src => _, s = in(reg) step, a = inout(reg) out => _, b = inout(reg) out.add(4) => _, w = in(reg) down,
        out("q0") _, out("q1") _, out("q2") _, out("q3") _, out("q4") _, out("q5") _, out("q6") _, out("q7") _,
        out("q8") _, out("q9") _, out("q10") _, out("q11") _, out("q12") _, out("q13") _, out("q14") _, out("q15") _,
        options(nostack, preserves_flags));
}

/// Tabelle für `pick`: nur solange acht Punkte in sechzehn Byte der Zeile liegen.
fn eights(xs: &[u32], half: u32, out: &mut Vec<Eight>) {
    out.clear();
    out.extend(xs.chunks_exact(8).map_while(|c| {
        let base = c[0] >> half;
        ((c[7] >> half) - base < 16).then(|| Eight { base, idx: std::array::from_fn(|i| ((c[i] >> half) - base) as u8) })
    }));
}

/// Verkleinern: aus der Zeile `src` die Punkte `xs` holen, bei Farbe mit halber Breite.
fn pick(out: &mut [u8], src: &[u8], xs: &[u32], half: u32, eights: &[Eight]) {
    // xs steigt an, also genügt eine Prüfung am Ende.
    assert!(out.len() == xs.len() && eights.len() * 8 <= xs.len() && xs.last().map_or(true, |&x| ((x >> half) as usize) < src.len()));
    #[allow(unused_mut)]
    let mut from = 0;
    #[cfg(target_arch = "arm")]
    {
        // Gruppen, deren sechzehn Byte noch ganz in der Zeile liegen, paarweise.
        let pairs = eights.iter().rposition(|e| e.base as usize + 16 <= src.len()).map_or(0, |i| (i + 1) / 2);
        // Sicher: eben geprüft; geschrieben werden 16 Byte je Paar, höchstens `xs.len()`.
        if pairs > 0 {
            unsafe {
                std::arch::asm!("2:",
                    "ldr {b}, [{e}], #4", "vld1.8 {{d4}}, [{e}]!", "add {b}, {b}, {s}", "vld1.8 {{d0, d1}}, [{b}]",
                    "ldr {b}, [{e}], #4", "vld1.8 {{d5}}, [{e}]!", "add {b}, {b}, {s}", "vld1.8 {{d2, d3}}, [{b}]",
                    "vtbl.8 d6, {{d0, d1}}, d4", "vtbl.8 d7, {{d2, d3}}, d5",
                    "subs {n}, {n}, #1", "vst1.8 {{d6, d7}}, [{o}]!", "bne 2b",
                    b = out(reg) _, e = inout(reg) eights.as_ptr() => _, s = in(reg) src.as_ptr(), o = inout(reg) out.as_mut_ptr() => _, n = inout(reg) pairs => _,
                    out("q0") _, out("q1") _, out("q2") _, out("q3") _, options(nostack));
            }
        }
        from = pairs * 16;
    }
    for (o, &x) in out[from..].iter_mut().zip(&xs[from..]) { *o = unsafe { *src.get_unchecked((x >> half) as usize) }; }
}

/// Faktoren (mal 64) für Rot aus V, Grün aus U, Grün aus V, Blau aus U.
fn factors(hd: bool) -> [i16; 4] { if hd { [115, 14, 34, 135] } else { [102, 25, 52, 129] } }

/// YUV nach RGB.
fn color(y: &[u8], u: &[u8], v: &[u8], out: &mut [u32], f: &[i16; 4]) {
    let n = out.len();
    let (y, u, v) = (&y[..n], &u[..n], &v[..n]);
    #[allow(unused_mut)]
    let mut from = 0;
    #[cfg(target_arch = "arm")]
    if n >= 16 {
        from = n / 16 * 16;
        // Dasselbe wie `color1`, sechzehn Punkte verschränkt, damit kein Schritt auf den vorigen wartet.
        // Sicher: gelesen und geschrieben werden genau `from` Einträge.
        unsafe {
            std::arch::asm!(
                "vld1.16 {{d0}}, [{f}]", "vmov.i16 d1, #75", "vmov.i8 d2, #16", "vmov.i8 d3, #128",
                "2:", "vld1.8 {{d4, d5}}, [{y}]!", "vld1.8 {{d6, d7}}, [{u}]!", "vld1.8 {{d8, d9}}, [{v}]!",
                "vsubl.u8 q5, d4, d2", "vsubl.u8 q6, d5, d2", "vsubl.u8 q7, d6, d3", "vsubl.u8 q8, d7, d3", "vsubl.u8 q9, d8, d3", "vsubl.u8 q10, d9, d3",
                "vmul.i16 q5, q5, d1[0]", "vmul.i16 q6, q6, d1[0]", "vmul.i16 q11, q9, d0[0]", "vmul.i16 q12, q10, d0[0]",
                "vmul.i16 q13, q7, d0[1]", "vmul.i16 q14, q8, d0[1]", "vmul.i16 q9, q9, d0[2]", "vmul.i16 q10, q10, d0[2]",
                "vmul.i16 q7, q7, d0[3]", "vmul.i16 q8, q8, d0[3]",
                "vqadd.s16 q11, q5, q11", "vqadd.s16 q12, q6, q12", "vqsub.s16 q13, q5, q13", "vqsub.s16 q14, q6, q14",
                "vqadd.s16 q7, q5, q7", "vqadd.s16 q8, q6, q8", "vqsub.s16 q13, q13, q9", "vqsub.s16 q14, q14, q10",
                "vqshrun.s16 d6, q11, #6", "vqshrun.s16 d10, q12, #6", "vqshrun.s16 d4, q7, #6", "vqshrun.s16 d8, q8, #6",
                "vqshrun.s16 d5, q13, #6", "vqshrun.s16 d9, q14, #6", "vmov.i8 d7, #0", "vmov.i8 d11, #0",
                "subs {n}, {n}, #16", "vst4.8 {{d4, d5, d6, d7}}, [{o}]!", "vst4.8 {{d8, d9, d10, d11}}, [{o}]!", "bne 2b",
                y = inout(reg) y.as_ptr() => _, u = inout(reg) u.as_ptr() => _, v = inout(reg) v.as_ptr() => _, f = in(reg) f.as_ptr(),
                o = inout(reg) out.as_mut_ptr() => _, n = inout(reg) from => _,
                out("q0") _, out("q1") _, out("q2") _, out("q3") _, out("q4") _, out("q5") _, out("q6") _, out("q7") _,
                out("q8") _, out("q9") _, out("q10") _, out("q11") _, out("q12") _, out("q13") _, out("q14") _, options(nostack));
        }
    }
    for i in from..n { out[i] = color1(y[i], u[i], v[i], f); }
}

fn color1(y: u8, u: u8, v: u8, f: &[i16; 4]) -> u32 {
    let c = (y as i16 - 16) * 75;
    let (d, e) = (u as i16 - 128, v as i16 - 128);
    let q = |x: i16| (x >> 6).clamp(0, 255) as u32;
    q(c.saturating_add(e * f[0])) << 16 | q(c.saturating_sub(d * f[1]).saturating_sub(e * f[2])) << 8 | q(c.saturating_add(d * f[3]))
}

struct Map { fb: u32, handle: u32, ptr: *mut u32, w: usize, h: usize, pitch: usize }

pub struct Screen { card: File, crtc: u32, maps: Vec<Map>, age: u32 }

// Sicher: die Zeiger gelten im ganzen Programm, und nur der Besitzer benutzt sie.
unsafe impl Send for Screen {}

const fn iowr(nr: c_ulong, size: usize) -> c_ulong { 0xC000_0000 | (size as c_ulong) << 16 | 0x6400 | nr }

impl Screen {
    pub fn open() -> Result<Self, String> {
        let card = File::options().read(true).write(true).open("/dev/dri/card0").map_err(|e| format!("Display: {e}"))?;
        let mut ids = [0u32; 8];
        let mut r = [0u32; 16]; // drm_mode_card_res: vier Zeiger, dann Anzahlen
        let p = (ids.as_mut_ptr() as usize as u64).to_ne_bytes();
        r[2] = u32::from_ne_bytes(p[..4].try_into().unwrap());
        r[3] = u32::from_ne_bytes(p[4..].try_into().unwrap());
        r[9] = ids.len() as u32;
        // Sicher: der Kern schreibt höchstens `count` Nummern in `ids` und 64 Byte in `r`.
        if unsafe { ioctl(card.as_raw_fd(), iowr(0xA0, 64), r.as_mut_ptr()) } != 0 || r[9] == 0 { return Err("Kein Display gefunden".into()); }
        Ok(Screen { card, crtc: ids[0], maps: Vec::new(), age: 0 })
    }

    /// Der Speicher, den das Display gerade zeigt, mit `all` auch die übrigen des Fenstersystems.
    pub fn targets(&mut self, all: bool) -> Vec<Target<'_>> {
        let Some(fb) = self.front() else { return Vec::new() };
        // Sicher: jeder Bereich ist in `front` genau so abgebildet, jeder ein eigener, und lebt bis `forget`.
        self.maps.iter().filter(|m| all || m.fb == fb)
            .map(|m| Target { px: unsafe { std::slice::from_raw_parts_mut(m.ptr, m.pitch * m.h) }, w: m.w, h: m.h, pitch: m.pitch }).collect()
    }

    fn front(&mut self) -> Option<u32> {
        // Nummern werden wiederverwendet, deshalb alle paar Sekunden neu nachsehen.
        self.age += 1;
        if self.age > 100 { self.forget(); }
        let fd = self.card.as_raw_fd();
        let mut c = [0u32; 26]; // drm_mode_crtc
        c[3] = self.crtc;
        if unsafe { ioctl(fd, iowr(0xA1, 104), c.as_mut_ptr()) } != 0 || c[4] == 0 { return None; }
        let fb = c[4];
        if !self.maps.iter().any(|m| m.fb == fb) {
            let mut f = [fb, 0, 0, 0, 0, 0, 0]; // drm_mode_fb_cmd: fb, w, h, pitch, bpp, depth, handle
            if unsafe { ioctl(fd, iowr(0xAD, 28), f.as_mut_ptr()) } != 0 || f[4] != 32 || f[6] == 0 { return None; }
            let mut d = [f[6], 0, 0, 0]; // drm_mode_map_dumb
            let ok = unsafe { ioctl(fd, iowr(0xB3, 16), d.as_mut_ptr()) } == 0;
            let off = (d[2] as u64 | (d[3] as u64) << 32) as i64;
            let ptr = if ok { unsafe { mmap(std::ptr::null_mut(), (f[3] * f[2]) as usize, 3, 1, fd, off) } } else { usize::MAX as *mut c_void };
            if ptr as usize == usize::MAX { self.close(f[6]); return None; }
            self.maps.push(Map { fb, handle: f[6], ptr: ptr.cast(), w: f[1] as usize, h: f[2] as usize, pitch: f[3] as usize / 4 });
        }
        Some(fb)
    }

    fn close(&self, handle: u32) { unsafe { ioctl(self.card.as_raw_fd(), 0x4008_6409, [handle, 0].as_ptr()); } }

    pub fn forget(&mut self) {
        self.age = 0;
        for m in std::mem::take(&mut self.maps) {
            unsafe { munmap(m.ptr.cast(), m.pitch * 4 * m.h); }
            self.close(m.handle);
        }
    }
}

impl Drop for Screen { fn drop(&mut self) { self.forget(); } }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes() {
        assert_eq!(fit(1920, 816, (1, 1), 1024, 768), (1024, 435));
        assert_eq!(fit(640, 480, (1, 1), 768, 1024), (768, 576));
        assert_eq!(fit(720, 576, (64, 45), 1024, 768), (1024, 576));
        assert_eq!(fit(1024, 552, (33051, 33152), 1024, 768), (1024, 553)); // 1916x1036, läuft in 32 bit über
    }

    #[test]
    fn colors() {
        let (sd, hd) = (factors(false), factors(true));
        assert_eq!(color1(16, 128, 128, &sd), 0);
        assert_eq!(color1(235, 128, 128, &hd), 0xffffff);
        let mut out = [0u32; 19];
        color(&[81; 19], &[90; 19], &[240; 19], &mut out, &sd);
        assert!(out.iter().all(|&c| c >> 16 > 0xf8 && c & 0xffff < 0x0808), "{:x}", out[0]);
        // Alle Randwerte: der schnelle und der einfache Weg müssen gleich rechnen.
        for a in (0..=255).step_by(15) { for b in (0..=255).step_by(15) { for c in (0..=255).step_by(15) {
            let mut o = [0u32; 16];
            color(&[a as u8; 16], &[b as u8; 16], &[c as u8; 16], &mut o, &hd);
            assert_eq!(o, [color1(a as u8, b as u8, c as u8, &hd); 16]);
        } } }
    }

    /// Links oben ist im Film weiss, der Rest schwarz: landet die Ecke bei jeder Lage richtig?
    #[test]
    fn turns() {
        let (w, h) = (64, 48);
        let mut y = vec![16u8; w * h];
        for r in 0..8 { y[r * w..r * w + 8].fill(235); }
        let c = vec![128u8; w * h / 4];
        for (turn, corner) in [(Turn::Normal, (0, 0)), (Turn::Inverted, (47, 63)), (Turn::Left, (0, 63)), (Turn::Right, (47, 0))] {
            let mut px = vec![7u32; 50 * 64];
            let (dw, dh) = (48, 64);
            Painter::default().paint(&Frame { w, h, planes: [&y, &c, &c], strides: [w, w / 2, w / 2], hd: false }, (1, 1),
                &mut Target { px: &mut px, w: dw, h: dh, pitch: 50 }, turn, 999);
            let side = matches!(turn, Turn::Left | Turn::Right);
            // Hochformat: 48 x 36, mittig ab Zeile 14.
            let (cx, cy) = if side { corner } else { (corner.0, if turn == Turn::Normal { 14 } else { 49 }) };
            assert_eq!(px[cy * 50 + cx], 0xffffff, "{turn:?}");
            assert_eq!(px.iter().filter(|&&p| p == 0xffffff).count(), if side { 64 } else { 36 }, "{turn:?}");
            assert!((0..64).all(|r| px[r * 50 + 48] == 7), "über den Rand gemalt");
        }
    }

    #[test]
    fn clears() {
        for (turn, kept) in [(Turn::Normal, (0, 9)), (Turn::Inverted, (0, 0)), (Turn::Left, (5, 0)), (Turn::Right, (0, 0))] {
            let mut px = vec![7u32; 8 * 10];
            clear(&mut Target { px: &mut px, w: 6, h: 10, pitch: 8 }, turn, 5);
            let side = matches!(turn, Turn::Left | Turn::Right);
            assert_eq!(px.iter().filter(|&&p| p == 0).count(), if side { 50 } else { 30 }, "{turn:?}");
            assert_eq!(px[kept.1 * 8 + kept.0], 7, "{turn:?}");
        }
    }

    /// Ein buntes Bild in krummen Grössen: jeder Punkt muss der einfachen Rechnung entsprechen.
    #[test]
    fn every_pixel() {
        for (w, h) in [(320, 180), (99, 71), (30, 16)] {
            let (sw, sc) = (w + 5, w / 2 + 3);
            let mk = |n: usize, m: usize| (0..n).map(|i| (i * m % 251) as u8).collect::<Vec<_>>();
            let (y, u, v) = (mk(sw * h, 7), mk(sc * h.div_ceil(2), 11), mk(sc * h.div_ceil(2), 13));
            let f = Frame { w, h, planes: [&y, &u, &v], strides: [sw, sc, sc], hd: false };
            let (pw, ph) = (150, 201);
            for turn in [Turn::Normal, Turn::Inverted, Turn::Left, Turn::Right] {
                let side = matches!(turn, Turn::Left | Turn::Right);
                let (dw, dh) = if side { fit(w, h, (1, 1), ph, pw) } else { fit(w, h, (1, 1), pw, ph) };
                let (x0, y0) = if side { ((ph - dw) / 2, (pw - dh) / 2) } else { ((pw - dw) / 2, (ph - dh) / 2) };
                let mut px = vec![7u32; pw * ph];
                Painter::default().paint(&f, (1, 1), &mut Target { px: &mut px, w: pw, h: ph, pitch: pw }, turn, y0 + dh - 3);
                for r in 0..dh { for c in 0..dw {
                    let (vx, vy) = (x0 + c, y0 + r);
                    let (px_x, px_y) = match turn {
                        Turn::Normal => (vx, vy), Turn::Inverted => (pw - 1 - vx, ph - 1 - vy),
                        Turn::Left => (vy, ph - 1 - vx), Turn::Right => (pw - 1 - vy, vx),
                    };
                    let (sx, sy) = (c * w / dw, r * h / dh);
                    let want = if r >= dh - 3 { 7 } else { color1(y[sy * sw + sx], u[sy / 2 * sc + sx / 2], v[sy / 2 * sc + sx / 2], &factors(false)) };
                    assert_eq!(px[px_y * pw + px_x], want, "{w}x{h} {turn:?} Spalte {c} Zeile {r}");
                } }
            }
        }
    }
}
