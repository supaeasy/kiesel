//! Der Video-Baustein des iPads als GStreamer-Decoder „vxddec“. playbin wählt ihn für passende Filme von selbst.

use crate::vxd::{self, h264::{nals, Sps, Stream, NEVER}, Decoder};
use gst::{glib, prelude::*, subclass::prelude::*};
use std::{collections::{HashMap, VecDeque}, sync::{Mutex, OnceLock}};

/// So gross wird höchstens ausgegeben, den Rest verkleinert der Baustein: das Display im Querformat.
const SCREEN: Option<(u32, u32)> = Some((1024, 768));
/// So viele Bilder dürfen hintereinander misslingen.
const PATIENCE: u32 = 50;

pub fn register() {
    if !vxd::available() { return; }
    if gst::Element::register(None, "vxddec", gst::Rank::__Unknown(400), VxdDec::static_type()).is_err() { eprintln!("Video-Baustein nicht angemeldet"); }
}

/// Farben nach BT.709? Steht nichts dabei, entscheidet wie üblich die Höhe.
pub fn hd(colorimetry: Option<&str>, height: u32) -> bool {
    match colorimetry {
        Some("bt709") => true,
        Some("bt601") => false,
        Some(c) if c.split(':').count() == 4 => c.split(':').nth(1) == Some("3"),
        _ => height >= 720,
    }
}

glib::wrapper! { pub struct VxdDec(ObjectSubclass<Inner>) @extends gst::Element, gst::Object; }

#[derive(Default)]
struct State {
    stream: Stream,
    decoder: Option<Decoder>,
    /// Fertige Bilder, die noch nicht an der Reihe sind.
    wait: HashMap<u32, gst::Buffer>,
    /// Zeitpunkte der dekodierten Bilder in der Reihenfolge des Stroms.
    times: VecDeque<Option<gst::ClockTime>>,
    input: Option<gst::Caps>,
    output: Option<gst::Caps>,
    /// Ereignisse, die erst nach der Angabe des Bildformats weiterdürfen.
    held: Vec<gst::Event>,
    failed: u32,
}

/// Was nach dem Rechnen, ohne Sperre, weitergegeben wird.
#[derive(Default)]
struct Out { events: Vec<gst::Event>, frames: Vec<gst::Buffer> }

pub struct Inner { sink: gst::Pad, src: gst::Pad, state: Mutex<State> }

fn gcd(a: u64, b: u64) -> u64 { if b == 0 { a } else { gcd(b, a % b) } }

/// Beschreibt die ausgegebenen Bilder. `input` nennt Bildrate, Seitenverhältnis der Pixel und Farben.
fn describe(input: Option<&gst::Caps>, sps: &Sps, (w, h): (u32, u32)) -> gst::Caps {
    let s = input.and_then(|c| c.structure(0));
    let get = |k| s.and_then(|s| s.get::<gst::Fraction>(k).ok()).filter(|f| f.numer() > 0);
    let (sw, sh) = sps.visible();
    let par = get("pixel-aspect-ratio").unwrap_or(gst::Fraction::new(1, 1));
    let (n, d) = (par.numer() as u64 * sw as u64 * h as u64, par.denom() as u64 * sh as u64 * w as u64);
    let g = gcd(n, d).max(1);
    let color = s.and_then(|s| s.get::<String>("colorimetry").ok()).unwrap_or_else(|| if hd(None, sh) { "bt709" } else { "bt601" }.into());
    gst::Caps::builder("video/x-raw").field("format", "I420").field("width", w as i32).field("height", h as i32)
        .field("pixel-aspect-ratio", gst::Fraction::new((n / g) as i32, (d / g) as i32))
        .field("framerate", get("framerate").unwrap_or(gst::Fraction::new(0, 1)))
        .field("interlace-mode", "progressive").field("colorimetry", color).build()
}

impl State {
    fn release(&mut self, ids: Vec<u32>, out: &mut Out) {
        for id in ids {
            let Some(mut f) = self.wait.remove(&id) else { continue };
            let time = self.times.pop_front().flatten();
            // AVI kennt keine Anzeigezeit: Dort gehört dem n-ten gezeigten Bild der n-te Zeitpunkt.
            if let (None, Some(b)) = (f.pts(), f.get_mut()) { b.set_pts(time); }
            out.frames.push(f);
        }
    }

