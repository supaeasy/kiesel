"""Erster Test am iPad: schaltet den Video-Baustein kurz ein und liest seine Kennung.
Schreibt nur zwei Schaltregister und stellt sie danach zurück. Kann das iPad einfrieren (Neustart per Kabel)."""
import ctypes, mmap, os, time
if b"apple,p105ap\0" not in open("/proc/device-tree/compatible", "rb").read(): raise SystemExit("Kein iPad mini 1 (P105)")
fd = os.open("/dev/mem", os.O_RDWR | os.O_SYNC)
pmgr = mmap.mmap(fd, 4096, offset=0x3F101000)
undo = []
try:
    # HPERF-NRT ist laut Taktbaum der Elternschalter von VDEC, ohne ihn liefert der Bus nur Restwerte
    for name, at in ("HPERF-NRT", 0x2C), ("VDEC", 0x30):
        gate = ctypes.c_uint32.from_buffer(pmgr, at)
        old = gate.value
        if not old: raise SystemExit("%s liest 0, Abbruch" % name)
        undo.append((name, gate, old))
        gate.value = old & ~0x10F | 0xF
        end = time.time() + 1
        while gate.value >> 4 & 15 != 15:
            if time.time() > end: raise SystemExit("%s geht nicht an: %08x" % (name, gate.value))
        print("%-10s %08x -> %08x" % (name, old, gate.value), flush=True)
    vxd = mmap.mmap(fd, 4096, offset=0x38100000)
    for run in 1, 2:
        for name, at in ("Kennung", 0x630), ("Revision", 0x640), ("Ausstattung 1", 0x650), ("Ausstattung 2", 0x660):
            print("%d %-14s %08x" % (run, name, ctypes.c_uint32.from_buffer(vxd, at).value), flush=True)
finally:
    for name, gate, old in reversed(undo):
        gate.value = old
        print("%-10s zurück %08x" % (name, gate.value))
