# Hardware-Decoder des iPad mini 1 (VXD390)

Stand 29.12.2026: Schritt 1 erledigt, der Baustein antwortet unter Linux. Schritt 2 erledigt: `vxd.rs` startet Apples Firmware unter Linux, sie holt die Startnachricht ab. Schritt 3 bis 5 erledigt: Filme kommen Byte für Byte gleich wie aus ffmpeg heraus, und Kiesel spielt H.264 bis 1080p über den Baustein.

## Belegt
- Gerätebaum: `arm-io/vxd` bei 0x38100000 (1 MB), Unterbrechung 0x32, `h264-playback-level` 0x29 = 4.1, kein DART davor.
- Kennung am iPad gelesen: 0x630 = 03039bc7 (Gruppe 3, Kern 3), 0x640 = 00030007 (Revision 3.0.7).
- Einschalten: erst HPERF-NRT 0x3f10102c (Elternschalter laut Taktbaum), dann VDEC 0x3f101030. Nur VDEC allein: Der Schalter meldet „an“, gelesen wird aber der Bus-Restwert 0015006b. Rezept `(v & ~0x10f) | 0xf`, dann warten bis Bits 7:4 = 15.
- Apples Treiber `AppleVXD390` liegt in `kernelcache.12H321.macho` ab 0x5ca000 (Ladeadresse 0x80612000), 87 KB Code.
- Die Firmware steckt darin: Code 0x80628830 (0x546c Byte), Daten 0x8062dc9c (0x1898 Byte), Beschreibung bei 0x806329c0.
- Registeradressen passen zu Intels `psb_video` (MIT, github.com/intel/psb_video): Kern 0x600, MTX 0x000, DMA 0x500, Bildbefehle 0x1000.
- Startnachricht an die Firmware: 0x14 Byte, Kennung 0x80 = Intels `VA_MSGID_INIT`. Nachrichtenbereich um 0x2fdc–0x2ffc.

- Speicher: Der Grafiktreiber gibt einen Bildschirmpuffer von 3 bis 6 MB am Stück heraus, die echte Adresse steht in debugfs (`dri/0/framebuffer`). Damit läuft der Treiber als normales Rust-Programm: **kein neuer Kernel, kein Neustart** (anders als zuerst geplant).
- Speicherabbildung: ein Verzeichnis (Register 0x694) mit Tabellen, 4-KB-Seiten, Eintrag = Adresse | 1. Am iPad bestätigt: Die Firmware kam über diese Abbildung Wort für Wort richtig an.
- Registerzugriff ohne Bytetausch: Apples Schalter dafür steht auf 1 (Tausch nur bei 2), die Kennung liest sich so richtig.
- Startnachricht vollständig: `8014`, Adresse Arbeitsbereich 1 (1 MB), Adresse Arbeitsbereich 2 (256 KB), Halbworte 0x100 und 0x40 = Grössen in Seiten, ein Wort frei.
- Start am iPad: 0x2fe0 = a5a5a5a5 (Lebenszeichen), 0x2fd4 = 4ab313b2 (dieselbe Zahl steht in Apples Firmware-Beschreibung), Ringpuffer hin 0x2470 mit 255 Worten, zurück 0x2400 mit 28 Worten. Auf die Startnachricht antwortet die Firmware nicht mit einer Nachricht, sie rückt nur den Lesestand vor. Kein Speicherfehler (0x68c = 0). 0x608 zeigt danach 0x20, noch nicht gedeutet.
- 0x348 nach der Übertragung: nur Bit 0 prüfen, gelesen wird 0x201.
- Ringpuffer: 0x2ff0 (hin) und 0x2fe4 (zurück), obere 16 Bit = Lage ab 0x2000, untere = Worte. Hin: Schreibstand 0x2ffc, Lesestand 0x2ff4, Anstoss 0x80 = 1. Zurück: geschrieben bis 0x2fec, gelesen bis 0x2fe8 (setzt der Treiber), danach 0x60c = 0x4000.

