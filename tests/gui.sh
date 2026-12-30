#!/bin/sh
# Oberflächentest ohne iPad: labwc in einem unsichtbaren X-Bildschirm, Maus statt Finger.
# Aufruf im Alpine-Root: sh tests/gui.sh PROGRAMM AUSGABEORDNER web|plex|netz|vpn|arm   (dürfen gleichzeitig laufen)
# Bilder von Hand ansehen; was sich am Protokoll ablesen lässt, prüft `pruef`. Fehlt etwas, endet der Lauf mit 1.
BIN=$1; OUT=$2; PART=$3; case $PART in web) N=77; A=32498; B=32499;; plex) N=78; A=32398; B=32399;; netz) N=79; A=32598; B=32599;; vpn) N=75; A=32698; B=32699;; arm) N=76; A=32298; B=32299;; esac; HERE=$(cd "$(dirname "$0")/.." && pwd); T=$(mktemp -d); mkdir -p "$OUT"
export HOME=$T XDG_RUNTIME_DIR=$T DISPLAY=:$N GSETTINGS_BACKEND=memory NO_AT_BRIDGE=1
mkdir -p $T/m $T/cfg; cp "$HERE/ipad/rc.xml" $T/cfg/
( cd $T/m; ffmpeg -v error -f lavfi -i testsrc=s=1024x576:r=24 -f lavfi -i sine -t 60 -vf noise=alls=30:allf=t -c:v libx264 -preset ultrafast -b:v 4M -maxrate 4M -bufsize 4M -g 48 -c:a aac v.mkv
  ffmpeg -v error -f lavfi -i sine -t 6 a.mp3; ffmpeg -v error -f lavfi -i gradients=s=150x225 -frames:v 1 p.jpg )
cat > $T/m/w.html <<'H'
<!doctype html><meta name=viewport content="width=device-width"><title>Testseite</title>
<style>body{font:20px sans-serif;display:grid;gap:1em}a{padding:20px;background:#cde}</style>
<a href="/zwei.html" target=_blank>Neues Fenster</a><input placeholder=Eingabe><p id=o>
<script type=module>let r=await(async()=>[1,2,3].at(-1)??0)();o.textContent=`Modul ok ${r} `+CSS.supports('selector(:has(a))')+' '+CSS.supports('container-type:inline-size')+' '+navigator.userAgent</script>
<div style="height:3000px;background:linear-gradient(#eee,#69c)"></div>
H
echo '<title>Zwei</title><h1>Seite zwei' > $T/m/zwei.html
server() { python3 "$HERE/tests/plex_mock.py" $B $T/m >> $OUT/plex.log 2>&1 & P1=$!; }
: > $OUT/plex.log; server
python3 -m http.server -b 127.0.0.1 -d $T/m $A >$OUT/web.log 2>&1 & P2=$!
Xvfb :$N -screen 0 1024x768x24 >/dev/null 2>&1 & P3=$!
sleep 1
export KIESEL_PLEX_TV=http://127.0.0.1:$B
# Ersatz für die Befehle, die es nur auf dem iPad gibt
mkdir $T/bin; export PATH=$T/bin:$PATH
cat > $T/bin/wifi <<'X'
#!/bin/sh
echo "wifi $*" >> "$HOME/befehle"
case "$1 $2 $3" in "scan  ") printf '%5s dBm  %4d MHz  %-5s %s\n' -48 2437 WPA2 'Mein Netz' -70 5180 open Gast;; "connect Mein Netz falsch"|"connect Mein Netz ") exit 1;; esac
X
printf '#!/bin/sh\necho "poweroff" >> "$HOME/befehle"\n' > $T/bin/poweroff
printf '#!/bin/sh\necho "	SSID: Gast"\n' > $T/bin/iw
# Nachgebautes Tailscale: Der Dienst braucht zwei Sekunden zum Beenden und verträgt keinen zweiten neben sich.
cat > $T/bin/tailscaled <<'X'
#!/bin/sh
[ "$(pgrep -x -o tailscaled)" = $$ ] || { echo "besetzt" >> "$HOME/dienst"; exit 1; }
echo "an" >> "$HOME/dienst"; : > /run/tailscale/kiesel.sock
trap 'sleep 2; echo "aus" >> "$HOME/dienst"; exit' TERM; while :; do sleep .2; done
X
cat > $T/bin/tailscale <<'X'
#!/bin/sh
echo "tailscale $*" >> "$HOME/befehle"; pgrep -x tailscaled >/dev/null || exit 1
case "$2" in
logout) sleep 3;;
status) [ -e "$HOME/abgelaufen" ] && { echo '{"BackendState":"NeedsLogin"}'; exit 1; }; echo '{"BackendState":"Running","Self":{"DNSName":"ipad.test.","TailscaleIPs":["100.64.0.2"]}}';;
dns) echo '{"Resolvers":[]}';;
esac
X
printf '#!/bin/sh\nshift; exec "$@"\n' > $T/bin/unshare # im Chroot nicht erlaubt
chmod +x $T/bin/*
cat > $T/cfg/autostart <<X
G_DEBUG=$G_DEBUG $BIN > $OUT/kiesel.log 2>&1 &
X
WLR_BACKENDS=x11 WLR_RENDERER=pixman dbus-run-session labwc -C $T/cfg > $OUT/labwc.log 2>&1 & P4=$!
trap 'kill $P4 $P3 $P2 $P1 2>/dev/null; rm -rf $T' EXIT
sleep 4
W=$(xwininfo -root -children | grep -oE '0x[0-9a-f]+ .*[0-9]+x[0-9]+' | awk '{print $1; exit}'); xdotool windowsize $W 1024 768 windowmove $W 0 0; sleep 1.5
shot() { import -window root "$OUT/$1.png"; }
tap() { xdotool mousemove $1 $2; sleep .1; xdotool click 1; sleep ${3:-.6}; }
drag() { xdotool mousemove $1 $2 mousedown 1; i=0; while [ $i -lt ${5:-10} ]; do i=$((i+1)); xdotool mousemove $1 $(( $2 + ($4 - $2) * i / ${5:-10} )); sleep .016; done; [ -n "$6" ] && { sleep .2; shot $6; }; xdotool mouseup 1; sleep .7; }
typ() { xdotool type --delay 25 "$1"; xdotool key Return; sleep ${2:-2}; }
key() { xdotool key $1; sleep 1; }
pruef() { if grep -qE -- "$3" "$2"; then echo "ok: $1"; else echo "FEHLT: $1"; FEHLT=1; fi; } # Was, Protokoll, Muster
. "$HERE/tests/gui_$PART.sh"
exit ${FEHLT:-0}
