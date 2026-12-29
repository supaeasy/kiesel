set -e
for i in $(seq 100); do grep -q KERNEL-ENDE /work/kernel.log && break; sleep 1; done
grep "KERNEL-ENDE 0" /work/kernel.log
A=/work/a5; K=/work/linux; B=/work/nv; export ARCH=arm CROSS_COMPILE=arm-linux-gnueabihf-
grep -qx CONFIG_APPLE_PPN=y $K/.config
rm -rf $B; mkdir -p $B/patches/files/drivers/mtd/nand $B/tools
cp -R $A/patches/files/drivers/mtd/nand/apple $B/patches/files/drivers/mtd/nand/
cp -R $A/tools/nand-volume $B/tools/
make -s -C $K -j16 modules >/work/mod.log 2>&1 || { tail /work/mod.log; exit 1; }
grep -q apple_ppn_read_page $K/Module.symvers
make -s -C $K M=$B/tools/nand-volume modules 2>&1 | tail -5
ls -l $B/tools/nand-volume/*.ko $K/arch/arm/boot/zImage $K/usr/initramfs_data.cpio
strings $B/tools/nand-volume/ppn_lwvmw.ko | grep vermagic
strings $K/vmlinux | grep -m2 -E "^Linux version|input was suspended"
grep -c "" $K/Module.symvers
grep -n 'SNDSK' $K/drivers/mtd/nand/apple/apple_ppn.c | head -3
cd /work; tar cz -C $K arch/arm/boot/zImage usr/initramfs_data.cpio .config -C $B/tools/nand-volume ppn_lwvmw.ko > "$(dirname "$0")/kernel.tgz"
