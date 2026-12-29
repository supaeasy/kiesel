//! Plakate entschlüsseln mit libjpeg-turbo. GTKs eigener Weg startet dafür Hilfsprozesse und braucht zehnmal so lange.

use std::ffi::{c_int, c_ulong, c_void};

#[link(name = "turbojpeg")]
extern "C" {
    fn tjInitDecompress() -> *mut c_void;
    fn tjDecompressHeader3(h: *mut c_void, d: *const u8, n: c_ulong, w: *mut c_int, h: *mut c_int, sub: *mut c_int, cs: *mut c_int) -> c_int;
    fn tjDecompress2(h: *mut c_void, d: *const u8, n: c_ulong, out: *mut u8, w: c_int, pitch: c_int, h: c_int, format: c_int, flags: c_int) -> c_int;
    fn tjDestroy(h: *mut c_void) -> c_int;
}

/// Bild mit vier Byte je Punkt (Blau, Grün, Rot, frei), wie Cairo es für RGB24 erwartet.
pub struct Picture { pub w: i32, pub h: i32, pub data: Vec<u8> }

pub fn decode(jpeg: &[u8]) -> Option<Picture> {
    const BGRX: c_int = 3;
    // Sicher: Die Bibliothek liest nur `jpeg` und schreibt höchstens `pitch * h` Byte.
    unsafe {
        let t = tjInitDecompress();
        if t.is_null() { return None; }
        let (mut w, mut h, mut sub, mut cs) = (0, 0, 0, 0);
        let mut out = None;
        if tjDecompressHeader3(t, jpeg.as_ptr(), jpeg.len() as c_ulong, &mut w, &mut h, &mut sub, &mut cs) == 0 && (1..=2048).contains(&w) && (1..=2048).contains(&h) {
            let mut data = vec![0u8; (w * h * 4) as usize];
            if tjDecompress2(t, jpeg.as_ptr(), jpeg.len() as c_ulong, data.as_mut_ptr(), w, w * 4, h, BGRX, 0) == 0 { out = Some(Picture { w, h, data }); }
        }
        tjDestroy(t);
        out
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn red() {
        // 8x8 rot, mit ffmpeg erzeugt
        let p = super::decode(include_bytes!("../tests/rot.jpg")).unwrap();
        assert_eq!((p.w, p.h, p.data.len()), (8, 8, 256));
        assert!(p.data[2] > 240 && p.data[0] < 20 && p.data[1] < 20);
        assert!(super::decode(b"kein Bild").is_none() && super::decode(&[]).is_none());
    }
}
