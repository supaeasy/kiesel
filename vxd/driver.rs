//! Treiber für den Video-Baustein VXD390 im iPad mini 1: H.264 bis 1080p.
//!
//! Läuft als normales Programm (root): Register über /dev/mem, zusammenhängender Speicher über den
//! Grafiktreiber. Der Ablauf folgt Apples Treiber, siehe NOTIZEN.md. Kiesel und das Prüfprogramm
//! `vxd` benutzen dieselbe Datei.

pub mod h264;

use h264::{Kind, Picture, Slice, Sps, Weight};
use std::{ffi::{c_int, c_ulong, c_void}, fs::File, os::{fd::AsRawFd, unix::fs::OpenOptionsExt}, time::{Duration, Instant}};

type Res<T> = Result<T, String>;

extern "C" {
    fn ioctl(fd: c_int, req: c_ulong, ...) -> c_int;
    fn mmap(a: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, off: i64) -> *mut c_void;
    fn munmap(a: *mut c_void, len: usize) -> c_int;
}

const fn iowr(nr: u32, size: u32) -> c_ulong { (0xc000_6400 | size << 16 | nr) as c_ulong }

/// Eingeblendeter Speicher, nur 32-bit-weise.
struct Map { p: *mut u32, len: usize }

// Sicher: Der Zeiger gilt im ganzen Programm, und nur der Besitzer benutzt ihn.
unsafe impl Send for Map {}

impl Drop for Map { fn drop(&mut self) { unsafe { munmap(self.p.cast(), self.len); } } }

impl Map {
    fn new(fd: c_int, off: i64, len: usize) -> Res<Self> {
        let p = unsafe { mmap(std::ptr::null_mut(), len, 3, 1, fd, off) };
        if p as isize == -1 { return Err(format!("mmap {off:#x}: {}", std::io::Error::last_os_error())); }
        Ok(Map { p: p.cast(), len })
    }
    fn at(&self, off: u32) -> *mut u32 {
        assert!(off % 4 == 0 && (off as usize) < self.len, "Zugriff ausserhalb: {off:#x}");
        unsafe { self.p.add(off as usize / 4) }
    }
    fn get(&self, off: u32) -> u32 { unsafe { self.at(off).read_volatile() } }
    fn set(&self, off: u32, v: u32) { unsafe { self.at(off).write_volatile(v) } }
    /// Schreibt Bytes ab einer durch 4 teilbaren Stelle, der Rest des letzten Wortes wird null.
    fn put(&self, off: u32, bytes: &[u8]) {
        if bytes.is_empty() { return; }
        self.at((off + bytes.len() as u32 - 1) & !3);
        let to = self.at(off);
        let mut parts = bytes.chunks_exact(4);
        // Sicher: Anfang und Ende sind eben geprüft.
        for (i, c) in parts.by_ref().enumerate() { unsafe { to.add(i).write_volatile(u32::from_ne_bytes(c.try_into().unwrap())); } }
        let rest = parts.remainder();
        if !rest.is_empty() {
            let mut w = [0; 4];
            w[..rest.len()].copy_from_slice(rest);
            self.set(off + (bytes.len() - rest.len()) as u32, u32::from_le_bytes(w));
        }
    }
    /// Liest eine Zeile, deren Länge durch 64 teilbar ist. Der Speicher ist ungepuffert, deshalb 64 Byte je Zugriff.
    fn take(&self, off: u32, out: &mut [u8]) {
        assert!(!out.is_empty() && out.len() % 64 == 0 && off % 64 == 0);
        self.at(off + out.len() as u32 - 4);
        let from = self.at(off);
        // Sicher: Anfang und Ende sind eben geprüft.
        #[cfg(target_arch = "arm")]
        unsafe {
            std::arch::asm!("2:", "vldmia {s}!, {{d0-d7}}", "subs {n}, {n}, #64", "vst1.8 {{d0, d1, d2, d3}}, [{o}]!", "vst1.8 {{d4, d5, d6, d7}}, [{o}]!", "bne 2b",
                s = inout(reg) from => _, o = inout(reg) out.as_mut_ptr() => _, n = inout(reg) out.len() => _,
                out("q0") _, out("q1") _, out("q2") _, out("q3") _, options(nostack));
        }
        #[cfg(not(target_arch = "arm"))]
        for (i, c) in out.chunks_mut(4).enumerate() { c.copy_from_slice(&unsafe { from.add(i).read_volatile() }.to_le_bytes()); }
    }
    /// Wartet, bis die Bits in `mask` den Wert `want` haben.
    fn wait(&self, what: &str, off: u32, mask: u32, want: u32) -> Res<()> {
        let begin = Instant::now();
        loop {
            let took = begin.elapsed();
            let v = self.get(off);
            if v & mask == want { return Ok(()); }
            nap(took);
            if took > Duration::from_millis(300) { return Err(format!("{what}: Register {off:#x} bleibt bei {v:08x}")); }
        }
    }
}

/// Beim Warten nach kurzer Zeit schlafen, damit der Prozessor für Ton und Netz frei bleibt.
fn nap(took: Duration) { if took > Duration::from_micros(100) { std::thread::sleep(Duration::from_micros(300)); } }

/// Alles davor Geschriebene muss im Speicher stehen, bevor der Baustein losläuft.
fn barrier() {
    #[cfg(target_arch = "arm")]
    unsafe { std::arch::asm!("dsb sy") }
}

// ---- Speicher ---------------------------------------------------------------------------------

/// 3 bis 6 MB am Stück. Der Grafiktreiber gibt sie frei, wenn `card` geschlossen wird.
pub struct Memory { map: Map, phys: u32, bytes: u32, _card: File }

/// Kleinste Menge, die der Treiber am Stück anlegt: ein Bildschirm.
pub const BYTES: u32 = 768 * 1024 * 4;
const MOST: u32 = 2 * BYTES;

