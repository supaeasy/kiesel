#!/bin/bash
# Nach geglücktem Carbon: iOS -> kDFU -> iOS 8.4.1 mit Jailbreak. LOESCHT das iPad.
export LANG=C.UTF-8 YES=1 KDFU_WAIT=${KDFU_WAIT:-100}
A=~/c104/devices/a5; L=~/Legacy-iOS-Kit; IPSW=$L/iPad2,5_8.4.1_12H321_CustomJ.ipsw; E=${ECID:?ECID des iPads angeben, dezimal}
B=$L/bin/linux/x86_64; W=~/auf841; mkdir -p $W/shsh; cd $W
[ -s "$IPSW" ] || { echo "Paket fehlt"; exit 1; }
cp $L/saved/shsh/${E}_*8.4.1*.shsh2 shsh/$E-iPad2,5-8.4.1.shsh
ios() { ssh -F $A/tools/mtdump/ssh_config -o ConnectTimeout=5 -o BatchMode=yes "$@"; }
usb=(-o "ProxyCommand=python3 $HOME/c104/lib/usbmux.py connect 22" root@ios)
da() { ios "${usb[@]}" 'uname -m' 2>/dev/null </dev/null | grep -q iPad2,5; }
echo "BEREIT ($(date +%T))"
for i in $(seq 14400); do
  if lsusb | grep -qE '05ac:12(27|22)'; then echo "DFU da ($(date +%T))"; break; fi
  if lsusb | grep -q 05ac:12ab && da; then
    echo "Jailbreak da ($(date +%T))"; sleep 3
    # nur wenn er stabil ist: sonst fragt das naechste Programm nach einem Passwort
    da && (unset IOS_HOST; cd $A && timeout 160 bash tools/kdfu.sh </dev/null) && break
    echo "Anlauf misslungen ($(date +%T))"; sleep 2; continue
  fi
  sleep 1
done
sleep 2; python3 ~/c104/lib/appleusb.py query | grep -E "MODE|CPID" | cut -c1-60
echo "AUFSPIELEN ($(date +%T))"
LD_LIBRARY_PATH=$B/lib $B/idevicerestore -ewy --cache-path . "$IPSW" 2>&1 | tr '\r' '\n'
echo "AUF841-ENDE ${PIPESTATUS[0]} ($(date +%T))"
