#!/bin/sh
# Richtet Kiesel auf einem laufenden Cascadia ein. Auf dem iPad als root:
#   sh install.sh            einrichten oder aktualisieren
#   sh install.sh zurueck    wieder Cascadias eigener Desktop
set -eu
cd "$(dirname "$0")"
L=/etc/xdg/labwc
[ -x /usr/local/bin/desktop-labwc ] || { echo "Kein Cascadia mit Desktop gefunden, nichts geändert." >&2; exit 1; }

if [ "${1-}" = zurueck ]; then
    for f in rc.xml autostart environment; do [ ! -e $L/$f.cascadia ] || mv $L/$f.cascadia $L/$f; done
    chmod a+x /usr/local/bin/kbd-toggle 2>/dev/null || true # Cascadias Desktop hat nur diese Tastatur
else
    frei=$(( $(stat -f -c '%a * %S / 1048576' /) ))
    [ "$frei" -ge 700 ] || { echo "Nur $frei MB frei, 700 MB sind nötig. Nichts geändert." >&2; exit 1; }
    # Cascadia nutzt Alpines armhf-Pakete (ARMv6). Deren WebKit kann JavaScript nicht übersetzen,
    # nur interpretieren. Das ARMv7-Paket kann es, und beide vertragen sich.
    [ -e /etc/apk/arch.cascadia ] || cp /etc/apk/arch /etc/apk/arch.cascadia
    cp /usr/share/apk/keys/armv7/* /etc/apk/keys/
    printf 'armv7\narmhf\n' > /etc/apk/arch
    P="webkit2gtk-4.1 gst-plugins-base gst-plugins-good gst-plugins-good-gtk gst-plugins-bad gst-libav libturbojpeg tailscale python3
       icu-data-full font-inter adwaita-icon-theme ca-certificates"
    # apk meldet auch Kleinigkeiten an fremden Paketen als Fehler; es zählt, ob unsere da sind.
    # Cascadias eigene Pakete (labwc, SuperTux) gibt es nur als armhf, und sie verlangen dessen musl
    # dem Namen nach. Das ARMv7-musl führt sie genauso aus; das leere Paket sagt das apk.
    d=$(mktemp -d)
    apk mkpkg -I name:kiesel-armhf -I version:1-r0 -I arch:noarch -I license:MIT -I "description:ARMv7-musl deckt armhf ab" \
        -I "provides:so:libc.musl-armhf.so.1=1" -F "$d" -o /tmp/kiesel-armhf.apk
    apk update -q && apk add --no-progress --allow-untrusted /tmp/kiesel-armhf.apk $P || true
    apk info -e $P >/dev/null || {
        mv /etc/apk/arch.cascadia /etc/apk/arch
        echo "Pakete liessen sich nicht laden (WLAN verbunden?). Cascadias Desktop ist unverändert." >&2; exit 1; }
    install -m 755 kiesel /usr/local/bin/kiesel.neu && mv /usr/local/bin/kiesel.neu /usr/local/bin/kiesel
    # Auslagerung für grosse Webseiten, eingeschaltet in autostart.
    mkdir -p /usr/local/lib/kiesel; install -m 644 zram/*.ko /usr/local/lib/kiesel/
    # Eigenes WebKit, wenn es gebaut wurde (webkit/LIESMICH.md). Neu anlegen statt überschreiben, der Browser benutzt es gerade.
    if [ -e webkit/libwebkit2gtk-4.1.so.0 ]; then
        W=/usr/local/lib/kiesel/webkit; mkdir -p $W
        for f in webkit/*.so.0; do install -m 755 $f $W/neu; mv $W/neu $W/${f#webkit/}; done
    fi
    # Runde Ecken im Browser, siehe rund.py. Laufende Programme behalten die alte Datei.
    W=$(readlink -f /usr/lib/libwebkit2gtk-4.1.so.0)
    python3 rund.py "$W" "$W.neu" && chmod 755 "$W.neu" && mv "$W.neu" "$W" || echo "Runde Ecken bleiben teils grau." >&2
    # Firmware des Video-Bausteins, nur wenn sie jemand aus seinem eigenen iOS geholt hat (siehe README).
    [ ! -e vxd390.fw ] || { mkdir -p /lib/firmware; install -m 644 vxd390.fw /lib/firmware/vxd390.fw; }
    # Kurz Home = Startbildschirm kennt erst Cascadias neuere Tastensteuerung.
    if ! grep -q 'main screen' /sbin/p105-keys; then
        cp /sbin/p105-keys /sbin/p105-keys.cascadia
        install -m 755 p105-keys /sbin/p105-keys.neu && mv /sbin/p105-keys.neu /sbin/p105-keys
        killall p105-keys 2>/dev/null || true
        setsid /sbin/p105-keys >/tmp/p105-keys.log 2>&1 </dev/null &
    fi
    # Hochwischen am unteren Rand holte sonst Cascadias Tastatur, Kiesel hat eine eigene. An p105-keys selbst hilft keine Änderung,
    # das Startabbild stellt es bei jedem Start wieder her.
    chmod a-x /usr/local/bin/kbd-toggle 2>/dev/null || true
    for f in rc.xml autostart environment; do
        [ -e $L/$f.cascadia ] || cp $L/$f $L/$f.cascadia
        cp $f $L/$f
    done
fi
if pidof labwc >/dev/null; then
    killall labwc; while pidof labwc >/dev/null; do sleep 0.2; done; sleep 1
fi
/usr/local/bin/desktop-labwc