impl Memory {
    pub fn new(bytes: u32) -> Res<Self> {
        let lines = bytes.max(BYTES).div_ceil(3072);
        let bytes = lines * 3072;
        if bytes > MOST { return Err("So viel Speicher gibt es nicht am Stück".into()); }
        let card = File::options().read(true).write(true).open("/dev/dri/card0").map_err(|e| format!("card0: {e}"))?;
        let fd = card.as_raw_fd();
        let call = |what: &str, req: c_ulong, arg: *mut c_void| match unsafe { ioctl(fd, req, arg) } {
            0 => Ok(()), _ => Err(format!("{what}: {}", std::io::Error::last_os_error())),
        };
        // Ein Bildschirmpuffer ab Displaygrösse: nur die legt der Treiber am Stück an.
        let mut dumb = [lines, 768, 32, 0, 0, 0, 0, 0]; // height, width, bpp, flags, handle, pitch, size (64 bit)
        call("Speicher holen", iowr(0xb2, 32), dumb.as_mut_ptr().cast())?;
        let handle = dumb[4];
        let mut info = [handle, 0, 0, 0, 0, 0];
        call("Speicher prüfen", iowr(0x45, 24), info.as_mut_ptr().cast())?;
        if info[1] & 1 << 5 == 0 || dumb[6] < bytes || dumb[7] != 0 { return Err("Kein zusammenhängender Speicher frei".into()); }
        // Die echte Adresse zeigt der Kernel nur für angemeldete Bildpuffer; angezeigt wird er dadurch nicht.
        let mut fb = [0u32, 768, 1024, 3072, 32, 24, handle];
        call("Puffer anmelden", iowr(0xae, 28), fb.as_mut_ptr().cast())?;
        let list = std::fs::read_to_string("/sys/kernel/debug/dri/0/framebuffer").map_err(|e| format!("debugfs: {e}"))?;
        let phys = address(&list, fb[0]).ok_or("Adresse des Puffers nicht gefunden")?;
        if phys % 4096 != 0 || !(0x8020_0000..=0x9f60_0000 - bytes).contains(&phys) { return Err(format!("Adresse {phys:#x} ist unmöglich")); }
        let mut off = [handle, 0, 0, 0];
        call("Speicher einblenden", iowr(0xb3, 16), off.as_mut_ptr().cast())?;
        let map = Map::new(fd, off[2] as i64 | (off[3] as i64) << 32, bytes as usize)?;
        Ok(Memory { map, phys, bytes, _card: card })
    }

    /// Schreibt den ganzen Speicher voll und liest ihn zurück; liefert die echte Adresse.
    #[allow(dead_code)]
    pub fn check(&self) -> Res<u32> {
        for at in (0..self.bytes).step_by(4) { self.map.set(at, at ^ 0x5a5a_0000); }
        match (0..self.bytes).step_by(4).find(|&at| self.map.get(at) != at ^ 0x5a5a_0000) {
            Some(at) => Err(format!("Speicher falsch bei {at:#x}")), None => Ok(self.phys),
        }
    }
}

/// Liest aus der Liste des Kernels die Adresse des Puffers `id`.
fn address(list: &str, id: u32) -> Option<u32> {
    let own = list.split("framebuffer[").find_map(|s| s.strip_prefix(&format!("{id}]:")))?;
    let hex = own.split("dma_addr=0x").nth(1)?.split_whitespace().next()?;
    u32::from_str_radix(hex, 16).ok()
}

// Aufteilung des ersten Speichers (gut 5 MB). Der Baustein sieht ihn ab VA; Seitenverzeichnis und -tabellen liegen selbst darin.
const VA: u32 = 0x0040_0000;
const DIR: u32 = 0;
const FIRMWARE: u32 = 0x2000;
const FIRMWARE_LEN: u32 = 0xa000;
const TABLES: u32 = 0x1_0000; // je 4 KB für 4 MB
const WORK2: u32 = 0x4_0000;
const WORK2_LEN: u32 = 0x4_0000;
const WORK1: u32 = 0x8_0000;
const WORK1_LEN: u32 = 0x10_0000;
const REF_CACHE: u32 = 0x18_0000; // 512 KB wie bei Apple
const LIST: u32 = 0x20_0000; // je Slice 2 KB
const LIST_LEN: u32 = 0x800;
const SLICES: u32 = 64;
const PRELOAD: u32 = 0x22_0000; // hier legt die Firmware ihren Stand zwischen zwei Slices ab
const VLC_TABLE: u32 = 0x22_1000;
const BITS: u32 = 0x22_2000;
const BITS_LEN: u32 = 0x1a_e000;
const SMALL: u32 = 0x3d_0000; // das verkleinerte Bild
const SYSTEM: u32 = 0x51_0000;

/// Die Bildspeicher: jeder ein NV12-Bild und dahinter seine Bewegungsdaten (128 Byte je Makroblock + 16 KB).
#[derive(PartialEq, Debug)]
struct Layout { line: u32, height: u32, size: u32, per_memory: u32, slots: u32 }

impl Layout {
    fn new(sps: &Sps) -> Self {
        let line = (sps.width * 16).next_multiple_of(64); // der Baustein verlangt Vielfache von 64
        let height = sps.height * 16;
        let size = (line * height * 3 / 2).next_multiple_of(4096) + (sps.width * sps.height * 128 + 0x4000).next_multiple_of(4096);
        Layout { line, height, size, per_memory: (BYTES / size).max(1), slots: sps.refs as u32 + 1 }
    }
    fn memories(&self) -> u32 { self.slots.div_ceil(self.per_memory) }
    /// Nummer des Speichers und Stelle darin.
    fn place(&self, slot: usize) -> (u32, u32) { (slot as u32 / self.per_memory, slot as u32 % self.per_memory * self.size) }
    fn luma(&self, slot: usize) -> u32 { let (m, at) = self.place(slot); frame_va(m) + at }
    fn chroma(&self, slot: usize) -> u32 { self.luma(slot) + self.line * self.height }
    fn motion(&self, slot: usize) -> u32 { self.luma(slot) + (self.line * self.height * 3 / 2).next_multiple_of(4096) }
}

/// Adresse des Bildspeichers `i` aus Sicht des Bausteins, alle 8 MB einer.
fn frame_va(i: u32) -> u32 { (i + 2) << 23 }

/// Seitenverzeichnis und -tabellen: (Stelle, Wert) für die Speicher `areas` = (Adresse im Baustein, echte, Länge).
/// Aufbau wie bei Apple: Adresse der Seite | 1 = gültig.
fn pages(phys: u32, areas: &[(u32, u32, u32)]) -> Vec<(u32, u32)> {
    let mut out = vec![];
    for &(va, to, len) in areas {
        for off in (0..len).step_by(4096) {
            let (dir, page) = ((va + off) >> 22, (va + off) >> 12 & 1023);
            let table = TABLES + (dir - 1) * 4096;
            assert!(table < WORK2, "zu viele Bildspeicher");
            if off == 0 || page == 0 { out.push((DIR + dir * 4, (phys + table) | 1)); }
            out.push((table + page * 4, (to + off) | 1));
        }
    }
    out
}