    fn forget(&mut self) { self.stream.reset(); self.wait.clear(); self.times.clear(); }

    /// Verarbeitet ein Bild des Stroms.
    fn frame(&mut self, buf: &gst::Buffer, out: &mut Out) -> Result<(), String> {
        let map = buf.map_readable().map_err(|e| e.to_string())?;
        let Some(step) = self.stream.unit(&nals(&map))? else { return Ok(()) };
        let p = &step.picture;
        if !self.decoder.as_ref().is_some_and(|d| d.fits(&p.sps, SCREEN)) {
            drop(self.decoder.take()); // erst den Speicher des alten freigeben
            self.decoder = Some(Decoder::new(&p.sps, SCREEN)?);
        }
        let Some(d) = self.decoder.as_mut() else { return Ok(()) };
        let good = d.decode(p);
        if good.is_err() { self.decoder = None; }
        good?; // ein beschädigtes Bild wird gezeigt, wie es ist
        let Some(d) = self.decoder.as_ref() else { return Ok(()) };
        let mut frame = gst::Buffer::with_size(d.bytes()).map_err(|e| e.to_string())?;
        if let Some(b) = frame.get_mut() {
            b.set_pts(buf.pts());
            b.set_duration(buf.duration());
            d.copy(p.slot, &mut b.map_writable().map_err(|e| e.to_string())?);
        }
        let caps = describe(self.input.as_ref(), &p.sps, d.size());
        if self.output.as_ref() != Some(&caps) {
            // Was noch wartet, hat das alte Format
            self.wait.clear();
            self.times.clear();
            out.events.push(gst::event::Caps::new(&caps));
            out.events.append(&mut self.held);
            self.output = Some(caps);
        }
        self.wait.insert(p.id, frame);
        self.times.push_back(buf.dts());
        self.failed = 0;
        self.release(step.show, out);
        Ok(())
    }
}

impl Inner {
    fn send(&self, out: Out) -> Result<gst::FlowSuccess, gst::FlowError> {
        for e in out.events { self.src.push_event(e); }
        for f in out.frames { self.src.push(f)?; }
        Ok(gst::FlowSuccess::Ok)
    }

    fn chain(&self, buf: gst::Buffer) -> Result<gst::FlowSuccess, gst::FlowError> {
        let mut out = Out::default();
        {
            let mut s = self.state.lock().unwrap();
            if let Err(e) = s.frame(&buf, &mut out) {
                // Weiter beim nächsten Einstieg; nur wenn gar nichts mehr geht, aufgeben
                s.forget();
                s.failed += 1;
                if s.failed == 1 { eprintln!("Video-Baustein: {e}"); }
                if s.failed >= PATIENCE || s.decoder.is_none() && e.starts_with(NEVER) {
                    drop(s);
                    gst::element_imp_error!(self, gst::StreamError::Decode, ("{}", e));
                    return Err(gst::FlowError::Error);
                }
            }
        }
        self.send(out)
    }

    fn event(&self, event: gst::Event) -> bool {
        use gst::EventView::*;
        match event.view() {
            Caps(c) => { self.state.lock().unwrap().input = Some(c.caps_owned()); return true; }
            FlushStop(_) => {
                let mut s = self.state.lock().unwrap();
                s.forget();
                s.held.clear();
            }
            Eos(_) => {
                let mut out = Out::default();
                { let mut s = self.state.lock().unwrap(); let ids = s.stream.flush(); s.release(ids, &mut out); }
                let _ = self.send(out);
            }
            StreamStart(_) => {}
            _ if event.is_serialized() && event.is_sticky() => {
                let mut s = self.state.lock().unwrap();
                if s.output.is_none() { s.held.push(event); return true; }
            }
            _ => {}
        }
        gst::Pad::event_default(&self.sink, Some(&*self.obj()), event)
    }
}

#[glib::object_subclass]
impl ObjectSubclass for Inner {
    const NAME: &'static str = "KieselVxdDec";
    type Type = VxdDec;
    type ParentType = gst::Element;

    fn with_class(class: &Self::Class) -> Self {
        let sink = gst::Pad::builder_from_template(&class.pad_template("sink").unwrap())
            .chain_function(|_, parent, buf| Inner::catch_panic_pad_function(parent, || Err(gst::FlowError::Error), |s| s.chain(buf)))
            .event_function(|_, parent, event| Inner::catch_panic_pad_function(parent, || false, |s| s.event(event)))
            .build();
        Inner { sink, src: gst::Pad::from_template(&class.pad_template("src").unwrap()), state: Mutex::default() }
    }
}

