# wartet, bis iOS 8.4.1 SSH anbietet, und hinterlegt den Schluessel
cd ~/c104/devices/a5
for i in $(seq ${1:-50}); do
 grep -aq AUF841-ENDE ~/auf841.log && lsusb | grep -q 05ac:12ab && python3 ~/c104/lib/usbmux.py connect 22 </dev/null 2>&1 | head -c 20 | grep -q SSH && break; sleep 2
done
date +%T; tail -c 200 ~/auf841.log | grep -a -E "DONE|ENDE|ERROR"; lsusb | grep 05ac
S="ssh -F tools/mtdump/ssh_config -o ConnectTimeout=8"; P=(-o "ProxyCommand=python3 $HOME/c104/lib/usbmux.py connect 22" root@ios)
printf '#!/bin/sh\necho alpine\n' > /tmp/ask; chmod 700 /tmp/ask
SSH_ASKPASS=/tmp/ask SSH_ASKPASS_REQUIRE=force $S -o NumberOfPasswordPrompts=1 "${P[@]}" 'umask 077; mkdir -p ~/.ssh; cat > ~/.ssh/authorized_keys; chown -R root:wheel ~/.ssh; uname -a; sysctl -n kern.osversion; df -h; ls /Applications | head -60 | grep -iE "cydia|setup"' < <(cat ~/.ssh/cascadia.pub ~/.ssh/id_ed25519.pub)
$S -o BatchMode=yes "${P[@]}" true </dev/null && echo "Schluessel gilt"
