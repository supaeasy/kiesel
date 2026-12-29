//! Liest einen H.264-Strom (Annex B) und führt Buch über die Referenzbilder: Was der Baustein für jedes
//! Bild wissen muss, welcher Bildspeicher frei ist und wann welches Bild auf den Schirm gehört.
//! Die Abschnitte in Klammern meinen die H.264-Norm (ITU-T H.264).
//!
//! shortcut: nur 4:2:0 mit 8 bit und ganze Bilder (kein PAFF/MBAFF); alles andere wird mit einer Meldung
//! abgelehnt. Erweitern, wenn Filme mit Halbbildern laufen sollen.

use std::{collections::HashMap, sync::Arc};

type Res<T> = Result<T, String>;

/// Angaben zum Film. Grösse in Makroblöcken zu 16 Pixeln.
pub struct Sps {
    pub width: u32,
    pub height: u32,
    /// Unsichtbarer Rand in Pixeln: links, rechts, oben, unten.
    pub crop: [u32; 4],
    /// So viele Referenzbilder gibt es höchstens gleichzeitig.
    pub refs: usize,
    /// So viele fertige Bilder warten höchstens auf ein früheres.
    reorder: usize,
    /// Der Strom dürfte Halbbilder enthalten, alle Bilder müssen trotzdem ganze sein.
    pub interlaced: bool,
    matrices: Option<Vec<Matrix>>,
    pub direct_8x8: bool,
    pub big_bipred: bool,
    frame_num_bits: u32,
    order: Order,
}

/// Die drei Arten, wie ein Strom die Anzeigereihenfolge angibt (8.2.1).
enum Order { Lsb(u32), Cycle { deltas: bool, non_ref: i32, bottom: i32, cycle: Vec<i32> }, Decode }

/// Angaben zu einer Gruppe von Bildern.
pub struct Pps {
    pub cabac: bool,
    pub constrained_intra: bool,
    pub transform_8x8: bool,
    pub chroma_qp: [i32; 2],
    pub weighted_pred: bool,
    pub weighted_bipred: u32,
    matrices: Option<Vec<Matrix>>,
    sps: u32,
    order_in_slice: bool,
    active: [u32; 2],
    qp: i32,
    deblock_control: bool,
    redundant: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Ref { pub slot: usize, pub poc: [i32; 2], pub long: bool }

/// Gewicht und Versatz für Y, Cb, Cr.
pub type Weight = [(i32, i32); 3];

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { I = 0, P = 1, B = 2 }

/// Alles für ein Bild.
pub struct Picture<'a> {
    /// Laufende Nummer, unter der es später gezeigt wird.
    pub id: u32,
    pub sps: Arc<Sps>,
    /// Matrizen im Zickzack: 4x4 Y, Cb, Cr innen (Intra), dann aussen (Inter), 8x8 Intra, 8x8 Inter. `None` = flach.
    pub matrices: Option<Vec<Vec<u8>>>,
    /// Bildspeicher, in den es kommt, unter `Sps::refs` + 1.
    pub slot: usize,
    pub poc: [i32; 2],
    pub reference: bool,
    /// Die Referenzbilder, jedes solange an derselben Stelle, wie es Referenz ist: Die Bewegungsdaten
    /// älterer Bilder verweisen auf diese Stellen.
    pub refs: Vec<Option<Ref>>,
    pub slices: Vec<Slice<'a>>,
}

pub struct Slice<'a> {
    pub pps: Arc<Pps>,
    pub first: u32,
    pub kind: Kind,
    /// Die beiden Referenzlisten, Stellen in `Picture::refs`.
    pub lists: [Vec<u8>; 2],
    pub weights: [Vec<Weight>; 2],
    pub weight_shift: [u32; 2],
    pub direct_spatial: bool,
    pub cabac_init: u32,
    pub qp: u32,
    pub deblock_off: u32,
    pub alpha: i32,
    pub beta: i32,
    /// Bitstrom ab kurz vor den Slice-Daten und das Bit, an dem sie beginnen.
    pub data: &'a [u8],
    pub data_bit: u32,
}

/// Ein Schritt: `picture` dekodieren, danach die Bilder mit den Nummern `show` zeigen.
pub struct Step<'a> { pub picture: Picture<'a>, pub show: Vec<u32> }

/// Eine Matrix, wie sie im Strom steht: fehlt, Vorgabe der Norm oder eigene.
#[derive(Clone)]
enum Matrix { Absent, Default, Own(Vec<u8>) }

const INTRA4: [u8; 16] = [6, 13, 13, 20, 20, 20, 28, 28, 28, 28, 32, 32, 32, 37, 37, 42];
const INTER4: [u8; 16] = [10, 14, 14, 20, 20, 20, 24, 24, 24, 24, 27, 27, 27, 30, 30, 34];
const INTRA8: [u8; 64] = [
    6, 10, 10, 13, 11, 13, 16, 16, 16, 16, 18, 18, 18, 18, 18, 23, 23, 23, 23, 23, 23, 25, 25, 25, 25, 25, 25, 25, 27, 27, 27, 27,
    27, 27, 27, 27, 29, 29, 29, 29, 29, 29, 29, 31, 31, 31, 31, 31, 31, 33, 33, 33, 33, 33, 36, 36, 36, 36, 38, 38, 38, 40, 40, 42,
];
const INTER8: [u8; 64] = [
    9, 13, 13, 15, 13, 15, 17, 17, 17, 17, 19, 19, 19, 19, 19, 21, 21, 21, 21, 21, 21, 22, 22, 22, 22, 22, 22, 22, 24, 24, 24, 24,
    24, 24, 24, 24, 25, 25, 25, 25, 25, 25, 25, 27, 27, 27, 27, 27, 27, 28, 28, 28, 28, 28, 30, 30, 30, 30, 32, 32, 32, 33, 33, 35,
];

