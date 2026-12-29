#!/bin/sh
# Baut Kiesel für das iPad mini 1 (ARMv7, musl). Läuft in Alpine 3.24 auf x86_64:
#   apk add rustup clang lld llvm pkgconf && sh ipad/build.sh
# Ergebnis: ipad/kiesel
set -e
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-/build} CARGO_HOME=${CARGO_HOME:-/build/ch} RUSTUP_HOME=${RUSTUP_HOME:-/build/ru}
T=armv7-unknown-linux-musleabihf; S=/build/sysroot-armv7
[ -x $CARGO_HOME/bin/rustup ] || rustup-init -y -q --no-modify-path --profile minimal -t $T
if [ ! -e $S/fertig ]; then
    mkdir -p $S/etc/apk; cp /etc/apk/repositories $S/etc/apk/
    apk add -q --no-progress --root $S --arch armv7 --initdb --no-scripts --keys-dir /usr/share/apk/keys/armv7 \
        musl-dev gcc gtk+3.0-dev webkit2gtk-4.1-dev gstreamer-dev || true   # apk meldet ohne Root-Rechte Fehler beim Setzen der Besitzer
    [ -e $S/usr/lib/libwebkit2gtk-4.1.so ] || { echo 'Bibliotheken für ARM fehlen' >&2; exit 1; }
    touch $S/fertig
fi
G=$(dirname $S/usr/lib/gcc/armv7-alpine-linux-musleabihf/*/crtbeginS.o)
export PKG_CONFIG_ALLOW_CROSS=1 PKG_CONFIG_SYSROOT_DIR=$S PKG_CONFIG_LIBDIR=$S/usr/lib/pkgconfig:$S/usr/share/pkgconfig
export CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=clang
export RUSTFLAGS="-C target-feature=-crt-static,+neon -C target-cpu=cortex-a9 -C link-self-contained=no -C link-arg=--target=armv7-alpine-linux-musleabihf -C link-arg=--sysroot=$S -C link-arg=-fuse-ld=lld -C link-arg=-B$G -C link-arg=-L$G"
$CARGO_HOME/bin/cargo build --release --target $T
cp $CARGO_TARGET_DIR/$T/release/kiesel ipad/kiesel
# Tasten: Cascadias Quelltext, die fertige Freigabe ist zu alt.
for p in p105-keys; do
    clang --target=armv7-alpine-linux-musleabihf --sysroot=$S -mcpu=cortex-a9 -O2 -Wall -fuse-ld=lld -B$G -L$G -s -o ipad/$p ipad/$p.c
done
ls -l ipad/kiesel; llvm-readelf -A ipad/kiesel 2>/dev/null | grep -E -A1 'CPU_arch$|SIMD' || true
