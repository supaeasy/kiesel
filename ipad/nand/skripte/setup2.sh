export YES=1 DISK=nfs PREBUILT_KERNEL=1 LANG=C.UTF-8
cd ~/Project-Cascadia
C="./cascadia mini1"
step(){ echo "##### $*"; "$@" || { echo "##### ABBRUCH bei: $*"; exit 1; }; }
step $C setup
step $C get
F=iPad2,5_8.4.1_12H321_Restore.ipsw
for i in $(seq 240); do grep -q IPSW-ENDE ~/ipsw.log && break; sleep 5; done
echo "365d4a8e9ea9613c6bdb6db35cba0331580f7ae7  $F.part" | sha1sum -c && mv $F.part $F || { echo "##### ABBRUCH bei: IPSW"; exit 1; }
step $C firmware
step $C nfs on
step $C build
echo "##### ALLES-FERTIG"