// ---- Befehlsliste für ein Bild ------------------------------------------------------------------

const VLC: [u16; 520] = include!("vlc.in");
/// Lage der einzelnen VLC-Tabellen, Register ab 0x8ec.
const VLC_REGS: [u32; 22] = [
    0x00026000, 0x000738a0, 0x000828f4, 0x000a312d, 0x000b5959, 0x000c517b, 0x000d1196, 0x000db1ad, 0x000e21be, 0x000e59c8, 0x000e79cd,
    0x000eb1d3, 0x000ed1d8, 0x000f09dd, 0x000f71e7, 0x000001f6, 0x1256a4dd, 0x01489292, 0x11248050, 0x00000002, 0x00002a02, 0x0108282a,
];

/// Werte für aufeinanderfolgende Register: `kind` 1 = sofort, 5 = über die Bildrechen-Warteschlange.
fn regs(list: &mut Vec<u32>, kind: u32, at: u32, values: &[u32]) {
    list.push(kind << 28 | (values.len() as u32) << 16 | at);
    list.extend(values);
}

/// Vier Listenplätze je Wort, unbenutzte sind 0xff.
fn bytes(list: &[u8]) -> Vec<u32> {
    list.chunks(4).map(|c| c.iter().rev().fold(!0, |w, &b| w << 8 | b as u32) | if c.len() < 4 { !0 << (c.len() * 8) } else { 0 }).collect()
}

/// Matrix vom Zickzack des Stroms in Zeilen umordnen.
fn rows(m: &[u8]) -> Vec<u8> {
    let n = if m.len() == 16 { 4 } else { 8 };
    let (mut out, mut x, mut y, mut up) = (vec![0; m.len()], 0, 0, true);
    for &v in m {
        out[y * n + x] = v;
        match (up, x + 1 == n, y + 1 == n) {
            (true, true, _) => { y += 1; up = false; }
            (true, ..) if y == 0 => { x += 1; up = false; }
            (true, ..) => { x += 1; y -= 1; }
            (false, _, true) => { x += 1; up = true; }
            (false, ..) if x == 0 => { y += 1; up = true; }
            (false, ..) => { x -= 1; y += 1; }
        }
    }
    out
}

/// Gewichte und Versätze einer Liste, je auf 32 Plätze aufgefüllt.
fn factors(w: &[Weight]) -> Vec<u32> {
    let mut out = vec![0; 64];
    for (i, [y, cb, cr]) in w.iter().enumerate() {
        out[i] = y.0 as u32 & 511 | (cb.0 as u32 & 511) << 9 | (cr.0 as u32 & 511) << 18;
        out[i + 32] = y.1 as u32 & 255 | (cb.1 as u32 & 255) << 8 | (cr.1 as u32 & 255) << 16;
    }
    out
}

/// Verkleinerung, die der Baustein gleich beim Dekodieren mit ausgibt.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Small { w: u32, h: u32, from: (u32, u32), line: u32 }

impl Small {
    /// Zeilen bis zur Farbe: Der Baustein schreibt auch den unsichtbaren Rest des letzten Makroblocks.
    fn rows(&self) -> u32 { self.h.next_multiple_of(16) + 16 }

    /// Schrittweite in 1/2048 Pixel, aufgerundet, damit nichts über den Rand läuft.
    fn step(from: u32, to: u32) -> u32 { (from * 2048).div_ceil(to) }

    /// Vier Filterworte je Richtung: Stellen 1/16, 3/16, 5/16 und 7/16 zwischen zwei Pixeln, je vier Stützpunkte
    /// in 1/64. Die übrigen Stellen spiegelt der Baustein. Form: Sinus-Filter mit Kosinus-Fenster.
    fn filter(from: u32, to: u32) -> [u32; 4] {
        let scale = 0.9 * std::f32::consts::PI * to as f32 / from as f32;
        std::array::from_fn(|i| {
            let part = (2 * i + 1) as f32 / 16.0;
            let raw: [f32; 4] = std::array::from_fn(|k| {
                let d = k as f32 - 1.0 - part;
                (d * scale).sin() / (d * scale) * (d * std::f32::consts::FRAC_PI_4).cos()
            });
            let sum: f32 = raw.iter().sum();
            let mut c = raw.map(|c| (c / sum * 64.0).round() as i32);
            c[1] += 64 - c.iter().sum::<i32>();
            c.iter().rev().fold(0, |w, &c| w << 8 | (c as u32 & 255))
        })
    }
}

