# WebKit für den Cortex-A9

Alpines Paket `webkit2gtk-4.1` ist ohne NEON gebaut (Rücksicht auf ältere ARM-Geräte) und malt Bildpunkt für Bildpunkt.
Dieser Bau nutzt NEON und ändert, was auf einem Tablet ohne Maus und mit langsamem Prozessor stört (`kiesel-webkit.patch`):

- Grafikbeschleunigung auch ohne WebGL
- Schatten von Rechtecken über Skias zwischengespeicherte Unschärfe statt neu je Kachel
- Scrollen wartet nicht auf neue Kacheln (8 ms je Bild, höchstens 300 ms Rückstand), sichtbare wechseln immer gemeinsam
- fertige Kacheln einen Bildschirm länger behalten, höchstens 8 wartende Malaufträge
- ein Finger ist keine Maus: kein `:hover` beim Wischen, keine künstlichen Mausbewegungen
- Schwung wie unter iOS: Tempo aus den letzten 70 ms vor dem Loslassen (statt Mittel über 150 ms), Bremsrate 0,998 je ms (vorher doppelt so stark),
  Ausrollen bis 15 px/s, Berühren hält sofort an, ohne dabei etwas anzutippen, Gummiband oben und unten (Feder ohne Nachschwingen, 0,45 s)

Gemessen in einer Bibliothek mit vielen Covern (29.12.2026): 37 statt 1 bis 5 Bilder je Sekunde, Schatten höchstens 6 von 255 Stufen anders.
Wurf mit 300 → 2600 px/s: rollt 1103 statt 396 px weiter (iOS-Formel: 1300).

## Bauen

Alpine 3.24 (x86_64, `ipad/alpine.sh`), 11 GB RAM für 8 Aufgaben, gut zwei Stunden auf einem Ryzen 7 5800X.

1. `pakete.sh`, dann `webkitgtk-2.48.7.tar.xz` (sha512 im APKBUILD) nach `/build/wk` entpacken und Alpines Korrekturen aus
   `aports/community/webkit2gtk-4.1` (Zweig 3.24-stable) anwenden, danach `kiesel-webkit.patch`.
2. `arm.cmake` nach `/build/wk`, `einrichten.sh`, dann in `/build/wk/bau`: `ninja -j8 WebKit WebKitWebProcess WebKitNetworkProcess`
3. Beide Bibliotheken aus `lib/` mit `llvm-strip --strip-unneeded` verkleinern, `ipad/rund.py` auf `libwebkit2gtk` anwenden
   und als `libwebkit2gtk-4.1.so.0` und `libjavascriptcoregtk-4.1.so.0` nach `ipad/webkit/` legen. `install.sh` nimmt sie mit.

**Kein `apk upgrade` von ICU, GStreamer oder WebKit ohne neuen Bau.** Passt die Bibliothek nicht mehr, nimmt `autostart` die von Alpine.
Sicherheitskorrekturen von WebKit kommen nur mit einem neuen Bau aufs iPad.