/// Liest die Matrizen (7.3.2.1.1.1).
fn matrices(b: &mut Bits, count: usize) -> Res<Vec<Matrix>> {
    (0..count).map(|i| {
        if !b.flag()? { return Ok(Matrix::Absent); }
        let (mut out, mut last, mut next) = (vec![], 8, 8);
        for j in 0..if i < 6 { 16 } else { 64 } {
            if next != 0 {
                next = (last + b.se()?.rem_euclid(256)) % 256;
                if j == 0 && next == 0 { return Ok(Matrix::Default); }
            }
            if next != 0 { last = next; }
            out.push(last as u8);
        }
        Ok(Matrix::Own(out))
    }).collect()
}

/// Setzt für fehlende Matrizen den Ersatz ein (Tabelle 7-2): die vorige derselben Art oder `base`.
fn resolve(list: &[Matrix], base: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut out: Vec<Vec<u8>> = vec![];
    for i in 0..8 {
        out.push(match list.get(i).unwrap_or(&Matrix::Absent) {
            Matrix::Own(m) => m.clone(),
            Matrix::Default => defaults()[i].clone(),
            Matrix::Absent if matches!(i, 1 | 2 | 4 | 5) => out[i - 1].clone(),
            Matrix::Absent => base[i].clone(),
        });
    }
    out
}

fn defaults() -> Vec<Vec<u8>> {
    [&INTRA4[..], &INTRA4, &INTRA4, &INTER4, &INTER4, &INTER4, &INTRA8, &INTER8].map(<[u8]>::to_vec).to_vec()
}

/// Bits einer NAL-Einheit ohne die eingestreuten 03-Bytes.
#[derive(Clone)]
struct Bits { data: Vec<u8>, at: usize }

impl Bits {
    fn new(nal: &[u8]) -> Self {
        let (mut data, mut zeros) = (vec![], 0);
        for &b in nal {
            if b == 3 && zeros >= 2 { zeros = 0; continue; }
            zeros = if b == 0 { zeros + 1 } else { 0 };
            data.push(b);
        }
        Bits { data, at: 8 }
    }
    fn bit(&mut self) -> Res<u32> {
        let b = *self.data.get(self.at / 8).ok_or("H.264: Kopf zu kurz")?;
        self.at += 1;
        Ok(b as u32 >> (7 - (self.at - 1) % 8) & 1)
    }
    fn flag(&mut self) -> Res<bool> { Ok(self.bit()? == 1) }
    fn u(&mut self, n: u32) -> Res<u32> { (0..n).try_fold(0, |v, _| Ok(v << 1 | self.bit()?)) }
    fn ue(&mut self) -> Res<u32> {
        let mut n = 0;
        while self.bit()? == 0 { n += 1; if n > 31 { return Err("H.264: Zahl zu lang".into()); } }
        Ok((1 << n) - 1 + self.u(n)?)
    }
    fn se(&mut self) -> Res<i32> { let v = self.ue()?; Ok(if v & 1 == 1 { (v / 2 + 1) as i32 } else { -((v / 2) as i32) }) }
    /// Kommt vor dem Abschlussbit noch etwas?
    fn more(&self) -> bool {
        let last = self.data.iter().rposition(|&b| b != 0).unwrap_or(0);
        self.at < last * 8 + 7 - self.data[last].trailing_zeros() as usize
    }
}

/// Zerlegt den Strom an den Startkennungen 00 00 01.
pub fn nals(data: &[u8]) -> Vec<&[u8]> {
    let starts: Vec<usize> = data.windows(3).enumerate().filter(|(_, w)| w == &[0, 0, 1]).map(|(i, _)| i).collect();
    let ends = starts.iter().skip(1).copied().chain([data.len()]);
    starts.iter().zip(ends).map(|(&a, b)| {
        let n = &data[a + 3..b];
        &n[..n.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1)]
    }).filter(|n| !n.is_empty()).collect()
}

/// Fasst die Einheiten zu Bildern zusammen: ein neues beginnt mit der ersten Slice oder den Köpfen davor.
#[allow(dead_code)] // Kiesel bekommt die Bilder schon einzeln
pub fn units(data: &[u8]) -> Vec<Vec<&[u8]>> {
    let (mut out, mut full) = (vec![vec![]], false);
    for n in nals(data) {
        let slice = matches!(n[0] & 31, 1 | 5);
        if full && (matches!(n[0] & 31, 6..=9) || slice && n.get(1).is_some_and(|b| b & 0x80 != 0)) { out.push(vec![]); full = false; }
        full |= slice;
        out.last_mut().unwrap().push(n);
    }
    out
}