/// Befehlsliste und Betriebsart für eine Slice, in der Reihenfolge von Apples Treiber.
/// `data` ist die Adresse ihrer Daten im Baustein, `number` zählt die Slices des Bildes.
fn commands(p: &Picture, s: &Slice, number: u32, data: u32, at: &Layout, small: Option<Small>) -> (Vec<u32>, u32) {
    let (w, h) = (p.sps.width, p.sps.height);
    const FRAME_TYPE: u32 = 2; // ganzes Bild, keine Halbbilder
    const HIGH: u32 = 3; // Apple stellt immer High ein und schickt dann notfalls flache Matrizen
    const NONE: u32 = 0xdead_beef; // wie bei Apple
    let kind = s.kind as u32;
    let cip = s.pps.constrained_intra as u32;
    let sps = HIGH << 12 | 1 << 14 | 1 << 9 /* 4:2:0 */ | (!p.sps.interlaced as u32) << 8 | (p.sps.big_bipred as u32) << 11 | (p.sps.direct_8x8 as u32) << 10 | (w - 1);
    let pps = s.pps.transform_8x8 as u32 | cip << 1 | (s.pps.cabac as u32) << 2 | s.pps.weighted_bipred << 8
        | (s.pps.chroma_qp[0] as u32 & 31) << 16 | (s.pps.chroma_qp[1] as u32 & 31) << 24;
    let pic = (w * h - 1) << 16 | (h - 1) << 8 | (p.reference as u32) << 3;
    let (alpha, beta) = (s.alpha as u32 & 15, s.beta as u32 & 15);
    let slice0 = (s.direct_spatial as u32) << 31 | s.deblock_off << 28 | alpha << 24 | beta << 20 | FRAME_TYPE << 18 | kind << 16 | s.cabac_init << 14 | number;
    let slice1 = (s.first / w) << 24 | (s.first % w) << 16 | s.qp << 10 | (s.lists[1].len() as u32).saturating_sub(1) << 5 | (s.lists[0].len() as u32).saturating_sub(1);
    let params = cip << 23 | (s.pps.weighted_pred as u32 | s.pps.weighted_bipred << 1) << 17 | s.deblock_off << 12 | alpha << 8 | beta << 4 | FRAME_TYPE << 2 | kind;
    let mode = 0x1021_0000 | 1 << 12 /* 4:2:0 */;
    let control = 0x11; // H.264, High
    let size = (h * 16 - 1) << 12 | (w * 16 - 1);
    let long = p.refs.iter().enumerate().fold(0, |m, (i, r)| m | (r.is_some_and(|r| r.long) as u32) << i);

    let mut l = vec![0x9000_0000, params, VA + PRELOAD, 0, (s.first / w << 8 | s.first % w) << 16 | (h - 1) << 8 | (w - 1), 0, 0, 0];
    // Zweite Ausgabe an, verkleinert, mit eigener Zeilenlänge, Eingabegrösse aus 0x1050
    let second = small.map_or(0, |s| s.line / 64 << 22 | 0x388);
    if let Some(s) = small { (l[5], l[6], l[7]) = (VA + SMALL, VA + SMALL + s.line * s.rows(), second); }
    l.extend([0xe000_0000 | VLC.len() as u32 * 2, VA + VLC_TABLE]);
    regs(&mut l, 1, 0x8ec, &VLC_REGS);
    let left = s.data.len() as u32;
    l.extend([0xb000_0001, s.data_bit, left, 0xa000_0000 | left, data]);
    regs(&mut l, 1, 0x80c, &[control]);
    regs(&mut l, 1, 0xa00, &[sps, pps, pic, slice0, slice1]);
    regs(&mut l, 1, 0xa18, &[s.first << 16]);
    regs(&mut l, 5, 0x810, &[control]);
    regs(&mut l, 5, 0xad8, &[sps, pps, pic, slice0, slice1, at.motion(p.slot), long]);
    let mut matrix = vec![0x1010_1010; 56];
    if let Some(m) = &p.matrices {
        // Reihenfolge des Bausteins: 8x8 aussen, 8x8 innen, dann Y innen, Y aussen, Cb aussen, innen, Cr aussen, innen
        matrix = [7, 6, 0, 3, 4, 1, 5, 2].iter().flat_map(|&i: &usize| bytes(&rows(&m[i]))).collect();
    }
    regs(&mut l, 5, 0x700, &matrix);
    if s.kind == Kind::B {
        // Zeitliche Lage (POC) aller Bilder, 17 bit mit Vorzeichen
        let times = |poc: [i32; 2]| poc.map(|t| t as u32 & 0x1_ffff);
        let all: Vec<u32> = [times(p.poc)].into_iter().chain(p.refs.iter().map(|r| r.map_or([0; 2], |r| times(r.poc)))).flatten().collect();
        regs(&mut l, 5, 0xa50, &all);
        // Das Bild, dessen Bewegungsdaten mitbenutzt werden: das erste der zweiten Liste
        let now = p.poc[0].min(p.poc[1]);
        let mut back = match p.refs[s.lists[1][0] as usize] {
            Some(c) => vec![((c.poc[0] - now).abs() >= (c.poc[1] - now).abs()) as u32, at.motion(c.slot)],
            None => vec![0, NONE],
        };
        // Umkehrung der ersten Liste: von der Stelle in `refs` zum kleinsten Listenplatz
        let mut inverse = [0xff; 32];
        for (i, &r) in s.lists[0].iter().enumerate().rev() { inverse[r as usize] = i as u8; }
        back.extend(bytes(&inverse));
        back.extend(bytes(&s.lists[1]));
        regs(&mut l, 5, 0xaf4, &back);
    }
    if s.kind != Kind::I {
        regs(&mut l, 5, 0xb3c, &bytes(&s.lists[0]));
        let pictures: Vec<u32> = p.refs.iter().flat_map(|r| r.map_or([NONE; 2], |r| [at.luma(r.slot), at.chroma(r.slot)])).collect();
        regs(&mut l, 5, 0x1100, &pictures);
    }
    for (i, w) in s.weights.iter().enumerate().filter(|w| !w.1.is_empty()) { regs(&mut l, 5, 0x1200 + i as u32 * 0x100, &factors(w)); }
    let shift = s.weight_shift[0] | s.weight_shift[1] << 4;
    regs(&mut l, 5, 0x1000, &[size, size, mode, at.luma(p.slot), at.chroma(p.slot), 0, VA + REF_CACHE, 72 << 12 | 4, 0, shift]);
    regs(&mut l, 5, 0x1400, &[params]);
    match small {
        None => regs(&mut l, 5, 0x103c, &[0, at.line]),
        Some(s) => {
            regs(&mut l, 5, 0x1028, &[VA + SMALL, VA + SMALL + s.line * s.rows()]);
            let step = |from, to| Small::step(from, to) | Small::step(from, to) / 2 << 16;
            regs(&mut l, 5, 0x1050, &[(s.from.1 - 1) << 12 | (s.from.0 - 1), step(s.from.0, s.w), step(s.from.1, s.h)]);
            let (across, down) = (Small::filter(s.from.0, s.w), Small::filter(s.from.1, s.h));
            regs(&mut l, 5, 0x1060, &[across, down, across, down].concat());
            regs(&mut l, 5, 0x103c, &[second, at.line]);
        }
    }
    l.push(0x6000_0000);
    (l, mode)
}

/// Nachricht 0x81: eine Slice dekodieren, Liste Nummer `number`. Erst nach der letzten meldet sich die Firmware.
fn decode(id: u16, number: u32, last: bool, words: u32, mode: u32, phys: u32) -> [u32; 5] {
    let flags = if number == 0 { 0x11 /* erste, neue Seitentabelle */ } else { 0 } | if last { 0x4004 } else { 0x2000 };
    [0x8114 | (id as u32) << 16, flags | words << 16, VA + LIST + number * LIST_LEN, phys + DIR, mode]
}

// ---- Baustein ---------------------------------------------------------------------------------

/// Stromschalter: beim Verlassen wieder wie vorgefunden.
struct Power { pmgr: Map, old: Vec<(u32, u32)> }

