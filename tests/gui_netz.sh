# Plex bei Netzproblemen: unterbrochenes Laden, Abbruch mitten im Film, Server kommt wieder.
tap 630 480 2; sleep 6; tap 177 132 2.5; shot 01-erste-filme
# Mitten im Nachladen weg und wieder zurück: Der Rest muss trotzdem kommen.
key XF86HomePage; tap 630 480 7; shot 02-alle-filme
pruef "lange Liste vollständig" $OUT/plex.log 'sections/1/all.*Start=1660'
# Der Server fällt während des Films aus und kommt wieder: weiter, wo es abbrach.
tap 90 250 12; shot 03-film; kill -9 $P1; wait $P1 2>/dev/null
i=0; while [ $i -lt 40 ] && ! grep -q "^Player:" $OUT/kiesel.log; do i=$((i+1)); sleep 1; done; shot 04-abgebrochen
echo "--- Server wieder da" >> $OUT/plex.log; server; sleep 1
xdotool mousemove 148 726 click 1; sleep 14; shot 05-geht-weiter
zeit() { sed -n "$1" $OUT/plex.log | grep -oE 'state=playing&time=[0-9]+' | grep -oE '[0-9]+$' | tr '\n' ' '; }
vor=$(zeit '1,/--- Server wieder da/p'); nach=$(zeit '/--- Server wieder da/,$p'); echo "Gemeldete Stellen in ms: vorher $vor danach $nach"
set -- $nach; erste=$1; for x in $vor; do letzte=$x; done
[ "${erste:-0}" -ge "$letzte" ] && [ "${2:-0}" -gt "$letzte" ] && echo "ok: Film geht an der alten Stelle weiter" || { echo "FEHLT: Film geht an der alten Stelle weiter"; FEHLT=1; }
# Server weg, während Plex offen ist: Beim nächsten Versuch neu suchen.
key XF86HomePage; kill -9 $P1; wait $P1 2>/dev/null; tap 630 480 2; tap 40 60 3; shot 06-server-weg; key XF86HomePage
echo "--- Server zum zweiten Mal da" >> $OUT/plex.log; server; sleep 1; tap 630 480 3; shot 07-wieder-da
sed '1,/zum zweiten Mal da/d' $OUT/plex.log > $T/danach
pruef "Server neu gesucht" $T/danach 'GET /api/v2/resources'