/// Daran erkennt man Filme, die nie gehen werden, anders als beschädigte.
pub const NEVER: &str = "Nicht unterstützt: ";

fn no<T>(what: &str) -> Res<T> { Err(format!("{NEVER}{what}")) }

impl Sps {
    /// Sichtbare Grösse in Pixeln.
    pub fn visible(&self) -> (u32, u32) { (self.width * 16 - self.crop[0] - self.crop[1], self.height * 16 - self.crop[2] - self.crop[3]) }

    fn read(b: &mut Bits) -> Res<(u32, Self)> {
        let profile = b.u(8)?;
        let limits = b.u(8)?;
        let level = b.u(8)?;
        let id = b.ue()?;
        let mut matrix = None;
        if [100, 110, 122, 244, 44, 83, 86, 118, 128].contains(&profile) {
            if b.ue()? != 1 || b.ue()? != 0 || b.ue()? != 0 { return no("etwas anderes als 4:2:0 mit 8 bit"); }
            if b.flag()? { return no("verlustfrei"); }
            if b.flag()? { matrix = Some(matrices(b, 8)?); }
        }
        let frame_num_bits = b.ue()? + 4;
        let order = match b.ue()? {
            0 => Order::Lsb(b.ue()? + 4),
            1 => Order::Cycle { deltas: !b.flag()?, non_ref: b.se()?, bottom: b.se()?, cycle: { let n = b.ue()?.min(255); (0..n).map(|_| b.se()).collect::<Res<_>>()? } },
            _ => Order::Decode,
        };
        if frame_num_bits > 16 || matches!(order, Order::Lsb(17..)) { return Err("H.264: SPS kaputt".into()); }
        let refs = b.ue()? as usize;
        b.bit()?;
        let (width, mut height) = (b.ue()? + 1, b.ue()? + 1);
        let interlaced = !b.flag()?;
        if interlaced {
            height *= 2;
            if b.flag()? { return no("Halbbilder"); }
        }
        if width > 128 || height > 128 { return no("grössere Bilder als 2048x2048"); }
        let direct_8x8 = b.flag()?;
        let mut crop = [0; 4];
        if b.flag()? { for (i, c) in crop.iter_mut().enumerate() { *c = b.ue()?.min(4096) * if i >= 2 && interlaced { 4 } else { 2 }; } }
        if crop[0] + crop[1] >= width * 16 || crop[2] + crop[3] >= height * 16 || refs > 16 { return Err("H.264: SPS kaputt".into()); }
        // Wie weit Bilder vertauscht sein können: steht oft dabei, sonst gilt die Grenze der Stufe (A.3.1)
        let blocks = match level { 0..=10 => 396, 11 if limits & 16 != 0 => 396, 11 => 900, 12..=20 => 2376, 21 => 4752, 22..=30 => 8100, 31 => 18000, 32 => 20480, 40 | 41 => 32768, 42 => 34816, 50 => 110_400, _ => 184_320 };
        let most = (blocks / (width * height)).clamp(1, 16) as usize;
        let reorder = if matches!(order, Order::Decode) { 0 } else { reorder(b).ok().flatten().map_or(most, |n| (n as usize).min(16)) };
        Ok((id, Sps { width, height, crop, refs: refs.max(1), reorder, interlaced, matrices: matrix, direct_8x8, big_bipred: level >= 31 && profile != 66, frame_num_bits, order }))
    }
}

/// Sucht in den Zusatzangaben (Anhang E) die grösste Vertauschung.
fn reorder(b: &mut Bits) -> Res<Option<u32>> {
    if !b.flag()? { return Ok(None); }
    if b.flag()? && b.u(8)? == 255 { b.u(32)?; }
    if b.flag()? { b.bit()?; }
    if b.flag()? { b.u(4)?; if b.flag()? { b.u(24)?; } }
    if b.flag()? { b.ue()?; b.ue()?; }
    if b.flag()? { b.u(32)?; b.u(32)?; b.bit()?; }
    let mut timing = false;
    for _ in 0..2 {
        if !b.flag()? { continue; }
        timing = true;
        let n = b.ue()?.min(31);
        b.u(8)?;
        for _ in 0..=n { b.ue()?; b.ue()?; b.bit()?; }
        b.u(20)?;
    }
    if timing { b.bit()?; }
    b.bit()?;
    if !b.flag()? { return Ok(None); }
    b.bit()?;
    for _ in 0..4 { b.ue()?; }
    b.ue().map(Some)
}

impl Pps {
    fn read(b: &mut Bits) -> Res<(u32, Self)> {
        let (id, sps) = (b.ue()?, b.ue()?);
        let (cabac, order_in_slice) = (b.flag()?, b.flag()?);
        if b.ue()? != 0 { return no("Slice-Gruppen"); }
        let active = [b.ue()? + 1, b.ue()? + 1];
        let (weighted_pred, weighted_bipred) = (b.flag()?, b.u(2)?);
        let qp = 26 + b.se()?;
        b.se()?;
        let mut p = Pps {
            sps, cabac, order_in_slice, active, weighted_pred, weighted_bipred, qp, matrices: None, chroma_qp: [b.se()?; 2],
            deblock_control: b.flag()?, constrained_intra: b.flag()?, redundant: b.flag()?, transform_8x8: false,
        };
        if b.more() {
            p.transform_8x8 = b.flag()?;
            if b.flag()? { p.matrices = Some(matrices(b, if p.transform_8x8 { 8 } else { 6 })?); }
            p.chroma_qp[1] = b.se()?;
        }
        Ok((id, p))
    }
}

