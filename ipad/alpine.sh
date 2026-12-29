#!/bin/sh
# in.sh CMD: laeuft im Alpine-Root, ohne Rechte auf dem Host
R=$HOME/kiesel-dev/root
exec unshare -Urmpf --mount-proc sh -c 'mount --rbind /dev '$R'/dev; mount --rbind /sys '$R'/sys; mount -t proc proc '$R'/proc; mkdir -p '$R'/src; [ -d "$SRC" ] && mount --bind "$SRC" '$R'/src; exec chroot '$R' /bin/sh -lc "$0"' "$1"