impl Power {
    fn on(mem: &File) -> Res<Self> {
        let mut p = Power { pmgr: Map::new(mem.as_raw_fd(), 0x3f10_1000, 4096)?, old: vec![] };
        // HPERF-NRT ist der Elternschalter von VDEC
        for (name, at) in [("HPERF-NRT", 0x2c), ("VDEC", 0x30)] {
            let v = p.pmgr.get(at);
            if v == 0 { return Err(format!("{name} liest 0")); }
            p.old.push((at, v));
            p.pmgr.set(at, v & !0x10f | 0xf);
            p.pmgr.wait(name, at, 0xf0, 0xf0)?;
        }
        Ok(p)
    }
}

impl Drop for Power {
    fn drop(&mut self) { for &(at, v) in self.old.iter().rev() { self.pmgr.set(at, v); } }
}

/// Der eingeschaltete Baustein. Reihenfolge der Felder = Reihenfolge des Aufräumens nach `drop`.
struct Vxd { r: Map, _power: Power, mem: Memory, frames: Vec<Memory> }

/// Ringpuffer im Baustein: Lage ab 0x2000 und Länge in Worten.
#[derive(Clone, Copy)]
struct Ring { at: u32, words: u32 }

impl Ring {
    fn new(v: u32) -> Res<Self> {
        let r = Ring { at: 0x2000 + (v >> 16), words: v & 0xffff };
        if r.words == 0 || r.at % 4 != 0 || r.at + r.words * 4 > 0x2fdc { return Err(format!("Ringpuffer unsinnig: {v:08x}")); }
        Ok(r)
    }
    fn slot(&self, i: u32) -> u32 { self.at + i % self.words * 4 }
}

/// Erste Nachricht (0x80): sagt der Firmware, wo ihre beiden Arbeitsbereiche liegen (Grösse in Seiten).
fn hello() -> [u32; 5] { [0x8014, VA + WORK1, VA + WORK2, (WORK2_LEN >> 12) << 16 | WORK1_LEN >> 12, 0] }

impl Vxd {
    fn on(mem: Memory, frames: Vec<Memory>) -> Res<Self> {
        let dev = File::options().read(true).write(true).custom_flags(0x101000 /* O_SYNC */).open("/dev/mem").map_err(|e| format!("/dev/mem: {e}"))?;
        let power = Power::on(&dev)?;
        let v = Vxd { r: Map::new(dev.as_raw_fd(), 0x3810_0000, 0x3000)?, _power: power, mem, frames };
        let (id, rev) = (v.r.get(0x630), v.r.get(0x640));
        if (id, rev) != (0x0303_9bc7, 0x0003_0007) { return Err(format!("Unerwartete Kennung {id:08x} {rev:08x}")); }
        v.reset()?;
        for (at, val) in [(0x620, 0x003e_0041), (0x60c, 0x4000), (0x680, 0), (0x6d4, 4), (0x690, 0), (0x2fdc, 0)] { v.r.set(at, val); }
        Ok(v)
    }

    fn reset(&self) -> Res<()> {
        self.r.set(0x600, 0x1111_0100);
        self.r.wait("Zurücksetzen", 0x600, 0x100, 0)?;
        for (at, val) in [(0x600, 0), (0x610, 0), (0x60c, !0)] { self.r.set(at, val); }
        Ok(())
    }

    /// Rahmen für Zugriffe auf Speicher und Register des Prozessors im Baustein (MTX).
    fn mtx<T>(&self, f: impl FnOnce() -> Res<T>) -> Res<T> {
        self.r.set(0x6f0, 6);
        self.r.wait("MTX-Zugriff", 0x6f0, 0x18, 0)?;
        let keep = self.r.get(0x108);
        let out = f();
        self.r.set(0x108, keep);
        self.r.set(0x6f0, 4);
        out
    }

    fn load(&self, fw: &[u32]) -> Res<()> {
        let (r, m) = (&self.r, &self.mem);
        for at in (0..m.bytes).step_by(4) { m.map.set(at, 0); }
        let mut areas = vec![(VA, m.phys, m.bytes)];
        areas.extend(self.frames.iter().zip(0..).map(|(f, i)| (frame_va(i), f.phys, f.bytes)));
        for (at, v) in pages(m.phys, &areas) { m.map.set(at, v); }
        for (i, w) in VLC.chunks(2).enumerate() { m.map.set(VLC_TABLE + i as u32 * 4, w[0] as u32 | (w[1] as u32) << 16); }
        for (i, &w) in fw.iter().enumerate() { m.map.set(FIRMWARE + i as u32 * 4, w); }
        barrier();
        for (at, v) in [(0x200, 1), (0x2fe0, 0), (0x2fe8, 0), (0x2fec, 0), (0x2ff4, 0), (0x2ffc, 0), (0x2ff8, 8)] { r.set(at, v); }
        let words = fw.len() as u32;
        self.mtx(|| {
            r.set(0x344, 0);
            r.set(0x340, words | 0x1_0000);
            r.set(0x600, r.get(0x600) & !0x1000);
            r.set(0x50c, 0);
            r.set(0x688, 0);
            r.set(0x694, m.phys + DIR);
            r.set(0x500, VA + FIRMWARE);
            r.set(0x504, words);
            r.set(0x508, 0x100_0000);
            r.set(0x514, 0x350);
            r.set(0x504, words | 0x1_0000);
            r.wait("Übertragung", 0x50c, 0x2_0000, 0x2_0000)?;
            r.wait("Übertragung im MTX", 0x348, 1, 1)
        })?;
        Ok(())
    }

    /// Startet den MTX und liefert die Ringpuffer (zur Firmware, von der Firmware).
    fn boot(&self) -> Res<(Ring, Ring)> {
        self.mtx(|| {
            self.r.set(0xf8, 0x8090_0000); // Startadresse
            self.r.set(0xfc, 5); // Befehlszähler
            self.r.wait("MTX-Register", 0xfc, 1 << 31, 1 << 31)
        })?;
        self.r.set(0, 1);
        self.r.wait("Lebenszeichen der Firmware", 0x2fe0, !0, 0xa5a5_a5a5)?;
        Ok((Ring::new(self.r.get(0x2ff0))?, Ring::new(self.r.get(0x2fe4))?))
    }

    /// Schickt eine Nachricht und wartet, bis die Firmware sie abgeholt hat.
    fn send(&self, to: Ring, msg: &[u32]) -> Res<()> {
        let at = self.r.get(0x2ffc);
        for (i, &w) in msg.iter().enumerate() { self.r.set(to.slot(at + i as u32), w); }
        let next = (at + msg.len() as u32) % to.words;
        barrier();
        self.r.set(0x2ffc, next);
        self.r.set(0x80, 1);
        self.r.wait("Firmware holt die Nachricht nicht ab", 0x2ff4, !0, next)
    }

