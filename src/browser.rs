//! Browser: WebKit mit einer Leiste und Tabs. Nur der sichtbare Tab liegt im Speicher.

use crate::{icon_button, system};
use gtk::{glib, prelude::*};
use std::{cell::{Cell, RefCell}, rc::Rc};
use webkit2gtk::{
    BackForwardListExt, CacheModel, CookieManagerExt, HardwareAccelerationPolicy, LoadEvent,
    MemoryPressureSettings, NavigationPolicyDecision, NetworkProxyMode, NetworkProxySettings, NavigationPolicyDecisionExt,
    PolicyDecisionExt, PolicyDecisionType, SettingsExt, URIRequestExt, UserContentInjectedFrames, UserContentManagerExt, UserScript, UserScriptInjectionTime, WebContext, WebContextExt, WebView,
    WebViewExt, WebViewSessionState, WebsiteDataManager, WebsiteDataManagerExt,
};

struct Tab { url: String, title: String, state: Option<glib::Bytes> }

/// Name der Seite ohne Drumherum: „https://www.srf.ch/news“ → „srf.ch“
fn host(url: &str) -> &str {
    let h = url.split_once("://").map_or(url, |u| u.1).split(['/', '?', '#']).next().unwrap_or("");
    h.strip_prefix("www.").unwrap_or(h)
}

/// Meldet, wenn ein Textfeld angetippt wird. Springt eine Seite von selbst in ein Feld, bleibt die Tastatur zu.
const FIELDS: &str = "(()=>{let t=0;const k=e=>{if(!e||!e.tagName)return'';if(e.isContentEditable||e.tagName=='TEXTAREA')return'text';\
    if(e.tagName!='INPUT'||e.readOnly||e.disabled)return'';const y=e.type||'text';return/^(text|search|url|email|tel|number|password)$/.test(y)?y:''};\
    const s=v=>webkit.messageHandlers.kiesel.postMessage(v);addEventListener('pointerdown',()=>{t=Date.now()},true);\
    addEventListener('focusin',e=>{const v=k(e.composedPath()[0]);if(v&&Date.now()-t<1500)s(v);if(!v)s('')},true);\
    addEventListener('focusout',()=>setTimeout(()=>{if(!k(document.activeElement))s('')},50),true);\
    addEventListener('click',e=>{const v=k(e.composedPath()[0]);if(v)s(v)},true)})()";

/// Bilder, die eine Seite nur aus Gewohnheit zur eigenen Grafikebene macht (`translateZ(0)`), wieder flach zeichnen:
/// Jede Ebene behält ihr ganzes Bild im Grafikspeicher, auch weit ausserhalb des Bildschirms. Hermes füllte so mit seinen Covern das iPad.
const FLAT: &str = "(()=>{let q=[];const same=t=>{try{return new DOMMatrix(t).isIdentity}catch{return false}};\
    const go=()=>{const l=q;q=[];l.map(i=>[i,getComputedStyle(i)]).filter(([,s])=>(s.transform!='none'||s.backfaceVisibility=='hidden'||s.willChange!='auto')&&(s.transform=='none'||same(s.transform)))\
    .forEach(([i])=>{i.style.transform='none';i.style.backfaceVisibility='visible';i.style.willChange='auto'})};\
    document.addEventListener('load',e=>{if(e.target.tagName=='IMG'&&q.push(e.target)==1)requestAnimationFrame(go)},true)})()";

/// Ist die Auslagerung zu drei Vierteln voll? Dann kommt das iPad bald kaum noch voran (`/proc/meminfo`).
fn full(meminfo: &str) -> bool {
    let kb = |name: &str| meminfo.lines().find_map(|l| l.strip_prefix(name)?.split_whitespace().next()?.parse::<u64>().ok()).unwrap_or(0);
    kb("SwapFree:") * 4 < kb("SwapTotal:")
}

