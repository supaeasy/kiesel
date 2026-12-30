#!/bin/sh
# Bildausgabe als ARM-Programm prüfen: 32 Bit und NEON, beides sieht `cargo test` am PC nicht. Braucht einen Lauf von ipad/build.sh und qemu-arm.
set -e
cd "$(dirname "$0")/.."
S=/build/sysroot-armv7; G=$(dirname $S/usr/lib/gcc/armv7-alpine-linux-musleabihf/*/crtbeginS.o)
export CARGO_HOME=/build/ch RUSTUP_HOME=/build/ru
$(ls /build/ru/toolchains/*/bin/rustc | head -1) --edition 2021 --test -A dead_code -C opt-level=2 --target armv7-unknown-linux-musleabihf -C target-feature=-crt-static,+neon -C target-cpu=cortex-a9 \
    -C link-self-contained=no -C linker=clang -C link-arg=--target=armv7-alpine-linux-musleabihf -C link-arg=--sysroot=$S -C link-arg=-fuse-ld=lld -C link-arg=-B$G -C link-arg=-L$G src/screen.rs -o /tmp/schirm-test
qemu-arm -L $S /tmp/schirm-test