    /// Holt die nächste Antwort der Firmware ab. 0x2fec = so weit geschrieben, 0x2fe8 = so weit gelesen.
    fn answer(&self, from: Ring) -> Res<Vec<u32>> {
        let begin = Instant::now();
        let at = self.r.get(0x2fe8);
        while self.r.get(0x2fec) == at {
            if begin.elapsed() > Duration::from_millis(500) { return Err("Keine Antwort der Firmware".into()); }
            nap(begin.elapsed());
        }
        let words = ((self.r.get(from.slot(at)) & 0xff) + 3) / 4;
        if words == 0 || words > from.words { return Err("Antwort mit unsinniger Länge".into()); }
        let msg = (0..words).map(|i| self.r.get(from.slot(at + i))).collect();
        self.r.set(0x2fe8, (at + words) % from.words);
        self.r.set(0x60c, 0x4000);
        Ok(msg)
    }

    #[allow(dead_code)]
    fn state(&self) {
        for at in [0x600, 0x608, 0x68c, 0x50c, 0x348, 0x2fd4, 0x2fd8, 0x2fdc, 0x2fe0, 0x2fe4, 0x2fe8, 0x2fec, 0x2ff0, 0x2ff4, 0x2ff8, 0x2ffc] {
            eprint!("{at:04x}={:08x} ", self.r.get(at));
        }
        eprintln!();
    }
}

impl Drop for Vxd {
    /// Der Baustein muss stehen, bevor Strom und Speicher weggehen.
    fn drop(&mut self) {
        self.r.set(0, 0);
        if let Err(e) = self.reset() { eprintln!("Video-Baustein ausschalten: {e}"); }
        self.r.set(0x620, 1);
    }
}

// ---- Decoder ----------------------------------------------------------------------------------

/// Läuft der Decoder auf diesem Gerät? Die Firmware gehört Apple und liegt nur bei, wenn sie jemand geholt hat.
pub const FIRMWARE_PATH: &str = "/lib/firmware/vxd390.fw";

pub fn available() -> bool {
    std::fs::read("/proc/device-tree/compatible").is_ok_and(|c| c.starts_with(b"apple,p105ap\0")) && std::path::Path::new(FIRMWARE_PATH).exists()
}

pub struct Decoder { vxd: Vxd, to: Ring, from: Ring, at: Layout, small: Option<Small>, view: [u32; 4], id: u16 }