/// Ein fertiges Bild, das noch gebraucht wird: als Referenz (`index` gesetzt, nur dann gehört ihm `slot`) oder zum Zeigen.
struct Frame { id: u32, slot: usize, index: Option<usize>, long: Option<u32>, num: i32, poc: [i32; 2], waiting: bool }

impl Frame { fn order(&self) -> i32 { self.poc[0].min(self.poc[1]) } }

#[derive(Default)]
pub struct Stream {
    sps: HashMap<u32, Arc<Sps>>,
    pps: HashMap<u32, Arc<Pps>>,
    frames: Vec<Frame>,
    next: u32,
    /// Ab hier in Anzeigereihenfolge sind Bilder brauchbar; `None`, solange noch kein Einstieg gefunden ist.
    from: Option<i32>,
    /// Zählerstände des letzten Bildes: frame_num, Überlauf, POC-Teile.
    last_num: i32,
    num_offset: i32,
    last_poc: (i32, i32),
}

/// Kopf einer Slice, soweit er für alle Slices eines Bildes gleich ist.
struct Head { num: i32, wrap: i32, poc: [i32; 2] }

impl Stream {
    /// Nach einem Sprung: Alte Bilder vergessen und auf den nächsten Einstieg warten.
    #[allow(dead_code)] // das Prüfprogramm springt nicht
    pub fn reset(&mut self) { self.frames.clear(); self.from = None; }

    /// Alle wartenden Bilder in Anzeigereihenfolge; danach ist nichts mehr belegt.
    pub fn flush(&mut self) -> Vec<u32> {
        self.frames.retain(|f| f.waiting);
        self.frames.sort_by_key(Frame::order);
        self.frames.drain(..).map(|f| f.id).collect()
    }

