cd ~/c104/devices/a5; export IMAGE=cascadia-build YES=1 LANG=C.UTF-8
~/p "sync; (sleep 1; reboot) >/dev/null 2>&1 &"; sleep 12
for i in $(seq 70); do lsusb | grep -q 05ac:12ab && T=30 ~/i true </dev/null 2>/dev/null && break; sleep 2; done; echo "iOS da $(date +%T)"
bash tools/nand-volume/nand-volume.sh create 8G 2>&1 | tail -9 | cut -c1-150
grep -E "flow|filled" build/nand-volume/state
grep -q "flow=done-create" build/nand-volume/state || { echo "APP-ENDE 1"; exit; }
OUT=$PWD/build/pcless/out DECK=$PWD/build/nand-volume/cascadia.deb RELEASE= CHANNEL=stable bash app/install-dev.sh 2>&1 | cut -c1-600; echo "APP-ENDE ${PIPESTATUS[0]}"
