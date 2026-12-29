#!/bin/sh
# Baut und prüft vxd fürs iPad. Läuft in derselben Alpine-Umgebung wie ipad/build.sh (die muss einmal gelaufen sein).
set -e
cd "$(dirname "$0")"
S=/build/sysroot-armv7; G=$(dirname $S/usr/lib/gcc/armv7-alpine-linux-musleabihf/*/crtbeginS.o)
export CARGO_HOME=/build/ch RUSTUP_HOME=/build/ru
R=$(ls /build/ru/toolchains/*/bin/rustc | head -1)
$R --edition 2021 --test vxd.rs -o /tmp/vxd-test
/tmp/vxd-test
$R --edition 2021 -D warnings -C opt-level=2 -C strip=symbols --target armv7-unknown-linux-musleabihf -C target-feature=-crt-static -C target-cpu=cortex-a9 \
    -C link-self-contained=no -C linker=clang -C link-arg=--target=armv7-alpine-linux-musleabihf -C link-arg=--sysroot=$S -C link-arg=-fuse-ld=lld -C link-arg=-B$G -C link-arg=-L$G vxd.rs -o vxd
ls -l vxd