    /// Verarbeitet die Einheiten eines Bildes. `None`: nichts zu dekodieren, etwa vor dem ersten Einstieg.
    pub fn unit<'a>(&mut self, nals: &[&'a [u8]]) -> Res<Option<Step<'a>>> {
        let mut slices = vec![];
        for nal in nals {
            match nal[0] & 31 {
                7 => { let (id, s) = Sps::read(&mut Bits::new(nal))?; self.sps.insert(id, Arc::new(s)); }
                8 => { let (id, p) = Pps::read(&mut Bits::new(nal))?; self.pps.insert(id, Arc::new(p)); }
                1 | 5 => slices.push(*nal),
                2..=4 => return no("aufgeteilte Slices"),
                _ => {}
            }
        }
        if slices.is_empty() { Ok(None) } else { self.picture(&slices) }
    }

    fn picture<'a>(&mut self, nals: &[&'a [u8]]) -> Res<Option<Step<'a>>> {
        let (idr, reference) = (nals[0][0] & 31 == 5, nals[0][0] >> 5 & 3 != 0);
        let mut show = vec![];
        if idr {
            show = self.flush();
            self.from = Some(i32::MIN);
        }
        let mut shared: Option<(Arc<Sps>, Arc<Pps>, Head, Marks)> = None;
        let mut slices = vec![];
        for nal in nals {
            let mut b = Bits::new(nal);
            let first = b.ue()?;
            let kind = match b.ue()? % 5 { 0 => Kind::P, 1 => Kind::B, 2 => Kind::I, _ => return no("SP- und SI-Bilder") };
            let pps = self.pps.get(&b.ue()?).ok_or("H.264: PPS fehlt")?.clone();
            let sps = self.sps.get(&pps.sps).ok_or("H.264: SPS fehlt")?.clone();
            let (num, wrap) = (b.u(sps.frame_num_bits)? as i32, 1 << sps.frame_num_bits);
            if sps.interlaced && b.flag()? { return no("Halbbilder"); }
            if idr { b.ue()?; }
            let poc = match &shared {
                Some((.., head, _)) => { skip_poc(&mut b, &sps, &pps)?; head.poc }
                None => {
                    if first != 0 { return Err("H.264: Der Anfang des Bildes fehlt".into()); }
                    if idr { (self.last_num, self.num_offset, self.last_poc) = (num, 0, (0, 0)); }
                    if self.from.is_none() {
                        // Einstieg mitten im Film: nur bei einem I-Bild
                        if kind != Kind::I { return Ok(None); }
                        (self.last_num, self.num_offset, self.last_poc) = (num, 0, (0, 0));
                    }
                    let poc = self.poc(&mut b, &sps, &pps, num, wrap, reference)?;
                    let from = *self.from.get_or_insert(poc[0].min(poc[1]));
                    // Bilder, die vor dem Einstieg gezeigt würden, brauchen Referenzen von davor
                    if poc[0].min(poc[1]) < from { return Ok(None); }
                    poc
                }
            };
            if pps.redundant && b.ue()? != 0 { continue; }

            let direct_spatial = kind == Kind::B && b.flag()?;
            let mut active = match kind { Kind::I => [0, 0], Kind::P => [pps.active[0], 0], Kind::B => pps.active };
            if kind != Kind::I && b.flag()? { for n in active.iter_mut().filter(|n| **n > 0) { *n = b.ue()? + 1; } }
            if active.iter().any(|&n| n > 32) { return Err("H.264: Kopf der Slice kaputt".into()); }
            let mut lists = self.lists(kind, num, wrap, poc[0].min(poc[1]));
            for (list, &n) in lists.iter_mut().zip(&active) { self.reorder(&mut b, list, n as usize, num, wrap)?; }

            let (mut weights, mut weight_shift) = ([vec![], vec![]], [5, 5]);
            if kind == Kind::P && pps.weighted_pred || kind == Kind::B && pps.weighted_bipred == 1 {
                weight_shift = [b.ue()?, b.ue()?];
                if weight_shift.iter().any(|&s| s > 7) { return Err("H.264: Gewichte kaputt".into()); }
                for (w, &n) in weights.iter_mut().zip(&active) { *w = (0..n).map(|_| weight(&mut b, weight_shift)).collect::<Res<_>>()?; }
            } else if kind == Kind::B && pps.weighted_bipred == 2 {
                // Der Baustein rechnet diese Gewichte selbst aus; Apple schickt hier Nullen.
                weights = active.map(|n| vec![[(0, 0); 3]; n as usize]);
            }
            let marks = if reference { marks(&mut b, idr)? } else { Marks::Slide };
            let cabac_init = if pps.cabac && kind != Kind::I { b.ue()? } else { 0 };
            let qp = pps.qp + b.se()?;
            let (mut deblock_off, mut alpha, mut beta) = (0, 0, 0);
            if pps.deblock_control {
                deblock_off = b.ue()?;
                if deblock_off != 1 { (alpha, beta) = (b.se()?, b.se()?); }
            }
            if cabac_init > 2 || deblock_off > 2 || !(0..=51).contains(&qp) || first >= sps.width * sps.height { return Err("H.264: Kopf der Slice kaputt".into()); }
            let (skip, data_bit) = start(nal, b.at);
            slices.push(Slice {
                pps: pps.clone(), first, kind, lists, weights, weight_shift, direct_spatial, cabac_init, qp: qp as u32, deblock_off, alpha, beta,
                data: &nal[skip..], data_bit,
            });
            if shared.is_none() { shared = Some((sps, pps, Head { num, wrap, poc }, marks)); }
        }
        let (sps, pps, Head { num, wrap, mut poc }, marks) = shared.ok_or("H.264: Bild ohne Slices")?;

        let slot = (0..=sps.refs).find(|s| self.frames.iter().all(|f| f.index.is_none() || f.slot != *s)).ok_or("H.264: kein Bildspeicher frei")?;
        let mut refs = vec![None; sps.refs];
        for f in &self.frames {
            if let Some(i) = f.index { *refs.get_mut(i).ok_or("H.264: zu viele Referenzbilder")? = Some(Ref { slot: f.slot, poc: f.poc, long: f.long.is_some() }); }
        }
        let matrices = match (&sps.matrices, &pps.matrices) {
            (None, None) => None,
            (Some(s), None) => Some(resolve(s, &defaults())),
            (None, Some(p)) => Some(resolve(p, &defaults())),
            (Some(s), Some(p)) => Some(resolve(p, &resolve(s, &defaults()))),
        };
        let id = self.next;
        self.next = id.wrapping_add(1);
        let picture = Picture { id, slot, poc, reference, refs, slices, matrices, sps: sps.clone() };

        // Buchführung für die folgenden Bilder (8.2.5)
        let (mut num, mut index, mut long) = (num, None, None);
        if reference {
            (long, num) = self.mark(marks, num, wrap, sps.refs, &mut poc, &mut show)?;
            index = Some((0..sps.refs).find(|i| self.frames.iter().all(|f| f.index != Some(*i))).ok_or("H.264: zu viele Referenzbilder")?);
        }
        self.last_num = num;
        self.frames.push(Frame { id, slot, index, long, num, poc, waiting: true });
        while self.frames.iter().filter(|f| f.waiting).count() > sps.reorder {
            let next = self.frames.iter_mut().filter(|f| f.waiting).min_by_key(|f| f.order()).unwrap();
            next.waiting = false;
            show.push(next.id);
        }
        self.frames.retain(|f| f.index.is_some() || f.waiting);
        Ok(Some(Step { picture, show }))
    }

    /// Anzeigereihenfolge des Bildes, oberes und unteres Halbbild (8.2.1).
    fn poc(&mut self, b: &mut Bits, sps: &Sps, pps: &Pps, num: i32, wrap: i32, reference: bool) -> Res<[i32; 2]> {
        if self.last_num > num { self.num_offset += wrap; }
        let count = self.num_offset + num;
        Ok(match &sps.order {
            Order::Lsb(bits) => {
                let (lsb, max) = (b.u(*bits)? as i32, 1 << bits);
                let delta = if pps.order_in_slice { b.se()? } else { 0 };
                let (mut msb, last) = self.last_poc;
                if lsb < last && last - lsb >= max / 2 { msb += max; } else if lsb > last && lsb - last > max / 2 { msb -= max; }
                if reference { self.last_poc = (msb, lsb); }
                [msb + lsb, msb + lsb + delta]
            }
            Order::Cycle { deltas, non_ref, bottom, cycle } => {
                let mut d = [0, 0];
                if *deltas { d[0] = b.se()?; if pps.order_in_slice { d[1] = b.se()?; } }
                let mut n = if cycle.is_empty() { 0 } else { count };
                if !reference && n > 0 { n -= 1; }
                let mut top = d[0] + if reference { 0 } else { *non_ref };
                if n > 0 {
                    let (whole, part) = ((n - 1) / cycle.len() as i32, (n - 1) as usize % cycle.len());
                    top += whole * cycle.iter().sum::<i32>() + cycle[..=part].iter().sum::<i32>();
                }
                [top, top + bottom + d[1]]
            }
            Order::Decode => [2 * count - !reference as i32; 2],
        })
    }

    /// Kurzzeit-Referenz mit der laufenden Nummer, die ein Bild mit `num` ihr gibt (8.2.4.1).
    fn short(&self, num: i32, wrap: i32) -> impl Iterator<Item = (i32, usize)> + '_ {
        self.frames.iter().filter(|f| f.long.is_none()).filter_map(move |f| Some((if f.num > num { f.num - wrap } else { f.num }, f.index?)))
    }

    fn long(&self) -> impl Iterator<Item = (u32, usize)> + '_ { self.frames.iter().filter_map(|f| Some((f.long?, f.index?))) }

    /// Referenzlisten in der Grundreihenfolge (8.2.4.2).
    fn lists(&self, kind: Kind, num: i32, wrap: i32, now: i32) -> [Vec<u8>; 2] {
        let mut long: Vec<_> = self.long().collect();
        long.sort();
        let join = |short: Vec<usize>| short.into_iter().chain(long.iter().map(|l| l.1)).map(|i| i as u8).collect::<Vec<u8>>();
        match kind {
            Kind::I => [vec![], vec![]],
            Kind::P => {
                let mut short: Vec<_> = self.short(num, wrap).collect();
                short.sort_by_key(|s| -s.0);
                [join(short.into_iter().map(|s| s.1).collect()), vec![]]
            }
            Kind::B => {
                let mut near: Vec<_> = self.frames.iter().filter(|f| f.long.is_none()).filter_map(|f| Some((f.order(), f.index?))).collect();
                near.sort_by_key(|n| ((n.0 - now).abs(), n.0));
                let side = |past: bool| near.iter().filter(move |n| (n.0 < now) == past).map(|n| n.1);
                let one = join(side(true).chain(side(false)).collect());
                let mut two = join(side(false).chain(side(true)).collect());
                if two.len() > 1 && one == two { two.swap(0, 1); }
                [one, two]
            }
        }
    }

    /// Umsortieren nach den Angaben in der Slice und auf Länge bringen (8.2.4.3).
    fn reorder(&self, b: &mut Bits, list: &mut Vec<u8>, len: usize, num: i32, wrap: i32) -> Res<()> {
        if len == 0 { return Ok(()); }
        if b.flag()? {
            let (mut at, mut near) = (0, num);
            loop {
                let op = b.ue()?;
                if op == 3 { break; }
                let v = b.ue()?;
                let found = match op {
                    0 | 1 => {
                        let d = v as i32 + 1;
                        near = (if op == 0 { near - d } else { near + d }).rem_euclid(wrap);
                        let want = if near > num { near - wrap } else { near };
                        self.short(num, wrap).find(|s| s.0 == want).map(|s| s.1)
                    }
                    2 => self.long().find(|l| l.0 == v).map(|l| l.1),
                    _ => return Err("H.264: Kopf der Slice kaputt".into()),
                }.ok_or("H.264: ein Referenzbild fehlt")? as u8;
                if at >= len { return Err("H.264: Kopf der Slice kaputt".into()); }
                let mut tail = list.split_off(at.min(list.len()));
                tail.retain(|&i| i != found);
                list.push(found);
                list.append(&mut tail);
                at += 1;
            }
        }
        if list.is_empty() { return Err("H.264: ein Referenzbild fehlt".into()); }
        list.truncate(len);
        // Freie Plätze darf der Strom nicht benutzen; tut er es doch, gilt das erste Bild.
        list.resize(len, list[0]);
        Ok(())
    }

    /// Welche Bilder Referenz bleiben (8.2.5.3, 8.2.5.4). Liefert Langzeit-Nummer und frame_num des neuen Bildes.
    fn mark(&mut self, marks: Marks, num: i32, wrap: i32, max: usize, poc: &mut [i32; 2], show: &mut Vec<u32>) -> Res<(Option<u32>, i32)> {
        let drop = |frames: &mut Vec<Frame>, index: Option<usize>| for f in frames.iter_mut().filter(|f| f.index.is_some() && f.index == index) { (f.index, f.long) = (None, None); };
        let mut own = None;
        let ops = match marks {
            Marks::Slide => {
                if self.frames.iter().filter(|f| f.index.is_some()).count() >= max {
                    let oldest = self.short(num, wrap).min().map(|s| s.1);
                    drop(&mut self.frames, oldest);
                }
                return Ok((None, num));
            }
            Marks::Idr(long) => return Ok((long.then_some(0), num)),
            Marks::Ops(ops) => ops,
        };
        let mut out = num;
        for (op, a, c) in ops {
            let short = |s: &Self| s.short(num, wrap).find(|s| s.0 == num - (a as i32 + 1)).map(|s| s.1);
            let long = |s: &Self, n: u32| s.long().find(|l| l.0 == n).map(|l| l.1);
            match op {
                1 => { let i = short(self); drop(&mut self.frames, i); }
                2 => { let i = long(self, a); drop(&mut self.frames, i); }
                3 => {
                    let (i, old) = (short(self), long(self, c));
                    drop(&mut self.frames, old);
                    if let Some(f) = self.frames.iter_mut().find(|f| f.index.is_some() && f.index == i) { f.long = Some(c); }
                }
                4 => for f in self.frames.iter_mut().filter(|f| f.long.is_some_and(|l| l >= a)) { (f.index, f.long) = (None, None); },
                5 => {
                    show.extend(self.flush());
                    let low = poc[0].min(poc[1]);
                    *poc = poc.map(|p| p - low);
                    (out, self.num_offset, self.last_poc) = (0, 0, (0, poc[0]));
                }
                _ => { let old = long(self, a); drop(&mut self.frames, old); own = Some(a); }
            }
        }
        Ok((own, out))
    }
}

