//! Prüfprogramm für den Video-Baustein im iPad mini 1 (Treiber: driver.rs).
//!
//!   vxd speicher                         nur Speicher holen und prüfen, fasst den Baustein nicht an
//!   vxd film film.h264 film.yuv [BxH]    Film dekodieren und als I420 in Anzeigereihenfolge ablegen,
//!                                        mit BxH höchstens so gross (der Baustein verkleinert)

#[path = "driver.rs"]
mod driver;

use driver::{h264::{units, Stream}, Decoder, Memory, BYTES};
use std::{collections::HashMap, fs::File, io::Write, time::{Duration, Instant}};

fn film(path: &str, out: &str, most: Option<(u32, u32)>) -> Result<(), String> {
    let data = std::fs::read(path).map_err(|e| format!("{path}: {e}"))?;
    let mut out = std::io::BufWriter::new(File::create(out).map_err(|e| format!("{out}: {e}"))?);
    let (mut stream, mut decoder, mut wait) = (Stream::default(), None::<Decoder>, HashMap::new());
    let (mut count, mut work, mut copy, mut worst) = (0, Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let mut show = |ids: Vec<u32>, wait: &mut HashMap<u32, Vec<u8>>| ids.into_iter().try_for_each(|i| out.write_all(&wait.remove(&i).unwrap()).map_err(|e| e.to_string()));
    for u in units(&data) {
        let Some(step) = stream.unit(&u)? else { continue };
        let p = &step.picture;
        if !decoder.as_ref().is_some_and(|d| d.fits(&p.sps, most)) { drop(decoder.take()); decoder = Some(Decoder::new(&p.sps, most)?); }
        let d = decoder.as_mut().unwrap();
        let begin = Instant::now();
        let good = d.decode(p).inspect_err(|_| d.state())?;
        let took = begin.elapsed();
        if !good { eprintln!("Bild {count} ist beschädigt"); }
        let mut frame = vec![0; d.bytes()];
        d.copy(p.slot, &mut frame);
        (count, work, copy, worst) = (count + 1, work + took, copy + begin.elapsed() - took, worst.max(took));
        // Füllbytes am Zeilenende weg, ffmpeg schreibt auch keine
        let (w, h) = (d.size().0 as usize, d.size().1 as usize);
        let (y, c) = frame.split_at(w.next_multiple_of(4) * h);
        let tight = |p: &[u8], w: usize| p.chunks(w.next_multiple_of(4)).flat_map(|l| l[..w].to_vec()).collect::<Vec<u8>>();
        wait.insert(p.id, [tight(y, w), tight(c, w / 2)].concat());
        show(step.show, &mut wait)?;
    }
    show(stream.flush(), &mut wait)?;
    let d = decoder.ok_or("Kein Bild im Film gefunden")?;
    let ms = |t: Duration| t.as_secs_f64() * 1e3 / count as f64;
    eprintln!("{count} Bilder {}x{}: dekodieren {:.2} ms (längstes {:.2}), abholen {:.2} ms", d.size().0, d.size().1, ms(work), worst.as_secs_f64() * 1e3, ms(copy));
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let size = |s: &str| s.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)));
    let done = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["speicher"] => Memory::new(BYTES).and_then(|m| m.check()).map(|at| eprintln!("3 MB ab {at:#x}, beschreibbar")),
        ["film", from, to] if driver::available() => film(from, to, None),
        ["film", from, to, most] if driver::available() && size(most).is_some() => film(from, to, size(most)),
        ["film", ..] => Err(format!("Geht nur auf dem iPad mini 1 mit {}", driver::FIRMWARE_PATH)),
        _ => Err("Aufruf: vxd speicher | vxd film film.h264 film.yuv [BxH]".into()),
    };
    if let Err(e) = done { eprintln!("FEHLER {e}"); std::process::exit(1); }
}