## Filme dekodieren (Schritt 3 bis 5, 29.12.2026 am iPad)
| Testfilm | prüft | Bilder | im Mittel | Vergleich mit ffmpeg |
|---|---|---|---|---|
| `p` | P-Bilder, Baseline | 48 | 0,56 ms | gleich |
| `p_refs` | 5 Referenzen, CAVLC, gewichtete P-Bilder | 48 | 0,59 ms | gleich |
| `b_raum` | B-Bilder, räumliche Vorhersage | 48 | 0,62 ms | gleich |
| `b_zeit` | B-Bilder, zeitliche Vorhersage, B als Referenz | 48 | 0,65 ms | gleich |
| `b_cavlc` | B-Bilder mit CAVLC, implizite Gewichte | 48 | 0,69 ms | gleich |
| `film` | High wie bei üblichen Filmen, Open GOP | 72 | 0,68 ms | gleich |
| `krumm` | 322x182, High, zeitlich | 40 | 0,63 ms | gleich |
| 1920x1080, 18 Mbit/s, High 4.1 | dasselbe wie `film` in gross | 72 | **15,4 ms** (längstes 67 ms) | gleich |
| `slices` | vier Slices, Matrizen der Norm | 30 | 3,0 ms | gleich |
| `pseudo` | zwei Slices, als Halbbild-Film angemeldet, aber ganze Bilder | 30 | 1,5 ms | gleich |
| 1920x1080, 40 Mbit/s, acht Slices | | 48 | 21 ms | gleich |

Alle ausser den beiden grossen sind 322x256 oder kleiner und liegen in `bild/`. Sie stammen aus ffmpeg (Testbild mit Drehung, Rauschen, Aufblende). „Gleich“ heisst jedes Byte jedes Bildes.
Kaputte Filme: Bei CAVLC meldet die Firmware den Fehler (ffmpeg auch), bei CABAC bleibt er bei beiden unbemerkt. Danach läuft der nächste Film normal.

## In Kiesel mit echten Filmen (29.12.2026)
- 19 zufällig gewählte 1080p-Filme aus Plex, je bis zu 48 Bilder: jedes Bild gleich wie aus dem Prozessor-Decoder (avdec_h264).
- 1080p: 35 bis 55 % Last, 0 ausgelassene Bilder; 720p: 26 % (vorher rund 80 %). Fünf Minuten Dauerlauf ohne Speicherzuwachs. Start nach 2,5 bis 6 s.
- Szenen mit 25 Mbit/s liefen erst nach zwei Änderungen ohne Halt: 48 MB Vorrat (Start ab 4 MB) und ChaCha20 vor AES bei der Verschlüsselung (Leitung 34 statt 29 Mbit/s bei 31 statt 48 % Last).
- AVI kennt keine Anzeigezeiten: `src/decoder.rs` gibt dem n-ten gezeigten Bild den n-ten Zeitpunkt.

## Einzelheiten
- **Abholen:** Der Speicher ist ungepuffert eingeblendet. Wort für Wort dauerte ein 1080p-Bild rund 140 ms, mit 64 Byte je Zugriff (NEON) 13 ms.
- **Verkleinern:** Der Baustein gibt beim Dekodieren gleich ein zweites, kleineres Bild aus (Register 0x1028, 0x1050, 0x1060, 0x103c und dieselben Schalter im letzten Wort des Listenkopfs). 1080p auf 1024x576: 18,7 ms, Abholen 3,9 ms, gegenüber ffmpegs Verkleinerung 46,8 dB. Hinter der Helligkeit braucht es 16 Zeilen Luft.
- Breiten, die kein Vielfaches von 16 sind (1916): Die verkleinerte Ausgabe enthält rechts auch den unsichtbaren Rest des letzten Makroblocks, in Stücken zu 16 Pixeln. Die Zeile braucht dafür Platz, sonst steht er links in der nächsten (30.12.2026).
- 1080p: je Referenzbild genau 4 MB (NV12 + Bewegungsdaten), dazu eins für das entstehende und 5 MB Arbeitsspeicher. Vier Referenzen brauchen 25 MB, frei sind 35 bis 45 MB. Fertige Bilder warten im normalen RAM. Der Film mit zehn Referenzen in 1920x816 lief.
- Mehrere Slices: je Slice eine Liste und eine Nachricht, melden darf sich die Firmware erst nach der letzten (0x4004 statt 0x2000).
- Matrizen erwartet der Baustein zeilenweise, im Strom stehen sie im Zickzack.
- Bildspeicher liegen alle 8 MB im Adressraum des Bausteins, eine Seitentabelle je 4 MB.
- Für P und B zusätzlich in der Liste: 0xb3c Liste 0, 0x1100 Adressen der Referenzen, 0x1200/0x1300 Gewichte. Nur B: 0xa50 zeitliche Lagen, 0xaf4 Bild für die Bewegungsübernahme, Umkehrung von Liste 0, Liste 1. Reihenfolge und Bits siehe `commands()`.
- Ein Referenzbild behält seine Nummer, solange es Referenz ist. Vorsichtsregel, weil die Bewegungsdaten vermutlich auf diese Nummern verweisen.
- Implizite Gewichte (B) rechnet der Baustein selbst, geschickt werden Nullen.
- `h264.rs` führt Buch über Referenzen und Anzeigereihenfolge.
- Nachricht wie Intels neuere Fassung `FW_DEVA_DECODE` (20 Byte): `8114` und laufende Nummer, Schalter und Listenlänge in Worten, Adresse der Liste, **echte** Adresse des Seitenverzeichnisses, Betriebsart. Schalter 0x4015: erste Slice 1, letzte Slice 4, Seitentabelle neu 0x10, melden 0x4000 (Deutung aus Apples Code).
- Antwort: `c00c` und laufende Nummer, letzter Makroblock, Status. Bei kaputten Daten `c010` mit einem vierten Wort (gesehen: 20000008).
- Liste (Reihenfolge wie Apples Funktion 80624038): Kopf 8 Worte, VLC-Tabelle per DMA, ihre 22 Register ab 0x8ec, Bitstrom, Register 0x80c, 0xa00, 0xa18, dann Blöcke 0x810, 0xad8, 0x700 (Matrizen), 0x1000 (Grösse, Betriebsart, Adressen), 0x1400, 0x103c, Ende 60000000. Zahlen siehe `commands()` in `vxd.rs`.
- Apple stellt auch bei Baseline immer High ein und schickt flache Matrizen (0x10).
- Bild kommt als NV12, Zeilenlänge Vielfaches von 64. Referenzspeicher 512 KB fest.
- Die VLC-Tabelle in Apples Treiber ist gleich mit Intels Tabelle, deshalb steht Intels Fassung (MIT) in `vlc.in`.
- Kann nicht: Halbbilder (PAFF, MBAFF), 10 bit, 4:2:2. `h264.rs` lehnt das mit einer Meldung ab.
- Geschrieben, aber am iPad ungeprüft (x264 erzeugt das nicht): Langzeit-Referenzen, ausdrückliche Gewichte in B-Bildern, Anzeigereihenfolge Art 1.