impl Decoder {
    /// Bilder, die grösser als `most` (Breite, Höhe) sind, kommen im selben Seitenverhältnis verkleinert heraus.
    pub fn new(sps: &Sps, most: Option<(u32, u32)>) -> Res<Self> {
        let raw = std::fs::read(FIRMWARE_PATH).map_err(|e| format!("{FIRMWARE_PATH}: {e}"))?;
        if raw.len() != FIRMWARE_LEN as usize { return Err(format!("{FIRMWARE_PATH} hat die falsche Länge")); }
        let fw: Vec<u32> = raw.chunks(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
        let at = Layout::new(sps);
        let (small, view) = view(sps, most);
        if small.is_some_and(|s| SMALL + s.line * s.rows() * 3 / 2 > SYSTEM) { return Err(format!("{}so breiter Rand", h264::NEVER)); }
        let frames = (0..at.memories()).map(|_| Memory::new(at.size)).collect::<Res<Vec<_>>>()?;
        let vxd = Vxd::on(Memory::new(SYSTEM)?, frames)?;
        vxd.load(&fw)?;
        let (to, from) = vxd.boot()?;
        vxd.send(to, &hello())?;
        Ok(Decoder { vxd, to, from, at, small, view, id: 0 })
    }

    /// Passt der Decoder noch, wenn sich die Angaben zum Film ändern?
    pub fn fits(&self, sps: &Sps, most: Option<(u32, u32)>) -> bool { self.at == Layout::new(sps) && (self.small, self.view) == view(sps, most) }

    /// Grösse der ausgegebenen Bilder.
    pub fn size(&self) -> (u32, u32) { (self.view[2], self.view[3]) }

    /// Dekodiert ein Bild. `false`: Die Daten waren beschädigt. Ein Fehler heisst, der Baustein antwortet nicht mehr.
    pub fn decode(&mut self, p: &Picture) -> Res<bool> {
        let m = &self.vxd.mem.map;
        if p.slices.len() as u32 > SLICES { return Err("Zu viele Slices je Bild".into()); }
        let (mut at, mut lists) = (BITS, vec![]);
        for (s, i) in p.slices.iter().zip(0..) {
            // 16 Nullbytes dahinter, falls der Baustein ein Stück weiterliest
            let next = (at + s.data.len() as u32 + 16).next_multiple_of(64);
            if next > BITS + BITS_LEN { return Err("Bild hat zu viele Daten".into()); }
            m.put(at, s.data);
            for z in 0..4 { m.set((at + s.data.len() as u32).next_multiple_of(4) + z * 4, 0); }
            let (list, mode) = commands(p, s, i, VA + at, &self.at, self.small);
            for (j, &w) in list.iter().enumerate() { m.set(LIST + i * LIST_LEN + j as u32 * 4, w); }
            lists.push((list.len() as u32, mode));
            at = next;
        }
        self.id = self.id.wrapping_add(1);
        for (&(words, mode), i) in lists.iter().zip(0..) {
            self.vxd.send(self.to, &decode(self.id, i, i as usize + 1 == lists.len(), words, mode, self.vxd.mem.phys))?;
        }
        // Fehlerfrei sind es genau drei Worte; bei kaputten Bilddaten hängt die Firmware ein viertes an.
        let answer = self.vxd.answer(self.from)?;
        barrier();
        if answer[0] >> 16 != self.id as u32 || answer[0] >> 8 & 0xff != 0xc0 { return Err(format!("Unerwartete Antwort der Firmware: {answer:08x?}")); }
        Ok(answer[0] & 0xff == 12)
    }

    /// Holt das eben dekodierte Bild ab: I420, Zeilen auf 4 Byte gerundet wie bei GStreamer.
    pub fn copy(&self, slot: usize, out: &mut [u8]) {
        let [left, top, w, h] = self.view;
        let (map, start, line, rows) = match self.small {
            Some(s) => (&self.vxd.mem.map, SMALL, s.line, s.rows()),
            None => { let (m, at) = self.at.place(slot); (&self.vxd.frames[m as usize].map, at, self.at.line, self.at.height) }
        };
        let (y, c) = out.split_at_mut((w.next_multiple_of(4) * h) as usize);
        let (u, v) = c.split_at_mut(c.len() / 2);
        let mut buf = vec![0; line as usize];
        for (i, y) in y.chunks_mut(w.next_multiple_of(4) as usize).enumerate() {
            map.take(start + (top + i as u32) * line, &mut buf);
            y[..w as usize].copy_from_slice(&buf[left as usize..(left + w) as usize]);
        }
        let half = (w / 2) as usize;
        let step = (w / 2).next_multiple_of(4) as usize;
        for (i, (u, v)) in u.chunks_mut(step).zip(v.chunks_mut(step)).enumerate() {
            map.take(start + (rows + top / 2 + i as u32) * line, &mut buf);
            split(&buf[left as usize..left as usize + half * 2], &mut u[..half], &mut v[..half]);
        }
    }

    pub fn bytes(&self) -> usize { let (w, h) = self.size(); (w.next_multiple_of(4) * h + (w / 2).next_multiple_of(4) * h) as usize }

    #[allow(dead_code)]
    pub fn state(&self) { self.vxd.state() }
}

/// Verkleinerung und sichtbarer Ausschnitt (links, oben, Breite, Höhe) im ausgegebenen Bild.
fn view(sps: &Sps, most: Option<(u32, u32)>) -> (Option<Small>, [u32; 4]) {
    let ([left, _, top, _], (w, h)) = (sps.crop, sps.visible());
    match most {
        Some((mw, mh)) if w > mw || h > mh => {
            let (nw, nh) = if w * mh > h * mw { (mw, h * mw / w) } else { (w * mh / h, mh) };
            let (nw, nh) = ((nw & !1).max(16), (nh & !1).max(16));
            // Auch rechts gibt er den unsichtbaren Rest des letzten Makroblocks mit aus, in Stücken zu 16. Ohne Platz dafür
            // landet er am Anfang der nächsten Zeile: ein grüner Streifen links, etwa bei 1916 Pixeln Breite.
            let line = (sps.width * 16 * nw).div_ceil(left + w).next_multiple_of(16).next_multiple_of(64);
            // shortcut: Ein Rand links oder oben bleibt mit im Bild; den haben Filme praktisch nie.
            (Some(Small { w: nw, h: nh, from: (left + w, top + h), line }), [0, 0, nw, nh])
        }
        _ => (None, [left, top, w, h]),
    }
}

/// Trennt verschränkte Farbe (Cb, Cr, Cb, …) in zwei Ebenen.
fn split(uv: &[u8], u: &mut [u8], v: &mut [u8]) {
    assert!(uv.len() == u.len() * 2 && u.len() == v.len());
    #[allow(unused_mut)]
    let mut from = 0;
    #[cfg(target_arch = "arm")]
    if u.len() >= 16 {
        from = u.len() / 16 * 16;
        // Sicher: gelesen werden 32, geschrieben zweimal 16 Byte je Runde, zusammen `from` je Ebene.
        unsafe {
            std::arch::asm!("2:", "vld2.8 {{d0, d1, d2, d3}}, [{s}]!", "subs {n}, {n}, #16", "vst1.8 {{d0, d1}}, [{u}]!", "vst1.8 {{d2, d3}}, [{v}]!", "bne 2b",
                s = inout(reg) uv.as_ptr() => _, u = inout(reg) u.as_mut_ptr() => _, v = inout(reg) v.as_mut_ptr() => _, n = inout(reg) from => _,
                out("q0") _, out("q1") _, options(nostack));
        }
    }
    for i in from..u.len() { (u[i], v[i]) = (uv[i * 2], uv[i * 2 + 1]); }
}

#[cfg(test)]
mod tests {
    use super::*;

    use h264::{units, Stream};

    fn sps(film: &[u8]) -> std::sync::Arc<Sps> { Stream::default().unit(&units(film)[0]).unwrap().unwrap().picture.sps.clone() }

    #[test]
    fn speicherabbildung() {
        let phys = 0x9b40_0000;
        let areas = [(VA, phys, SYSTEM), (frame_va(0), 0x9c00_0000, 0x40_0000), (frame_va(1), 0x9d00_0000, 0x50_0000)];
        let list = pages(phys, &areas);
        let m: std::collections::HashMap<u32, u32> = list.iter().copied().collect();
        assert_eq!(m.len(), list.len()); // nichts doppelt belegt
        for (base, to, len) in areas {
            for at in [0, 4096, len / 2, len - 4] {
                let va = base + at;
                let dir = m[&(DIR + (va >> 22) * 4)];
                assert_eq!(dir & 0xfff, 1);
                let page = m[&((dir & !0xfff) - phys + (va >> 12 & 1023) * 4)];
                assert_eq!((page & !0xfff) + (va & 0xfff), to + at);
            }
        }
        // Bereiche überlappen nicht
        let order = [DIR, DIR + 4096, FIRMWARE, FIRMWARE + FIRMWARE_LEN, TABLES, WORK2, WORK2 + WORK2_LEN, WORK1, WORK1 + WORK1_LEN, REF_CACHE, REF_CACHE + 0x8_0000,
            LIST, LIST + SLICES * LIST_LEN, PRELOAD, VLC_TABLE, BITS, BITS + BITS_LEN, SMALL, (SMALL + 1088 * (768 + 16) * 3 / 2).next_multiple_of(4096), SYSTEM];
        assert!(order.is_sorted() && order.iter().all(|at| at % 4096 == 0));
    }

