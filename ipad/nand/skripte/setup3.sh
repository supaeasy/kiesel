export YES=1 DISK=nfs PREBUILT_KERNEL=1 LANG=C.UTF-8
cd ~/Project-Cascadia
step(){ echo "##### $*"; "$@" || { echo "##### ABBRUCH bei: $*"; exit 1; }; }
step ./cascadia mini1 build
step ./cascadia mini1 nfs on
step ./cascadia mini1 build
step ./cascadia mini1 doctor
echo "##### ALLES-FERTIG"