impl ObjectImpl for Inner {
    fn constructed(&self) {
        self.parent_constructed();
        for p in [&self.sink, &self.src] { let _ = self.obj().add_pad(p); }
    }
}

impl GstObjectImpl for Inner {}

impl ElementImpl for Inner {
    fn metadata() -> Option<&'static gst::subclass::ElementMetadata> {
        static M: OnceLock<gst::subclass::ElementMetadata> = OnceLock::new();
        Some(M.get_or_init(|| gst::subclass::ElementMetadata::new("VXD390", "Codec/Decoder/Video/Hardware", "H.264 mit dem Video-Baustein des iPad mini 1", "Kiesel")))
    }

    fn pad_templates() -> &'static [gst::PadTemplate] {
        static T: OnceLock<Vec<gst::PadTemplate>> = OnceLock::new();
        T.get_or_init(|| {
            // Alles, was der Treiber ablehnt, gar nicht erst annehmen: Dann nimmt playbin den Prozessor.
            let sink = gst::Caps::builder("video/x-h264").field("stream-format", "byte-stream").field("alignment", "au")
                .field("profile", gst::List::new(["constrained-baseline", "baseline", "main", "high", "progressive-high", "constrained-high"]))
                .field("width", gst::IntRange::new(16, 2048)).field("height", gst::IntRange::new(16, 2048))
                .field("interlace-mode", "progressive").build();
            let src = gst::Caps::builder("video/x-raw").field("format", "I420").build();
            vec![
                gst::PadTemplate::new("sink", gst::PadDirection::Sink, gst::PadPresence::Always, &sink).unwrap(),
                gst::PadTemplate::new("src", gst::PadDirection::Src, gst::PadPresence::Always, &src).unwrap(),
            ]
        })
    }

    fn change_state(&self, t: gst::StateChange) -> Result<gst::StateChangeSuccess, gst::StateChangeError> {
        let done = self.parent_change_state(t);
        // Strom aus und Speicher frei, sobald nichts mehr läuft
        if t == gst::StateChange::PausedToReady { *self.state.lock().unwrap() = State::default(); }
        done
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vxd::h264::units;

    #[test]
    fn beschreibung() {
        gst::init().unwrap();
        let film = include_bytes!("../vxd/bild/krumm.h264");
        let sps = Stream::default().unit(&units(film)[0]).unwrap().unwrap().picture.sps.clone();
        let input = gst::Caps::builder("video/x-h264").field("framerate", gst::Fraction::new(24, 1)).field("pixel-aspect-ratio", gst::Fraction::new(2, 1)).build();
        let c = describe(Some(&input), &sps, (161, 182)); // halbe Breite: Pixel doppelt so breit
        let s = c.structure(0).unwrap();
        assert_eq!(s.get::<gst::Fraction>("pixel-aspect-ratio").unwrap(), gst::Fraction::new(4, 1));
        assert_eq!((s.get::<gst::Fraction>("framerate").unwrap(), s.get::<&str>("colorimetry").unwrap()), (gst::Fraction::new(24, 1), "bt601"));
    }

    #[test]
    fn zeiten() {
        gst::init().unwrap();
        let ms = gst::ClockTime::from_mseconds;
        let mut s = State::default();
        for (id, dts) in [(0, 0), (1, 40), (2, 80)] {
            s.wait.insert(id, gst::Buffer::new());
            s.times.push_back(Some(ms(dts)));
        }
        let mut own = gst::Buffer::new();
        own.get_mut().unwrap().set_pts(ms(500));
        s.wait.insert(3, own);
        s.times.push_back(Some(ms(120)));
        let mut out = Out::default();
        s.release(vec![0, 2, 1, 3], &mut out); // gezeigt wird in anderer Reihenfolge als dekodiert
        assert_eq!(out.frames.iter().map(|f| f.pts().unwrap()).collect::<Vec<_>>(), [ms(0), ms(40), ms(80), ms(500)]);
    }

    #[test]
    fn farben() {
        assert!(hd(Some("bt709"), 100) && hd(Some("2:3:5:1"), 100) && hd(None, 720));
        assert!(!hd(Some("bt601"), 1080) && !hd(Some("2:4:16:4"), 1080) && !hd(None, 576));
    }
}