    #[test]
    fn bildspeicher() {
        let at = Layout::new(&sps(include_bytes!("bild/film.h264")));
        assert!(at.size * at.per_memory <= BYTES && at.memories() * at.per_memory >= at.slots);
        assert_eq!(at.luma(0), frame_va(0));
        for s in 0..at.slots as usize {
            assert!(at.motion(s) >= at.chroma(s) + at.line * at.height / 2 && at.motion(s) + 300 * 128 + 0x4000 <= at.luma(s) + at.size);
        }
        // 1080p: je Bild genau 4 MB, in einem Stück
        let mut full = std::sync::Arc::into_inner(sps(include_bytes!("bild/film.h264"))).unwrap();
        (full.width, full.height, full.crop) = (120, 68, [0, 0, 0, 8]);
        let at = Layout::new(&full);
        assert_eq!((at.size, at.memories(), at.luma(1)), (4 << 20, 5, frame_va(1)));
        // Verkleinern auf den Schirm
        let (small, v) = view(&full, Some((1024, 768)));
        assert_eq!((small.unwrap().from, v), ((1920, 1080), [0, 0, 1024, 576]));
        assert_eq!(view(&full, None), (None, [0, 0, 1920, 1080]));
        full.crop = [0, 0, 140, 148]; // 1920x800
        assert_eq!(view(&full, Some((1024, 768))).1, [0, 0, 1024, 426]);
        assert_eq!(view(&full, Some((1024, 768))).0.unwrap().line, 1024);
        full.crop = [0, 4, 0, 52]; // 1916x1036
        assert_eq!(view(&full, Some((1024, 768))).0.unwrap().line, 1088);
        assert_eq!(view(&sps(include_bytes!("bild/krumm.h264")), Some((1024, 768))), (None, [0, 0, 322, 182]));
    }

    #[test]
    fn filter() {
        for (from, to) in [(1920, 1024), (1920, 768), (1080, 576), (1088, 1086)] {
            for w in Small::filter(from, to) { assert_eq!(w.to_le_bytes().iter().map(|&b| b as i8 as i32).sum::<i32>(), 64); }
            assert!((Small::step(from, to) * to) as u64 >= from as u64 * 2048 && Small::step(from, to) < 0x8000);
        }
        assert_eq!(Small::step(1920, 1024), 3840);
    }

    #[test]
    fn puffer_und_nachricht() {
        let list = "framebuffer[39]:\n\tobj[0]:\n\t\tdma_addr=0x9b700000\nframebuffer[3]:\n\tobj[0]:\n\t\tdma_addr=0x9b200000\n\t\tvaddr=1\n";
        assert_eq!((address(list, 39), address(list, 3), address(list, 9)), (Some(0x9b70_0000), Some(0x9b20_0000), None));
        assert_eq!(address("framebuffer[3]:\n obj\nframebuffer[4]:\n dma_addr=0x1000 ", 3), None);
        assert_eq!(hello(), [0x8014, 0x0048_0000, 0x0044_0000, 0x0040_0100, 0]);
        let r = Ring::new(0x0100_0040).unwrap();
        assert_eq!((r.slot(0), r.slot(63), r.slot(64)), (0x2100, 0x21fc, 0x2100));
        assert!(Ring::new(0).is_err() && Ring::new(0x0f00_0100).is_err());
        // Schalter: eine Slice allein, dann erste, mittlere und letzte von dreien
        assert_eq!(decode(1, 0, true, 9, 0, 0x9b00_0000)[..2], [0x0001_8114, 0x0009_4015]);
        assert_eq!([(0, false), (1, false), (2, true)].map(|(n, last)| decode(1, n, last, 0, 0, 0)[1]), [0x2011, 0x2000, 0x4004]);
    }

    #[test]
    fn befehlsliste() {
        // Alle Listen müssen sich Block für Block durchlaufen lassen und genau am Ende aufgehen.
        let blocks = |l: &[u32]| {
            let (mut i, mut seen) = (8, vec![]);
            while l[i] != 0x6000_0000 {
                let n = match l[i] >> 28 { 1 | 5 => 1 + (l[i] >> 16 & 0xfff) as usize, 0xe | 0xa => 2, 0xb => 3, _ => panic!("{:08x}", l[i]) };
                if matches!(l[i] >> 28, 1 | 5) { seen.push(l[i] & 0xffff); }
                i += n;
            }
            assert_eq!(i, l.len() - 1);
            seen
        };
        let mut found = std::collections::HashSet::new();
        for (film, small) in [(&include_bytes!("bild/film.h264")[..], None), (include_bytes!("bild/slices.h264"), Some((160, 120)))] {
            let mut stream = Stream::default();
            for u in units(film) {
                let p = stream.unit(&u).unwrap().unwrap().picture;
                for (s, i) in p.slices.iter().zip(0..) {
                    let (l, mode) = commands(&p, s, i, VA + BITS, &Layout::new(&p.sps), view(&p.sps, small).0);
                    assert_eq!((l[0], l[4] & 0xffff, l[4] >> 24, mode), (0x9000_0000, 0x0e13, s.first / 20, 0x1021_1000));
                    assert!(l.len() * 4 <= LIST_LEN as usize);
                    let middle: &[u32] = match s.kind { Kind::I => &[], Kind::P => &[0xb3c, 0x1100, 0x1200], Kind::B => &[0xa50, 0xaf4, 0xb3c, 0x1100, 0x1200, 0x1300] };
                    let end: &[u32] = if small.is_some() { &[0x1000, 0x1400, 0x1028, 0x1050, 0x1060, 0x103c] } else { &[0x1000, 0x1400, 0x103c] };
                    assert_eq!(blocks(&l), [&[0x8ec, 0x80c, 0xa00, 0xa18, 0x810, 0xad8, 0x700], middle, end].concat());
                    found.insert((s.kind as u32, small.is_some()));
                }
            }
        }
        assert_eq!(found.len(), 6);
    }

    #[test]
    fn packen() {
        assert_eq!(bytes(&[1, 2, 3, 4, 5]), [0x0403_0201, 0xffff_ff05]);
        assert_eq!(bytes(&[7, 8, 9]), [0xff09_0807]);
        let f = factors(&[[(64, -3), (128, 5), (-1, 0)]]);
        assert_eq!((f.len(), f[0], f[32]), (64, 64 | 128 << 9 | 511 << 18, 0xfd | 5 << 8));
        let z: Vec<u8> = (0..64).collect();
        assert_eq!(rows(&z[..16]), [0, 1, 5, 6, 2, 4, 7, 12, 3, 8, 11, 13, 9, 10, 14, 15]);
        assert_eq!((rows(&z)[..8].to_vec(), rows(&z)[56..].to_vec()), (vec![0, 1, 5, 6, 14, 15, 27, 28], vec![35, 36, 48, 49, 57, 58, 62, 63]));
        let uv: Vec<u8> = (0..70).collect();
        let (mut u, mut v) = ([0; 35], [0; 35]);
        split(&uv, &mut u, &mut v);
        assert!((0..35).all(|i| (u[i], v[i]) == (i as u8 * 2, i as u8 * 2 + 1)));
    }
}
