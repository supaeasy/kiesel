# Tailscale mit nachgebautem Dienst: verbinden, abmelden und sofort wieder verbinden.
drag 500 12 500 150; tap 385 100 7; shot 01-verbunden
tap 760 205 .3; shot 02-abgemeldet; tap 385 100 14; shot 03-wieder-verbunden
echo "Dienst: $(tr '\n' ' ' < $T/dienst)"
[ "$(tr '\n' ' ' < $T/dienst)" = "an aus an " ] && pgrep -x tailscaled >/dev/null && echo "ok: sofort wieder verbinden" || { echo "FEHLT: sofort wieder verbinden"; FEHLT=1; }
# Mit einer kurzen Frist gebaut (siehe `guard` in src/vpn.rs) lässt sich auch die abgelaufene Anmeldung prüfen.
[ -z "$FRIST" ] || { touch $T/abgelaufen; sleep $FRIST; shot 04-abgelaufen; pgrep -x tailscaled >/dev/null && { echo "FEHLT: Ablauf bemerkt"; FEHLT=1; } || echo "ok: Ablauf bemerkt"; }