## Benutzen
- `python firmware.py kernelcache.12H321.macho vxd390.fw` holt die Firmware aus dem eigenen Kernel.
- `bau.sh` prüft und baut `vxd` (Alpine-Umgebung wie bei `ipad/build.sh`). Auf dem iPad liegt beides in `/root/vxd`.
- Die Firmware gehört nach `/lib/firmware/vxd390.fw`.
- `vxd speicher`: nur Speicher, fasst den Baustein nicht an.
- `vxd film film.h264 film.yuv [1024x768]`: Film dekodieren, auf Wunsch verkleinert (`/dev/stdout` geht mit `| cat`). Vergleich: `ffmpeg -i film.h264 -fps_mode passthrough -pix_fmt yuv420p -f rawvideo soll.yuv`, dann `cmp`.
- `driver.rs` (Baustein) und `h264.rs` (Köpfe, Referenzen, Reihenfolge) benutzt auch Kiesel; `src/decoder.rs` macht daraus den GStreamer-Decoder `vxddec`.

## Wichtige Funktionen im Apple-Treiber
| Adresse | Aufgabe |
|---|---|
| 806165a4 | Einschalten: Unterbrechungen, Speicherabbildung, ruft 80616ddc |
| 80616ddc | Steuerprozessor starten, Startnachricht |
| 80616f00 | Firmware per DMA laden |
| 80616b98 | Schreiben in den Speicher des Steuerprozessors |
| 80624038 | H.264: Befehlsliste für eine Slice bauen |
| 80613e0c | Bild als Nachricht(en) abschicken |
| 80616760 | Antwort der Firmware abholen |

## Offen
- Stirbt Kiesel mitten in einem Bild, kann der Baustein noch bis zu 20 ms in schon freigegebenen Speicher schreiben. Nie beobachtet.

## Weg
1. Kennung lesen (erledigt, `kennung.py`). 2. `vxd.rs`: Strom, Speicherabbildung, Firmware laden, Antwort auf die Startnachricht (erledigt).
3. Ein einzelnes I-Bild dekodieren und mit ffmpeg vergleichen (erledigt). 4. P- und B-Bilder (erledigt, `vxd film`). 5. Anbindung an Kiesel (erledigt).

Die Firmware gehört Apple: beim Bau aus dem eigenen IPSW holen (wie Cascadia bei `sgx543.fw`), nicht weitergeben.
`dis.py kext.bin dis.pkl` und `show.py ADRESSE` zerlegen den Treiber (braucht capstone).