pub struct Browser {
    pub root: gtk::Box,
    bar: gtk::Box,
    entry: gtk::Entry,
    back: gtk::Button,
    forward: gtk::Button,
    reload: gtk::Button,
    count: gtk::Button,
    progress: gtk::ProgressBar,
    stack: gtk::Stack,
    list: gtk::Box,
    holder: gtk::Box,
    ctx: WebContext,
    /// Bekommt die Art des Textfelds, leer, wenn keines mehr angesprochen ist.
    field: RefCell<Option<Box<dyn Fn(&str)>>>,
    view: RefCell<Option<WebView>>,
    /// Die Ansicht ist nur vorgewärmt, der Tab noch nicht geladen.
    warm: Cell<bool>,
    covered: Cell<bool>,
    tabs: RefCell<Vec<Tab>>,
    cur: Cell<usize>,
    /// Ein neuer Titel wird gleich gespeichert.
    titled: Cell<bool>,
}

const START: &str = "https://duckduckgo.com/";

/// Benutzt, was fast jede Seite braucht: Schrift, Rundungen, Verläufe, JavaScript.
const WARM: &str = "<!doctype html><meta name=viewport content='width=device-width'><style>body{font:18px sans-serif}div{display:flex;border-radius:9px;\
box-shadow:0 1px 4px #0003;background:linear-gradient(#fff,#eee);position:sticky;top:0}</style><div><b>Kiesel</b> <i>wärmt</i> vor</div><p id=p>\
<script>let a=[];for(let i=0;i<3e4;i++)a.push({i,t:`${i}`});p.textContent=JSON.stringify(a.filter(x=>x.i%997==0).map(x=>x.t))</script>";

/// Eingabe → Adresse: was wie eine Adresse aussieht, wird geöffnet, der Rest gesucht.
pub fn to_url(input: &str) -> String {
    let s = input.trim();
    if ["http://", "https://", "about:"].iter().any(|p| s.starts_with(p)) {
        return s.into();
    }
    let host = s.split(['/', '?', '#']).next().unwrap_or("");
    let name = host.rsplit_once(':').filter(|(_, p)| p.parse::<u16>().is_ok()).map_or(host, |(h, _)| h);
    let is_ip = name.parse::<std::net::Ipv4Addr>().is_ok();
    let dotted = name.contains('.') && !name.starts_with('.') && !name.ends_with('.')
        && name.rsplit('.').next().is_some_and(|t| t.chars().all(char::is_alphabetic));
    if !s.contains(char::is_whitespace) && (is_ip || name == "localhost") {
        return format!("http://{s}"); // Heimgeräte haben selten ein Zertifikat
    }
    if !s.contains(char::is_whitespace) && dotted {
        return format!("https://{s}");
    }
    format!("{START}?q={}", glib::Uri::escape_string(s, None, false))
}

impl Browser {
    pub fn new() -> Rc<Self> {
        let dir = system::data_dir().join("web");
        let data = WebsiteDataManager::builder()
            .base_data_directory(dir.join("data").to_string_lossy())
            .base_cache_directory(dir.join("cache").to_string_lossy())
            .build();
        let mut mem = MemoryPressureSettings::new();
        // MB je Webprozess, ohne ausgelagerten Speicher (den zählt WebKit nicht, siehe full()). Ab 180 MB räumt es auf, ab 240 MB gründlich.
        // Zu knapp ist teuer: Dann wirft es alle paar Sekunden Bilder und übersetztes JavaScript weg und beginnt von vorn.
        mem.set_memory_limit(300);
        mem.set_strict_threshold(0.8);
        mem.set_conservative_threshold(0.6);
        let ctx = WebContext::builder().website_data_manager(&data).memory_pressure_settings(&mem).build();
        ctx.set_cache_model(CacheModel::DocumentBrowser);
        ctx.set_preferred_languages(&["de-DE", "de", "en"]);
        if let Some(c) = ctx.cookie_manager() {
            c.set_persistent_storage(
                &system::data_dir().join("cookies.sqlite").to_string_lossy(),
                webkit2gtk::CookiePersistentStorage::Sqlite,
            );
        }

        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let bar = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        bar.style_context().add_class("toolbar");
        let back = icon_button("go-previous", "Zurück");
        let forward = icon_button("go-next", "Vor");
        let reload = icon_button("view-refresh", "Neu laden");
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some("Suchen oder Adresse eingeben"));
        entry.set_input_purpose(gtk::InputPurpose::Url);
        entry.set_hexpand(true);
        let count = gtk::Button::with_label("1");
        count.style_context().add_class("tabcount");
        count.set_tooltip_text(Some("Tabs"));
        let plus = icon_button("tab-new", "Neuer Tab");
        for w in [&back, &forward, &reload] { bar.pack_start(w, false, false, 0); }
        bar.pack_start(&entry, true, true, 4);
        bar.pack_start(&count, false, false, 0);
        bar.pack_start(&plus, false, false, 0);
        let progress = gtk::ProgressBar::new();
        let holder = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let list = gtk::Box::new(gtk::Orientation::Vertical, 10);
        list.style_context().add_class("page");
        let stack = gtk::Stack::new();
        stack.add_named(&holder, "view");
        stack.add_named(&crate::scroller(&list), "tabs");
        root.pack_start(&bar, false, false, 0);
        root.pack_start(&progress, false, false, 0);
        root.pack_start(&stack, true, true, 0);

