# Kiesel

Schlanke Oberfläche in Rust für das iPad mini 1 (WLAN, A1432): Browser, Plex, sonst fast nichts.
Kernel, Treiber und Knöpfe kommen von [Project Cascadia](https://github.com/rzxvx/Project-Cascadia)
(Linux 6.12, Alpine), die Webseiten zeichnet WebKitGTK.

## Bedienung

- **Home** kurz: Startbildschirm. Lang: Drehsperre. Dreimal schnell: hängendes Programm beenden.
- **Lautstärke, Seitenschalter, Standby** erledigt Cascadia. **Home + Standby** halten: zurück zu iOS.
- **Vom oberen Rand ziehen**: Helligkeit, WLAN, Tailscale, Drehsperre, Ausschalten.
- **Tailscale**: antippen, QR-Code mit dem Handy scannen und dort anmelden. Danach verbindet sich das iPad von selbst wieder. Browser und Plex benutzen den Tunnel, von aussen kommt niemand aufs iPad.
- **Tastatur**: erscheint bei Textfeldern. Taste halten zeigt Varianten, zweimal Umschalt stellt fest, zweimal Leertaste setzt einen Punkt. Cascadias eigene Tastatur, die beim Hochwischen vom unteren Rand kam, ist abgeschaltet (`chmod a-x /usr/local/bin/kbd-toggle`); `install.sh zurueck` schaltet sie wieder ein.
- **Zurück in Plex**: vom linken Rand wischen oder Pfeil oben links. Rechts am Rand lange Listen nach Buchstaben durchgehen.
- **Werbefilter**: rund 100 Werbe- und Zählserver sind im Browser gesperrt (`src/block.rs`), das spart Ladezeit.
- **Plex**: Code auf plex.tv/link eingeben. Kiesel spielt immer die Originaldatei, der Server rechnet nie um.

## Starten (fest installiert, ohne Kabel)

1. iPad einschalten, iOS startet. App **Cascadia** öffnen und den Knopf gedrückt halten.
2. Der Bildschirm wird dunkel: einmal kurz **Home** drücken. Nach knapp 20 Sekunden ist Kiesel da.

Nach dem Ausschalten kommt immer zuerst iOS. Standby statt Ausschalten erspart den Weg.
**„Update kernel“ in der App nicht benutzen** (abgeschaltet: `chmod 000 /usr/libexec/cascadia-fetch`), der fertige Kernel kann den SanDisk-Speicher nicht beschreiben.

## Aufs iPad bringen

Nötig: iPad mit Jailbreak und ein Rechner mit macOS oder Linux (Debian, Ubuntu, Arch, Fedora).
Unter Windows geht Ubuntu in VirtualBox: `vm/einrichten.ps1` legt die Maschine an (den eigenen SSH-Schlüssel in `vm/user-data` eintragen).
Starten: `VBoxManage startvm kiesel --type headless`, anmelden: `ssh -i ~/.ssh/kiesel-vm -p 2222 kiesel@127.0.0.1`.

1. Cascadia einrichten: `git clone https://github.com/rzxvx/Project-Cascadia.git && cd Project-Cascadia && ./cascadia mini1 install`
   - **NFS** (zum Ausprobieren): ändert am iPad nichts, das Kabel zum Rechner bleibt aber dran.
     Jailbreak auf iOS 9.3.5: Carbon (carbon.sep.lol in Safari), in Cydia dann „iocaste untether“ und „OpenSSH“. Aufspielen per Apple-ID geht auf iOS 9 nicht mehr.
   - **NAND** (dauerhaft, ohne Kabel): verlangt genau iOS 8.4.1. Der Wechsel dorthin **löscht das iPad**.
     Mit der Freigabe vom 19.11.2026 bricht es ab (Cascadia #90). Mit der Testfreigabe vom 6.12.2026 (`CHANNEL=experimental ./cascadia mini1 install`, die Variable bei jedem Aufruf) gelang es auf demselben Modell mit Hynix-Speicher (#127). iPads mit 16 GB SanDisk-Speicher (`nandctl ppninfo`: `040471P_SNDSK_19`) brauchen einen Kernel mit Cascadia-PR #104 (#58). Mit Kiesel am 29.12.2026 auf einem iPad mit SanDisk-Speicher gelungen, siehe „Fest installieren“.
2. Auf dem iPad WLAN verbinden: `./cascadia mini1 ssh`, dann `wifi connect NAME PASSWORT`
3. Für Filme in 1080p die Firmware des Video-Bausteins aus dem eigenen iOS holen. Sie gehört Apple, deshalb liegt sie nicht bei:
   `python3 vxd/firmware.py Project-Cascadia/devices/a5/build/firmware/kernelcache.12H321.macho ipad/vxd390.fw`. Ohne sie gehen Filme bis 720p.
4. Kiesel einspielen (rund 200 MB Download), im Ordner `kiesel`:

       tar c -C ipad . | ssh -i ~/.ssh/cascadia root@10.55.0.2 'mkdir -p /tmp/k && tar x -C /tmp/k && sh /tmp/k/install.sh'

Zurück zu Cascadias Desktop: derselbe Befehl mit `install.sh zurueck` am Ende.

## Fest installieren (NAND, SanDisk 16 GB, so gemacht am 29.12.2026)

Löscht das iPad. In `ipad/nand/` liegen `cascadia.patch` (Ladetreiber, USB über VirtualBox), `usbmuxd.patch`, `kernel.config`, `schalter.py` und die benutzten Skripte (`skripte/`).

1. Jailbreak auf iOS 9.3.5 mit Carbon (oft mehrere Versuche), dann mit Legacy iOS Kit iOS 8.4.1 aufspielen, `--jailbreak`: bringt dauerhaften Jailbreak und SSH mit.
   In VirtualBox geht das nur mit angepasstem `usbmuxd`: VirtualBox verschluckt leere Pakete, deshalb darf keine Übertragung auf ein Vielfaches von 512 Byte enden (`src/device.c`, letztes Byte einzeln senden).
2. Cascadia bei Commit f6b9d6e (PR #104) plus `cascadia.patch`, Kernel aus dem Quelltext bauen (`disk=nand`). `ipad/p105-keys` nach `build/keep/sbin/` legen, sonst ersetzt das Startabbild bei jedem Start die Home-Taste.
3. `schalter.py` auf `output/staging-bundle.bin` anwenden, erst danach `nand-volume ram-image` und `make-pcless.py`.
4. `nand-volume create 8G`, iOS neu starten, `create` noch einmal, Linux über Kabel (`ram-image`), `create`, dann `fill` mit einem Archiv des fertigen Systems, zurück in iOS `create` und `app/install-dev.sh`.

Der erste SSH-Zugriff auf iOS 8.4.1 dauert rund zwei Minuten (Schlüssel entstehen). Bei jedem Übergang von iOS nach Linux einmal Home drücken.

## Grenzen

- Am 29.12.2026 erstmals auf dem echten iPad mini gestartet (Kabel-Weg, aus der VM): Startbildschirm, Touch, WLAN, Browser, Drehen, Lautstärketasten, Standby und Ton gehen. Plex spielt Originaldateien.
- Filme: H.264 bis 1080p über den Video-Baustein (eigener Treiber, `vxd/`), alles andere bis 720p mit dem Prozessor. HEVC in 1080p, 4K und H.264 in Halbbildern gehen nicht, Kiesel meldet das.
- Das WLAN des iPads schafft rund 30 Mbit/s. Filme darüber (unverkleinerte Blu-ray-Kopien) halten immer wieder zum Nachladen an.
- In MPEG-TS-Dateien springt GStreamer ungenau, „Weiterschauen“ landet dort oft an der falschen Stelle.
- Bleibt `flash --kdfu` bei „sending kloader“ stehen, mit `IOS_HOST=<WLAN-Adresse des iPads>` davor wiederholen.
- 512 MB RAM: nur der sichtbare Tab lebt, grosse Seiten können abbrechen. `ipad/autostart` lagert in gepackten Arbeitsspeicher aus (zram).
  Die Module in `ipad/zram/` passen nur zum Kernel aus `ipad/nand/`; bei einem neuen Kernel `ipad/zram/bau.sh` laufen lassen. Ohne sie läuft alles, aber grosse Seiten stocken.
  Ist die Auslagerung zu drei Vierteln voll, beendet Kiesel die Seite („Diese Seite war zu gross“), statt das iPad hängen zu lassen.
- Eigenes WebKit für diesen Prozessor (`webkit/LIESMICH.md`): scrollt einfache Seiten mit 60 Bildern je Sekunde, viele Cover mit knapp 60 (Alpines: 1 bis 5). Es liegt nicht im Repo (70 MB, `ipad/webkit/`). Ohne es läuft Alpines WebKit.
- `ipad/zram/kiesel-zeile.ko` berichtigt den Grafiktreiber im laufenden Kernel: Er las den Zeilenzähler des Displays an der falschen Stelle und wartete bei jedem Bild zu lange. Neuere Cascadia-Kernel haben den Fehler nicht mehr; das Modul lädt nur in genau dem Kernel, für den es gebaut ist.
- Runde Ecken: `ipad/rund.py` ändert drei Zahlen in WebKits Bibliothek, sonst malt der Grafiktreiber solche Flächen grau. Nach `apk upgrade` `install.sh` wiederholen.
- Der Browser läuft als root und ohne Sandbox. Kein E-Banking und keine wichtigen Konten auf diesem Gerät.
- Kein Netflix oder anderes DRM, keine Downloads, keine Lesezeichen.
- Macht der Grafikchip auf einer Seite Fehler: `KIESEL_GPU=0` vor `kiesel` in `/etc/xdg/labwc/autostart` setzen. WebGL ist aus.
- Tailscale läuft ohne Kernel-Unterstützung nur für Browser und Plex und schafft rund 27 Mbit/s bei voller Last. Namen fragt es bei den DNS-Servern, die im Tailscale-Netz eingetragen sind (nur IPv4, keine geteilten Zonen), ersatzweise beim WLAN (`src/names.rs`).

## Bauen und testen

In Alpine 3.24 (x86_64): `cargo test`, `sh tests/gui.sh PROGRAMM ORDNER web` (oder `plex`, `netz`, `vpn`), `sh ipad/build.sh`, danach `sh tests/arm.sh` (Bildausgabe in 32 bit).
Nach einem Absturz startet Kiesel neu; das Protokoll davor liegt auf dem iPad in `/tmp/kiesel.alt`, das laufende in `/tmp/kiesel.log`.
Der Video-Treiber hat ein eigenes Prüfprogramm: `sh vxd/bau.sh`, Einzelheiten in `vxd/NOTIZEN.md`.
Bauumgebung unter WSL ohne Root-Rechte: `SRC=<dieser Ordner> ipad/alpine.sh "cd /src; sh ipad/build.sh"` (Alpine-Minirootfs nach `~/kiesel-dev/root` entpacken).
Messen auf dem iPad: Filme `tests/film_ipad.py`, Webseiten `tests/browser_ipad.py`.

## Lizenz

GPL-2.0 (`LICENSE`). Die übernommenen Teile behalten ihre eigene Lizenz:

- `ipad/p105-keys.c`, `ipad/nand/cascadia*.patch`, `kernel.config`: aus oder für Project Cascadia (GPL-2.0).
- `ipad/zram/*.ko`: aus Linux 6.12 gebaut (GPL-2.0).
- `ipad/nand/usbmuxd.patch`: für [usbmuxd](https://github.com/libimobiledevice/usbmuxd), Commit 79c8b38 (GPL).
- `webkit/kiesel-webkit.patch`: für WebKitGTK 2.48.7 (LGPL/BSD).
- `vxd/vlc.in`: Tabelle aus Intels psb_video (MIT).
- Nicht enthalten: Apples Firmware (`vxd390.fw`, Startdateien) und Sicherungen mit Zugangsdaten.
