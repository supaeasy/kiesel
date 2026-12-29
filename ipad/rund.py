"""Runde Ecken im Browser: Der Grafikchip schafft WebKits Schleife über zehn Rechtecke nicht und malt die Fläche grau.
Mit einem Rechteck geht es (bei verschachtelten runden Rahmen zählt dann nur einer). Gleich lang ersetzt.
Aufruf: rund.py libwebkit2gtk.so NEU. Nach jeder Aktualisierung von WebKit wiederholen, install.sh macht das."""
import sys
d = open(sys.argv[1], "rb").read()
for name, alt, neu in (b"MAX_RECTS", b"10", b"1 "), (b"ARRAY_SIZE", b"30", b"3 "), (b"INVERSE_TRANSFORM_ARRAY_SIZE", b"10", b"1 "):
    a, b = (b"#define ROUNDED_RECT_" + name + b" " + w + b"\n" for w in (alt, neu))
    if d.count(b) == 1 and d.count(a) == 0: continue
    if d.count(a) != 1: raise SystemExit("Stelle nicht gefunden, WebKit bleibt wie es ist")
    d = d.replace(a, b)
open(sys.argv[2], "wb").write(d)
