cd ~/c104; unset BOARD IOS_HOST; export LANG=C.UTF-8 YES=1 DISK=nand KDFU_WAIT=600 FLASH_OUT=$HOME/c104/devices/a5/build/nand-volume/ram-boot
./cascadia a5 flash --kdfu </dev/null; echo "FLASH-ENDE $? ($(date +%T))"