/// Überliest die Angaben zur Anzeigereihenfolge, sie stehen in jeder Slice gleich.
fn skip_poc(b: &mut Bits, sps: &Sps, pps: &Pps) -> Res<()> {
    match sps.order {
        Order::Lsb(bits) => { b.u(bits)?; if pps.order_in_slice { b.se()?; } }
        Order::Cycle { deltas: true, .. } => { b.se()?; if pps.order_in_slice { b.se()?; } }
        _ => {}
    }
    Ok(())
}

/// Angaben der Slice, welche Bilder Referenz bleiben.
enum Marks { Slide, Idr(bool), Ops(Vec<(u32, u32, u32)>) }

fn marks(b: &mut Bits, idr: bool) -> Res<Marks> {
    if idr { b.bit()?; return Ok(Marks::Idr(b.flag()?)); }
    if !b.flag()? { return Ok(Marks::Slide); }
    let mut ops = vec![];
    loop {
        match b.ue()? {
            0 => return Ok(Marks::Ops(ops)),
            op @ (1 | 2 | 4 | 6) => ops.push((op, b.ue()?, 0)),
            3 => ops.push((3, b.ue()?, b.ue()?)),
            5 => ops.push((5, 0, 0)),
            _ => return Err("H.264: Kopf der Slice kaputt".into()),
        }
    }
}

