# Start wie ueber die App (ohne Startdateien vom PC); danach ueber WLAN suchen
timeout 12 ~/i "/usr/libexec/cascadia-helper boot" </dev/null 2>&1 | cut -c1-200
W() { ssh -i ~/.ssh/cascadia -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o ConnectTimeout=3 -o BatchMode=yes root@"$1" "$2"; }
s=$(date +%s)
for i in $(seq 11); do for h in ${KIESEL_IP:?WLAN-Adresse des iPads angeben} 10.55.0.2; do W $h true 2>/dev/null && { echo "da: $h nach $(( $(date +%s)-s )) s"; echo $h > ~/kiesel-ip; W $h 'uname -v; uptime; grep " / " /proc/mounts; tr " " "\n" </proc/cmdline | grep -E "root=|iomem"; pidof labwc kiesel p105-keys'; exit; }; done; sleep 1; done; echo "noch nicht da"; lsusb | grep -iE "05ac|0525"