        let mut tabs: Vec<Tab> = system::load("tabs").unwrap_or_default().lines()
            .filter(|l| l.starts_with("http"))
            .map(|l| { let (u, t) = l.split_once('\t').unwrap_or((l, "")); Tab { url: u.into(), title: if t.is_empty() { host(u) } else { t }.into(), state: None } }).collect();
        if tabs.is_empty() { tabs.push(Tab { url: START.into(), title: "Neuer Tab".into(), state: None }); }

        let b = Rc::new(Browser {
            root, bar, entry, back, forward, reload, count, progress, stack, list, holder, ctx, field: RefCell::new(None),
            view: RefCell::new(None), warm: Cell::new(false), covered: Cell::new(false), tabs: RefCell::new(tabs), cur: Cell::new(0), titled: Cell::new(false),
        });
        b.back.connect_clicked(glib::clone!(@weak b => move |_| b.with(|v| v.go_back())));
        b.forward.connect_clicked(glib::clone!(@weak b => move |_| b.with(|v| v.go_forward())));
        b.reload.connect_clicked(glib::clone!(@weak b => move |_| b.with(|v| if v.is_loading() { v.stop_loading() } else { v.reload() })));
        plus.connect_clicked(glib::clone!(@weak b => move |_| { b.open_tab(START); b.entry.grab_focus(); }));
        b.count.connect_clicked(glib::clone!(@weak b => move |_| {
            if b.stack.visible_child_name().as_deref() == Some("tabs") { b.stack.set_visible_child_name("view"); b.wake() }
            else { if let Some(w) = b.root.toplevel().and_then(|w| w.downcast::<gtk::Window>().ok()) { w.set_focus(None::<&gtk::Widget>); } b.show_tabs() }
        }));
        b.entry.connect_activate(glib::clone!(@weak b => move |e| {
            let url = to_url(&e.text());
            b.stack.set_visible_child_name("view");
            b.wake(); // der Tab kann eben geschlossen worden sein
            b.with(|v| { v.load_uri(&url); v.grab_focus(); });
        }));
        b.entry.set_alignment(0.5);
        b.entry.connect_focus_out_event(glib::clone!(@weak b => @default-return glib::Propagation::Proceed, move |e, _| {
            e.select_region(0, 0);
            glib::idle_add_local_once(move || b.sync());
            glib::Propagation::Proceed
        }));
        b.entry.connect_focus_in_event(glib::clone!(@weak b => @default-return glib::Propagation::Proceed, move |e, _| {
            // Zum Bearbeiten die ganze Adresse, sonst genügt der Name der Seite.
            e.set_alignment(0.0);
            let url = b.view.borrow().as_ref().filter(|_| !b.warm.get()).and_then(|v| v.uri()).unwrap_or_default();
            e.set_text(if url == START { "" } else { &url });
            // Erst nach dem Tipp selbst, sonst hebt der die Auswahl wieder auf.
            glib::idle_add_local_once(glib::clone!(@weak e => move || e.select_region(0, -1)));
            glib::Propagation::Proceed
        }));
        // Lieber die eine Seite beenden als das ganze iPad zum Stehen bringen.
        glib::timeout_add_seconds_local(3, glib::clone!(@weak b => @default-return glib::ControlFlow::Break, move || {
            if full(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default()) {
                eprintln!("Speicher fast voll, Seite beendet");
                b.with(|v| v.terminate_web_process());
            }
            glib::ControlFlow::Continue
        }));
        b.sync();
        b
    }

    fn with(&self, f: impl Fn(&WebView)) {
        let v = self.view.borrow().clone();
        if let Some(v) = v { f(&v) }
    }

    /// Beim Wechsel in den Browser.
    pub fn wake(self: &Rc<Self>) {
        if self.view.borrow().is_none() || self.warm.get() { self.show_tab(self.cur.get()); }
    }

    pub fn on_field(&self, f: impl Fn(&str) + 'static) { *self.field.borrow_mut() = Some(Box::new(f)); }

    /// Liegt etwas über der Seite? Sonst geht ihr Bild am Fenster vorbei direkt an den Fenstermanager und läge darüber (webkit/).
    pub fn covered(&self, covered: bool) {
        if self.covered.replace(covered) == covered { return; }
        self.with(|v| { mark(v, covered); v.queue_draw(); });
    }

    /// Unten Platz lassen, solange die Tastatur dort liegt.
    pub fn cover(&self, height: i32) {
        self.holder.set_margin_bottom(height);
        if height > 0 {
            // Nach dem neuen Umbruch das Feld ins Bild holen, falls es verdeckt war.
            glib::timeout_add_local_once(std::time::Duration::from_millis(120), glib::clone!(@weak self.holder as h => move || {
                let Some(v) = h.children().first().and_then(|c| c.clone().downcast::<WebView>().ok()) else { return };
                v.evaluate_javascript("(()=>{const e=document.activeElement;if(!e||!e.getBoundingClientRect)return;const r=e.getBoundingClientRect();if(r.bottom>innerHeight-12||r.top<0)e.scrollIntoView({block:'center'})})()",
                    None, None, None::<&gtk::gio::Cancellable>, |_| {});
            }));
        }
    }

    /// Text oder Taste an die Seite geben, wenn sie die Eingabe hat.
    pub fn input(&self, i: &crate::keys::Input) {
        use crate::keys::Input::*;
        self.with(|v| match i {
            Text(t) => { if let Some(c) = v.input_method_context() { c.emit_by_name::<()>("committed", &[t]); } }
            Back => press(v, gtk::gdk::keys::constants::BackSpace, 22),
            Enter => press(v, gtk::gdk::keys::constants::Return, 36),
        });
    }

    /// Alle Seiten über diesen Zugang laden, ausser die genannten Adressen; ohne Angabe wieder direkt.
    pub fn route(&self, proxy: Option<(&str, Vec<String>)>) {
        let Some(m) = self.ctx.website_data_manager() else { return };
        match proxy {
            Some((p, direct)) => {
                let direct: Vec<&str> = direct.iter().map(String::as_str).collect();
                m.set_network_proxy_settings(NetworkProxyMode::Custom, Some(&mut NetworkProxySettings::new(Some(p), &direct)));
            }
            None => m.set_network_proxy_settings(NetworkProxyMode::Default, None),
        }
    }

    /// WebKit im Hintergrund starten und eine kleine Seite malen lassen, damit das Öffnen später sofort geht.
    pub fn warm(self: &Rc<Self>) {
        if self.view.borrow().is_some() { return; }
        let v = self.make_view();
        self.holder.pack_start(&v, true, true, 0);
        v.show();
        self.warm.set(true);
        v.load_html(WARM, None);
        *self.view.borrow_mut() = Some(v);
    }

    /// Speicher freigeben (z. B. während ein Film läuft).
    pub fn sleep(&self) {
        self.stash();
        self.stack.set_visible_child_name("view");
    }

    fn stash(&self) {
        let Some(v) = self.view.borrow_mut().take() else { return };
        if self.warm.replace(false) {
            self.holder.remove(&v);
            v.terminate_web_process();
            unsafe { v.destroy() };
            return;
        }
        if let Some(t) = self.tabs.borrow_mut().get_mut(self.cur.get()) {
            t.state = v.session_state().and_then(|s| s.serialize());
        }
        self.holder.remove(&v);
        // Von selbst endet der Webprozess erst nach Sekunden, so lange fehlt dem Film der Speicher am Stück.
        v.terminate_web_process();
        unsafe { v.destroy() };
    }

    pub fn open_tab(self: &Rc<Self>, url: &str) {
        self.stash();
        self.tabs.borrow_mut().push(Tab { url: url.into(), title: "Neuer Tab".into(), state: None });
        self.show_tab(self.tabs.borrow().len() - 1);
        self.save();
    }

    fn close_tab(self: &Rc<Self>, i: usize) {
        let cur = self.cur.get();
        if i == cur { self.stash(); }
        self.tabs.borrow_mut().remove(i);
        if self.tabs.borrow().is_empty() {
            self.cur.set(0);
            self.open_tab(START);
            return;
        }
        let last = self.tabs.borrow().len() - 1;
        self.cur.set(if i < cur { cur - 1 } else { cur.min(last) });
        self.save();
        self.sync();
        self.show_tabs();
    }

    fn save(&self) {
        let urls: Vec<String> = self.tabs.borrow().iter().map(|t| format!("{}\t{}", t.url, t.title.replace(['\t', '\n'], " "))).collect();
        system::save("tabs", &urls.join("\n"));
        self.count.set_label(&urls.len().to_string());
    }

    fn show_tab(self: &Rc<Self>, i: usize) {
        let warm = self.warm.replace(false);
        if i != self.cur.get() && !warm { self.stash(); }
        self.cur.set(i);
        self.stack.set_visible_child_name("view");
        if warm || self.view.borrow().is_none() {
            let v = self.view.borrow().clone().unwrap_or_else(|| {
                let v = self.make_view();
                self.holder.pack_start(&v, true, true, 0);
                v.show();
                v
            });
            *self.view.borrow_mut() = Some(v.clone());
            let (url, state) = { let t = self.tabs.borrow(); (t[i].url.clone(), t[i].state.clone()) };
            let item = state.and_then(|s| {
                v.restore_session_state(&WebViewSessionState::new(&s));
                v.back_forward_list().and_then(|l| l.current_item())
            });
            match item {
                Some(item) => v.go_to_back_forward_list_item(&item),
                None => v.load_uri(&url),
            }
        }
        self.sync();
    }

    fn make_view(self: &Rc<Self>) -> WebView {
        let v = WebView::with_context(&self.ctx);
        mark(&v, self.covered.get());
        if let Some(s) = WebViewExt::settings(&v) {
            // Ohne Grafikchip malt WebKit bei jedem Schritt die ganze Seite neu (4 statt 40 Bilder je Sekunde). KIESEL_GPU=0 schaltet ihn ab.
            let gpu = !std::env::var("KIESEL_GPU").is_ok_and(|g| g == "0");
            s.set_hardware_acceleration_policy(if gpu { HardwareAccelerationPolicy::Always } else { HardwareAccelerationPolicy::Never });
            s.set_enable_back_forward_navigation_gestures(true);
            s.set_enable_smooth_scrolling(true);
            s.set_enable_webgl(false); // rechnet hier grossteils der Prozessor, dafür ist er zu langsam
        }
        if let Some(m) = v.user_content_manager() {
            crate::block::apply(&m);
            for js in [FIELDS, FLAT] {
                m.add_script(&UserScript::new(js, UserContentInjectedFrames::AllFrames, UserScriptInjectionTime::Start, &[], &[]));
            }
            m.connect_script_message_received(Some("kiesel"), glib::clone!(@weak self as b => move |_, r| {
                let kind = r.js_value().map(|v| v.to_string()).unwrap_or_default();
                if let Some(f) = b.field.borrow().as_ref() { f(&kind) };
            }));
            m.register_script_message_handler("kiesel");
        }
        v.connect_load_changed(glib::clone!(@weak self as b => move |v, ev| {
            if b.warm.get() { return; }
            if ev == LoadEvent::Started { if let Some(f) = b.field.borrow().as_ref() { f("") } }
            if ev == LoadEvent::Committed {
                if let Some(u) = v.uri() {
                    if let Some(t) = b.tabs.borrow_mut().get_mut(b.cur.get()) { t.url = u.to_string(); }
                    b.save();
                }
            }
            b.sync();
        }));
        v.connect_title_notify(glib::clone!(@weak self as b => move |v| {
            let Some(title) = v.title().filter(|t| !t.is_empty() && !b.warm.get()) else { return };
            if let Some(t) = b.tabs.borrow_mut().get_mut(b.cur.get()) { t.title = title.to_string(); };
            // Manche Seiten lassen den Titel blinken: höchstens alle fünf Sekunden auf die Platte.
            if !b.titled.replace(true) { glib::timeout_add_local_once(std::time::Duration::from_secs(5), move || { b.titled.set(false); b.save(); }); }
        }));
        v.connect_uri_notify(glib::clone!(@weak self as b => move |_| b.sync()));
        v.connect_estimated_load_progress_notify(glib::clone!(@weak self as b => move |v| b.progress.set_fraction(v.estimated_load_progress())));
        // Links für ein neues Fenster werden ein neuer Tab.
        // shortcut: ohne window.opener, Anmeldungen per Popup brauchen zwei lebende Ansichten.
        v.connect_decide_policy(glib::clone!(@weak self as b => @default-return false, move |_, d, kind| {
            if kind != PolicyDecisionType::NewWindowAction { return false; }
            let uri = d.downcast_ref::<NavigationPolicyDecision>()
                .and_then(|d| d.navigation_action()).and_then(|a| a.request()).and_then(|r| r.uri());
            d.ignore();
            if let Some(u) = uri { glib::idle_add_local_once(move || b.open_tab(&u)); }
            true
        }));
        v.connect_enter_fullscreen(glib::clone!(@weak self as b => @default-return false, move |_| { b.bar.hide(); b.progress.hide(); false }));
        v.connect_leave_fullscreen(glib::clone!(@weak self as b => @default-return false, move |_| { b.bar.show(); b.sync(); false }));
        // Zu grosse Seiten beendet das System: sagen statt weisse Fläche zeigen.
        v.connect_web_process_terminated(glib::clone!(@weak self as b => move |v, _| {
            if b.view.borrow().as_ref() != Some(v) { return; } // selbst beendet, siehe stash()
            let url = v.uri().unwrap_or_default();
            v.load_alternate_html(
                "<meta name=viewport content='width=device-width'><body style='font:20px sans-serif;text-align:center;padding:20vh 10vw;color:#444'>\
                 <h2>Diese Seite war zu gross</h2><p>Dem iPad ging der Speicher aus. Tippe oben auf „Neu laden“, um es noch einmal zu versuchen.",
                &url, None);
        }));
        v
    }

    fn sync(&self) {
        let v = self.view.borrow().clone().filter(|_| !self.warm.get());
        let loading = v.as_ref().is_some_and(|v| v.is_loading());
        self.back.set_sensitive(v.as_ref().is_some_and(|v| v.can_go_back()));
        self.forward.set_sensitive(v.as_ref().is_some_and(|v| v.can_go_forward()));
        crate::set_icon(&self.reload, if loading { "process-stop" } else { "view-refresh" });
        self.progress.set_opacity(if loading { 1.0 } else { 0.0 });
        self.count.set_label(&self.tabs.borrow().len().to_string());
        if !self.entry.has_focus() {
            let u = v.and_then(|v| v.uri()).unwrap_or_default();
            self.entry.set_alignment(0.5);
            self.entry.set_text(if u == START { "" } else { host(&u) });
        }
    }

    fn show_tabs(self: &Rc<Self>) {
        self.list.foreach(|w| self.list.remove(w));
        for (i, t) in self.tabs.borrow().iter().enumerate() {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            let open = gtk::Button::new();
            let lines = gtk::Box::new(gtk::Orientation::Vertical, 1);
            lines.set_valign(gtk::Align::Center);
            for (text, class) in [(t.title.as_str(), "heading"), (host(&t.url), "tabhost")] {
                let l = gtk::Label::new(Some(text));
                l.set_ellipsize(gtk::pango::EllipsizeMode::End);
                l.set_xalign(0.0);
                l.style_context().add_class(class);
                lines.pack_start(&l, false, false, 0);
            }
            open.add(&lines);
            open.style_context().add_class("row");
            if i == self.cur.get() { open.style_context().add_class("current"); }
            open.connect_clicked(glib::clone!(@weak self as b => move |_| b.show_tab(i)));
            let close = icon_button("window-close", "Tab schliessen");
            // Erst nach dem Klick umbauen: die Zeile verschwindet dabei selbst.
            close.connect_clicked(glib::clone!(@weak self as b => move |_| { glib::idle_add_local_once(move || b.close_tab(i)); }));
            row.pack_start(&open, true, true, 0);
            row.pack_start(&close, false, false, 0);
            self.list.pack_start(&row, false, false, 0);
        }
        let new = gtk::Button::with_label("+  Neuer Tab");
        new.style_context().add_class("row");
        new.connect_clicked(glib::clone!(@weak self as b => move |_| { glib::idle_add_local_once(move || { b.open_tab(START); b.entry.grab_focus(); }); }));
        self.list.pack_start(&new, false, false, 0);
        self.list.show_all();
        self.stack.set_visible_child_name("tabs");
        self.count.set_label(&self.tabs.borrow().len().to_string());
    }
}

