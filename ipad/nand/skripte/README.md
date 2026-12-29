# Hilfsskripte der Installation vom 29.12.2026

So liefen sie in der Ubuntu-VM (`vm/`), als Beleg und Vorlage, nicht als fertiges Installationsprogramm.
Erwartet werden im Heimordner: `c104` (Cascadia, Commit f6b9d6e mit `../cascadia.patch`), `Project-Cascadia` (mit `../cascadia-nfs.patch`), `Legacy-iOS-Kit`.
`i.sh`, `p.sh` und `q.sh` heissen dort `~/i`, `~/p` und `~/q`.

| Skript | Aufgabe |
|---|---|
| `setup1.sh` bis `setup3.sh` | Pakete und Cascadia über das Kabel (NFS) einrichten |
| `ipad-zugang.sh` | SSH-Schlüssel auf dem iPad hinterlegen |
| `kernel-bau.sh`, `kernel-modul.sh` | Kernel und Speichermodul bauen (WSL, Einstellungen in `../kernel.config`; `a5.tgz` ist `devices/a5` aus Cascadia) |
| `auf841.sh` | iOS 8.4.1 mit Jailbreak aufspielen. **Löscht das iPad.** Braucht `ECID=` |
| `warteios.sh` | auf iOS 8.4.1 warten, Schlüssel hinterlegen |
| `kabelstart.sh`, `weiter.sh` | Linux über das Kabel starten, nach Fehlern weitermachen |
| `fuellen.sh`, `app.sh` | System in den Speicher schreiben, Start-App einrichten |
| `start.sh`, `laden.sh` | Start auslösen (braucht `KIESEL_IP=`), Ladestrom mitschreiben |
| `i.sh`, `p.sh`, `q.sh` | Befehl in iOS (USB), in Linux (Kabel), in Kiesel (WLAN, Adresse in `~/kiesel-ip`) |
| `usbmuxd-kiesel.conf` | Dienst-Einstellung für das angepasste `usbmuxd` |
