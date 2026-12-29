# wartet auf einen neuen Start (kleine Laufzeit) und schreibt dann alle 10 s Strom und Netzteil mit
for i in $(seq 7200); do u=$(~/q "cut -d. -f1 /proc/uptime" 2>/dev/null); [ -n "$u" ] && [ "$u" -lt 300 ] && [ "$(~/q "grep -c /dev/ftl0p2 /proc/mounts" 2>/dev/null)" -ge 1 ] && break; sleep 3; done
date +%T; ~/q 'dmesg | grep -E "probe, VBUS|suspended|EXT4-fs|recover" | cut -c1-130'
an=0; for i in $(seq 360); do z=$(~/q 'B=/sys/class/power_supply; echo "$(cat $B/apple-pmu-usb/online) $(cat $B/battery/capacity) $(cat $B/battery/current_now) $(cat $B/battery/status) $(grep -i ^1b: /sys/kernel/debug/regmap/0-003c/registers)"' 2>/dev/null); echo "$(date +%T) $z"; case "$z" in 1*) an=$((an+1));; esac; [ $an -ge 5 ] && break; sleep 10; done
~/q 'dmesg | grep -E "suspended|sagged" | cut -c1-130; pidof kiesel; uptime'; echo LADEN-ENDE