fn mark(v: &WebView, covered: bool) {
    // Sicher: Der Schlüssel gehört nur uns und trägt immer denselben Typ. WebKit fragt nur, ob es ihn gibt.
    unsafe { if covered { v.set_data("kiesel-covered", true) } else { v.steal_data::<bool>("kiesel-covered"); } }
}

/// Tastendruck samt Loslassen wie von einer echten Tastatur.
fn press(v: &WebView, key: gtk::gdk::keys::Key, code: u16) {
    use glib::translate::*;
    use gtk::gdk::ffi::*;
    let Some(w) = v.window() else { return };
    let Some(d) = gtk::gdk::Display::default().and_then(|d| d.default_seat()).and_then(|s| s.keyboard()) else { return };
    for kind in [GDK_KEY_PRESS, GDK_KEY_RELEASE] {
        // Sicher: GDK legt das Ereignis an und gibt es wieder frei, das Fenster bekommt eine eigene Referenz.
        unsafe {
            let e = gdk_event_new(kind);
            let k = e.cast::<GdkEventKey>();
            (*k).window = w.to_glib_full();
            (*k).send_event = 1;
            (*k).time = GDK_CURRENT_TIME as u32;
            (*k).keyval = *key;
            (*k).hardware_keycode = code;
            gdk_event_set_device(e, d.to_glib_none().0);
            gtk::ffi::gtk_widget_event(v.upcast_ref::<gtk::Widget>().to_glib_none().0, e);
            gdk_event_free(e);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{full, host, to_url};
    #[test]
    fn swap() {
        assert!(!full("MemTotal: 469000 kB\nSwapTotal:       393212 kB\nSwapFree:        99000 kB\n"));
        assert!(full("SwapTotal:       393212 kB\nSwapFree:           96 kB\n"));
        assert!(!full("SwapTotal:       0 kB\nSwapFree:       0 kB\n")); // ohne Auslagerung
    }
    #[test]
    fn hosts() {
        assert_eq!([host("https://www.srf.ch/news?x"), host("http://192.168.1.10:8123/a"), host("about:blank")], ["srf.ch", "192.168.1.10:8123", "about:blank"]);
    }
    #[test]
    fn address_or_search() {
        assert_eq!(to_url(" srf.ch/news "), "https://srf.ch/news");
        assert_eq!(to_url("https://a.b/c d"), "https://a.b/c d");
        assert_eq!(to_url("192.168.1.10:8123"), "http://192.168.1.10:8123");
        assert_eq!(to_url("nas.example.com:32400/web"), "https://nas.example.com:32400/web");
        assert_eq!(to_url("wetter uster"), "https://duckduckgo.com/?q=wetter%20uster");
        assert_eq!(to_url("was kostet 3.50"), "https://duckduckgo.com/?q=was%20kostet%203.50");
        assert_eq!(to_url("3.50"), "https://duckduckgo.com/?q=3.50");
        assert_eq!(to_url("a&b=c"), "https://duckduckgo.com/?q=a%26b%3Dc");
        assert_eq!(to_url("javascript:alert(1)"), "https://duckduckgo.com/?q=javascript%3Aalert%281%29");
    }
}
