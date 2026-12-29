#!/bin/bash
# Baut zram.ko und zsmalloc.ko (hat der laufende Kernel nicht) und kiesel-zeile.ko (berichtigt seinen Grafiktreiber). Aufruf: bau.sh KERNELBAUM, dort muss der Kernel gebaut sein.
# Nach jedem neuen Kernel wiederholen, sonst lädt er die Module nicht.
set -e
K=$(cd "$1" && pwd); Z=$(cd "$(dirname "$0")" && pwd); D=$(mktemp -d); cd "$D"
cp "$K"/drivers/block/zram/*.[ch] "$K/mm/zsmalloc.c" "$Z/kiesel-zeile.c" .
sed -i '/NR_ZSPAGES/d' zsmalloc.c   # nur Statistik, der Zähler fehlt im laufenden Kernel
sed -i 's/= CONFIG_ZRAM_DEF_COMP;/= "lzo-rle";/' zram_drv.c
cat > Kbuild <<'M'
ccflags-y += -DCONFIG_ZRAM_BACKEND_LZO=1 -DCONFIG_ZSMALLOC_CHAIN_SIZE=8 -I$(srctree)/drivers/gpu/drm/apple-sgx
obj-m := zsmalloc.o zram.o kiesel-zeile.o
zram-y := zcomp.o zram_drv.o backend_lzorle.o backend_lzo.o
M
export ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf-
make -s -C "$K" M="$D" modules
${CROSS_COMPILE}strip -g *.ko
cp *.ko "$Z"
