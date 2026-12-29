"""Setzt iomem=relaxed im Startabbild. Ohne den Schalter kommt der Video-Treiber nicht an /dev/mem.
Aufruf: schalter.py staging-bundle.bin NEU. Gleich lang ersetzt, damit sich im Abbild nichts verschiebt."""
import sys
d = open(sys.argv[1], "rb").read()
a, b = b" ignore_loglevel ", b" iomem=relaxed   "
assert len(a) == len(b) and d.count(a) == 1, d.count(a)
open(sys.argv[2], "wb").write(d.replace(a, b))
