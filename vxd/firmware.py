"""Holt die Decoder-Firmware aus dem eigenen Apple-Kernel: python firmware.py kernelcache.macho vxd390.fw
Die Firmware gehört Apple: nur fürs eigene iPad benutzen, nicht weitergeben."""
import struct, sys
SIZE = 0xA000  # MTX-Speicher des Bausteins, Apple überträgt ihn immer ganz
d = open(sys.argv[1], "rb").read()
magic, _, _, _, ncmds = struct.unpack_from("<5I", d)
if magic != 0xFEEDFACE: raise SystemExit("Kein 32-Bit-Mach-O")
segs, at = [], 28
for _ in range(ncmds):
    cmd, size = struct.unpack_from("<2I", d, at)
    if cmd == 1: segs.append(struct.unpack_from("<4I", d, at + 24))  # vmaddr, vmsize, fileoff, filesize
    at += size
def data(va, n):
    for v, _, off, length in segs:
        if v <= va and va + n <= v + length: return d[off + va - v:][:n]
    raise SystemExit("Adresse %08x liegt in keinem Abschnitt" % va)
# Beschreibung in AppleVXD390: Länge Code, Länge Daten, Ziel der Daten, Zeiger auf Code und Daten
key = struct.pack("<3I", 0x546C, 0x1898, 0x5470)
at = d.find(key)
if at < 0 or d.find(key, at + 1) >= 0: raise SystemExit("Firmware nicht eindeutig gefunden (nur iOS 9.3.5, 12H321, ist geprüft)")
ntext, ndata, to, text, dat = struct.unpack_from("<5I", d, at)
img = bytearray(b"\xcd" * SIZE)
img[:ntext] = data(text, ntext)
img[to:to + ndata] = data(dat, ndata)
img[-4:] = b"\x10" * 4
assert len(img) == SIZE
open(sys.argv[2], "wb").write(img)
print("Code %d, Daten %d Byte" % (ntext, ndata))