fn weight(b: &mut Bits, shift: [u32; 2]) -> Res<Weight> {
    let mut w = [(1 << shift[0], 0), (1 << shift[1], 0), (1 << shift[1], 0)];
    if b.flag()? { w[0] = (b.se()?, b.se()?); }
    if b.flag()? { for c in &mut w[1..] { *c = (b.se()?, b.se()?); } }
    Ok(w)
}

/// Rechnet ein Bit ohne 03-Bytes in Byte und Bit des rohen Stroms um. Davor stehende Nullbytes kommen mit,
/// damit der Baustein ein folgendes 03-Byte noch erkennt.
fn start(nal: &[u8], bit: usize) -> (usize, u32) {
    let (mut left, mut zeros) = (bit / 8, 0);
    for (i, &b) in nal.iter().enumerate() {
        if b == 3 && zeros >= 2 { zeros = 0; continue; }
        if left == 0 { let back = zeros.min(2); return (i - back, (back * 8 + bit % 8) as u32); }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        left -= 1;
    }
    (nal.len(), 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spielt einen Strom durch und prüft, dass jedes Bild genau einmal und in Reihenfolge erscheint.
    fn play(data: &[u8], skip: usize) -> Vec<Kind> {
        let (mut s, mut kinds, mut busy, mut shown) = (Stream::default(), vec![], HashMap::new(), vec![]);
        let mut round = 0;
        for u in units(data).into_iter().skip(skip) {
            let Some(t) = s.unit(&u).unwrap() else { continue };
            let p = t.picture;
            if p.refs.iter().all(Option::is_none) { round += 1; }
            assert!(p.slot <= p.sps.refs);
            assert!(p.refs.iter().flatten().all(|r| r.slot != p.slot));
            for x in &p.slices {
                assert!(x.data_bit < 24);
                for l in x.lists.iter().flatten() { assert!(p.refs[*l as usize].is_some()); }
            }
            assert!(p.slices.windows(2).all(|w| w[0].first < w[1].first));
            busy.insert(p.id, (round, p.poc[0]));
            kinds.push(p.slices[0].kind);
            for x in t.show { shown.push(busy.remove(&x).expect("Bild fehlt")); }
        }
        shown.extend(s.flush().into_iter().map(|x| busy.remove(&x).unwrap()));
        assert!(busy.is_empty() && shown.len() == kinds.len() && shown.is_sorted(), "{shown:?}");
        kinds
    }

    #[test]
    fn testfilme() {
        let film = include_bytes!("bild/film.h264");
        let kinds = play(film, 0);
        assert_eq!(kinds.len(), 72);
        assert_eq!(kinds[..6], [Kind::I, Kind::P, Kind::B, Kind::B, Kind::B, Kind::P]);
        for data in [&include_bytes!("bild/p.h264")[..], include_bytes!("bild/p_refs.h264"), include_bytes!("bild/b_raum.h264"), include_bytes!("bild/b_zeit.h264"), include_bytes!("bild/b_cavlc.h264")] {
            assert_eq!(play(data, 0).len(), 48);
        }
        let krumm = include_bytes!("bild/krumm.h264");
        assert_eq!(play(krumm, 0).len(), 40);
        assert_eq!(Stream::default().unit(&units(krumm)[0]).unwrap().unwrap().picture.sps.crop, [0, 14, 0, 10]);
        // Einstieg mitten im Film: weiter geht es beim nächsten I-Bild
        let mut s = Stream::default();
        let u = units(film);
        s.unit(&u[0]).unwrap();
        s.reset();
        let got: Vec<_> = u[5..].iter().filter_map(|u| s.unit(u).unwrap()).collect();
        assert_eq!(got[0].picture.slices[0].kind, Kind::I);
        assert!(got.len() > 30 && got.len() < 60);
    }

    #[test]
    fn slices_und_matrizen() {
        let data = include_bytes!("bild/slices.h264");
        assert_eq!(play(data, 0).len(), 30);
        let mut s = Stream::default();
        let p = s.unit(&units(data)[0]).unwrap().unwrap().picture;
        assert_eq!(p.slices.iter().map(|s| s.first).collect::<Vec<_>>(), [0, 80, 160, 220]);
        let m = p.matrices.unwrap(); // x264 cqm=jvt: die Vorgaben der Norm
        assert!(m == defaults());
        // Ersatzregel: fehlt Cb, gilt Y; fehlt die erste, gilt die Vorlage
        let r = resolve(&[Matrix::Own(vec![9; 16])], &defaults());
        assert_eq!((r[2].clone(), r[3][0], r[7][0]), (vec![9; 16], 10, 9));
    }

    #[test]
    fn listen() {
        // Referenzen: Nummern 14, 15, 0 (nach Überlauf bei 16), dazu eine Langzeit-Referenz
        let mut s = Stream::default();
        for (i, (num, poc, long)) in [(14, 40, None), (15, 60, None), (0, 44, None), (3, 2, Some(0))].into_iter().enumerate() {
            s.frames.push(Frame { id: i as u32, slot: i, index: Some(i), long, num, poc: [poc, poc + 1], waiting: false });
        }
        assert_eq!(s.lists(Kind::P, 1, 16, 70)[0], [2, 1, 0, 3]);
        assert_eq!(s.lists(Kind::B, 1, 16, 50), [vec![2, 0, 1, 3], vec![1, 2, 0, 3]]);
        assert_eq!(s.lists(Kind::B, 1, 16, 70), [vec![1, 2, 0, 3], vec![2, 1, 0, 3]]); // gleiche Listen: vertauscht
        // Umsortieren: Bild mit Abstand 3 (Nummer 14) nach vorn, dann die Langzeit-Referenz
        // Bits: 1, ue(0), ue(2), ue(2), ue(0), ue(3) = 1 1 011 011 1 00100
        let mut list = vec![2, 1, 0, 3];
        s.reorder(&mut Bits { data: vec![0b1101_1011, 0b1001_0000], at: 0 }, &mut list, 3, 1, 16).unwrap();
        assert_eq!(list, [0, 3, 2]);
        // Gleitendes Fenster wirft Nummer 14 weg, die älteste
        let mut poc = [0, 0];
        s.mark(Marks::Slide, 1, 16, 4, &mut poc, &mut vec![]).unwrap();
        assert!(s.frames[0].index.is_none() && s.frames[1].index.is_some());
        // Befehle: Nummer 15 wird Langzeit 0 (verdrängt die alte), dann Nummer 0 weg
        s.mark(Marks::Ops(vec![(3, 1, 0), (1, 0, 0)]), 1, 16, 4, &mut poc, &mut vec![]).unwrap();
        assert_eq!(s.frames.iter().map(|f| (f.index, f.long)).collect::<Vec<_>>(), [(None, None), (Some(1), Some(0)), (None, None), (None, None)]);
    }

    #[test]
    fn kaputtes() {
        let data = include_bytes!("bild/film.h264");
        for n in 0..3000 {
            // abgeschnitten und verfälscht: Fehler ja, Absturz nein
            let mut d = data[..n * 9].to_vec();
            if let Some(b) = d.get_mut(n * 7) { *b ^= 0x55; }
            let mut s = Stream::default();
            for u in units(&d) { let _ = s.unit(&u); }
        }
    }

    #[test]
    fn drei_bytes() {
        assert_eq!(Bits::new(&[0, 0, 3, 3, 0, 0, 3, 0, 0, 3, 1]).data, [0, 0, 3, 0, 0, 0, 0, 1]);
        assert_eq!(nals(&[0, 0, 0, 1, 9, 8, 0, 0, 0, 1, 7, 0, 0, 1]), [&[9u8, 8][..], &[7]]);
        assert_eq!(start(&[1, 2, 5, 9], 18), (2, 2));
        assert_eq!(start(&[1, 0, 0, 3, 1, 7], 25), (4, 1)); // hinter dem 03-Byte
        assert_eq!(start(&[1, 0, 0, 3, 1, 7], 17), (1, 9)); // mitten in den Nullen
    }
}
