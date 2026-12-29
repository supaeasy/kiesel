//! Werbung und Tracker gar nicht erst laden. Auf diesem Prozessor ist das der grösste Gewinn bei Nachrichtenseiten.
//! Selbst zusammengestellt: nur Anbieter, ohne die Seiten weiter funktionieren, und nur eingebettet, nie als eigene Seite.

use crate::system;
use gtk::{gio, glib::{self, translate::*}};
use std::{cell::RefCell, ffi::c_void, ptr};
use webkit2gtk::ffi;

const DOMAINS: &[&str] = &[
    // Werbung
    "doubleclick.net", "googlesyndication.com", "googleadservices.com", "adservice.google.com", "amazon-adsystem.com", "adnxs.com", "adsrvr.org",
    "criteo.com", "criteo.net", "pubmatic.com", "rubiconproject.com", "openx.net", "casalemedia.com", "indexww.com", "smartadserver.com", "adform.net",
    "yieldlab.net", "yieldlove.com", "teads.tv", "taboola.com", "outbrain.com", "plista.com", "ligatus.com", "media.net", "sharethrough.com",
    "3lift.com", "bidswitch.net", "lijit.com", "sovrn.com", "gumgum.com", "seedtag.com", "stroeerdigitalgroup.de", "stroeerdp.de", "adition.com",
    "emetriq.de", "theadex.com", "connatix.com", "primis.tech", "adsafeprotected.com", "moatads.com", "doubleverify.com", "flashtalking.com",
    "serving-sys.com", "adalliance.io", "asadcdn.com", "nativendo.de", "contextweb.com", "adscale.de", "zemanta.com", "revcontent.com", "mgid.com",
    // Beobachtung
    "google-analytics.com", "googletagmanager.com", "googletagservices.com", "scorecardresearch.com", "quantserve.com", "quantcount.com", "hotjar.com",
    "chartbeat.com", "chartbeat.net", "ioam.de", "iocnt.net", "infonline.de", "mookie1.com", "demdex.net", "everesttech.net", "omtrdc.net", "2o7.net",
    "bluekai.com", "krxd.net", "exelator.com", "agkn.com", "rlcdn.com", "crwdcntrl.net", "tapad.com", "id5-sync.com", "liadm.com", "zeotap.com",
    "permutive.com", "newrelic.com", "nr-data.net", "clarity.ms", "mouseflow.com", "fullstory.com", "segment.io", "mixpanel.com", "amplitude.com",
    "branch.io", "appsflyer.com", "adjust.com", "parsely.com", "optimizely.com", "vwo.com", "kameleoon.eu", "etracker.com", "etracker.de", "econda-monitor.de",
    "webtrekk.net", "wt-safetag.com", "mapp.com", "matomo.cloud", "connect.facebook.net", "ads-twitter.com", "analytics.tiktok.com", "h-cdn.com", "bat.bing.com", "snap.licdn.com",
];

/// Regeln in WebKits Format.
fn rules() -> String {
    let list: Vec<String> = DOMAINS.iter().map(|d| format!(
        r#"{{"trigger":{{"url-filter":"^https?://([^/]+\\.)?{}[:/]","load-type":["third-party"]}},"action":{{"type":"block"}}}}"#, d.replace('.', "\\\\."))).collect();
    format!("[{}]", list.join(","))
}

thread_local!(static FILTER: RefCell<*mut ffi::WebKitUserContentFilter> = const { RefCell::new(ptr::null_mut()) });

/// Übersetzt die Regeln beim ersten Start und nach jeder Änderung, sonst liegen sie fertig auf der Platte.
pub fn prepare() {
    let rules = rules();
    // Der Name hängt am Inhalt: geänderte Regeln werden neu übersetzt.
    let id = format!("kiesel-{:x}", rules.bytes().fold(5381u64, |h, b| h.wrapping_mul(33) ^ b as u64));
    unsafe extern "C" fn loaded(store: *mut glib::gobject_ffi::GObject, r: *mut gio::ffi::GAsyncResult, data: *mut c_void) {
        let job = Box::from_raw(data.cast::<(String, String)>());
        let mut err = ptr::null_mut();
        let f = ffi::webkit_user_content_filter_store_load_finish(store.cast(), r, &mut err);
        if !f.is_null() { return FILTER.with(|c| *c.borrow_mut() = f); }
        glib::ffi::g_clear_error(&mut err);
        let bytes = glib::Bytes::from(job.1.as_bytes());
        ffi::webkit_user_content_filter_store_save(store.cast(), job.0.to_glib_none().0, bytes.to_glib_none().0, ptr::null_mut(), Some(saved), ptr::null_mut());
    }
    unsafe extern "C" fn saved(store: *mut glib::gobject_ffi::GObject, r: *mut gio::ffi::GAsyncResult, _: *mut c_void) {
        let mut err = ptr::null_mut();
        let f = ffi::webkit_user_content_filter_store_save_finish(store.cast(), r, &mut err);
        if f.is_null() {
            let e: glib::Error = from_glib_full(err);
            eprintln!("Werbefilter: {e}");
        } else { FILTER.with(|c| *c.borrow_mut() = f); }
    }
    // Sicher: Die Rückrufe bekommen genau die hier übergebenen Zeiger, alles läuft im Hauptfaden.
    unsafe {
        let path = system::data_dir().join("filter");
        let store = ffi::webkit_user_content_filter_store_new(path.to_string_lossy().as_ref().to_glib_none().0);
        let job = Box::into_raw(Box::new((id.clone(), rules)));
        ffi::webkit_user_content_filter_store_load(store, id.to_glib_none().0, ptr::null_mut(), Some(loaded), job.cast());
        // Der laufende Auftrag hält den Speicher am Leben.
        glib::gobject_ffi::g_object_unref(store.cast());
    }
}

pub fn apply(m: &webkit2gtk::UserContentManager) {
    FILTER.with(|c| {
        let f = *c.borrow();
        // Sicher: Der Filter bleibt bis zum Programmende bestehen.
        if !f.is_null() { unsafe { ffi::webkit_user_content_manager_add_filter(m.to_glib_none().0, f) } }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn rules() {
        let v: serde_json::Value = serde_json::from_str(&super::rules()).unwrap();
        let l = v.as_array().unwrap();
        assert_eq!(l.len(), super::DOMAINS.len());
        assert_eq!(l[0]["trigger"]["url-filter"], "^https?://([^/]+\\.)?doubleclick\\.net[:/]");
    }
}
