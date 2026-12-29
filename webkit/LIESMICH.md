# WebKit für den Cortex-A9

Alpines Paket `webkit2gtk-4.1` ist ohne NEON gebaut (Rücksicht auf ältere ARM-Geräte) und malt Bildpunkt für Bildpunkt.
Dieser Bau nutzt NEON und ändert, was auf einem Tablet ohne Maus und mit langsamem Prozessor stört (`kiesel-webkit.patch`):

- Grafikbeschleunigung auch ohne WebGL
- Schatten von Rechtecken über Skias zwischengespeicherte Unschärfe statt neu je Kachel
- Scrollen wartet nicht auf neue Kacheln (8 ms je Bild, höchstens 1 s Rückstand). Ein neuer Seitenstand erscheint in einem Schritt, sobald
  alles Sichtbare gemalt ist; bis dahin rollt der alte weiter (höchstens 1 s)
- der Hauptfaden hält beim Aufzeichnen der Seite keine Sperren mehr, auf die Finger und Bildaufbau warten
- grosse Bilder werden beim ersten Erscheinen im Hintergrund entpackt, eins nach dem anderen und erst, wenn sie ganz geladen sind;
  JPEG gleich auf 1/2, 1/4 oder 1/8, nie kleiner als angezeigt. Entpacktes bleibt 4 statt 1 s liegen
- Bilder mit wirkungsloser Drehung (`translateZ(0)`) bekommen keine eigene Ebene
- fertige Kacheln einen Bildschirm länger behalten, höchstens 8 wartende Malaufträge
- ein Finger ist keine Maus: kein `:hover` beim Wischen, keine künstlichen Mausbewegungen, Zeigerereignisse melden `touch` statt `mouse`,
  und nach dem Loslassen kommt `pointerup` (fehlte in WebKitGTK)
- Schwung wie unter iOS: Tempo aus den letzten 70 ms vor dem Loslassen (statt Mittel über 150 ms), Bremsrate 0,998 je ms (vorher doppelt so stark),
  Ausrollen bis 15 px/s, Berühren hält sofort an, ohne dabei etwas anzutippen, Gummiband oben und unten (Feder ohne Nachschwingen, 0,45 s)
- fertige Bilder gehen direkt an den Fenstermanager (eigene Wayland-Fläche über dem Fenster), GTK malt sie nicht noch einmal ab.
  Liegt etwas über der Seite, meldet Kiesel das (`kiesel-covered`) und GTK malt wieder. Abschalten: `KIESEL_DIREKT=0`
- WebKits eigener Fehler: Wischen, während eine abgestürzte Seite neu startet, beendete das ganze Programm

Einfache Seite (29.12.2026): 60 Bilder je Sekunde bei 17 ms, vorher 37 bis 40. Das braucht auch `ipad/zram/kiesel-zeile.ko`, sonst sind es höchstens 48.
Gemessen in einer Bibliothek mit vielen Covern (29.12.2026): 37 statt 1 bis 5 Bilder je Sekunde, Schatten höchstens 6 von 255 Stufen anders.
Würfe über 300 neue Cover (600 × 900, 30.12.2026): 58 statt 8 bis 15 Bilder je Sekunde, längster Stillstand meist unter 150 ms, vereinzelt bis 560 ms (vorher 850 bis 1236 ms).
Wurf mit 300 → 2600 px/s: rollt 1103 statt 396 px weiter (iOS-Formel: 1300).

## Bauen

Alpine 3.24 (x86_64, `ipad/alpine.sh`), 11 GB RAM für 8 Aufgaben, gut zwei Stunden auf einem Ryzen 7 5800X.

1. `pakete.sh`, dann `webkitgtk-2.48.7.tar.xz` (sha512 im APKBUILD) nach `/build/wk` entpacken und Alpines Korrekturen aus
   `aports/community/webkit2gtk-4.1` (Zweig 3.24-stable) anwenden, danach `kiesel-webkit.patch`.
   In `Source/WebKit/UIProcess/gtk` fehlen dann noch zwei erzeugte Dateien, aus `linux-dmabuf-v1.xml` (Paket `wayland-protocols`):
   `wayland-scanner client-header … kiesel-linux-dmabuf-client.h` und `wayland-scanner private-code … kiesel-linux-dmabuf-code.h`
2. `arm.cmake` nach `/build/wk`, `einrichten.sh`, dann in `/build/wk/bau`: `ninja -j8 WebKit WebKitWebProcess WebKitNetworkProcess`
3. Beide Bibliotheken aus `lib/` mit `llvm-strip --strip-unneeded` verkleinern, `ipad/rund.py` auf `libwebkit2gtk` anwenden
   und als `libwebkit2gtk-4.1.so.0` und `libjavascriptcoregtk-4.1.so.0` nach `ipad/webkit/` legen. `install.sh` nimmt sie mit.

**Kein `apk upgrade` von ICU, GStreamer oder WebKit ohne neuen Bau.** Passt die Bibliothek nicht mehr, nimmt `autostart` die von Alpine.
Sicherheitskorrekturen von WebKit kommen nur mit einem neuen Bau aufs iPad.
