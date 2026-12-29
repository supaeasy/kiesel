# nach einem misslungenen Anlauf: DFU -> weiter, iOS -> neuer Anlauf
while ! grep -q FLASH-ENDE ~/kabelstart.log; do sleep 1; done
grep -q "FLASH-ENDE 0" ~/kabelstart.log && exit
cd ~/c104; unset BOARD IOS_HOST; export LANG=C.UTF-8 YES=1 DISK=nand KDFU_WAIT=600 FLASH_OUT=$HOME/c104/devices/a5/build/nand-volume/ram-boot
for i in $(seq 7200); do
  if lsusb | grep -qE "05ac:12(27|22)"; then sleep 1; ./cascadia a5 flash --skip-pwn --ibec $HOME/c104/devices/a5/build/firmware/iBEC.patched.autogo.plain.dfu </dev/null && { echo "WEITER-ENDE 0"; exit; }; sleep 3
  elif lsusb | grep -q 05ac:12ab && T=25 ~/i true </dev/null 2>/dev/null; then sleep 3; ./cascadia a5 flash --kdfu </dev/null && { echo "WEITER-ENDE 0"; exit; }
  fi; sleep 1
done
