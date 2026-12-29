# Plex: Anmeldung, Musik, Film, Ausfall des Servers.
tap 630 480 2; shot 01-code
sleep 5; shot 02-start
tap 847 132 1.5; shot 03-musik
tap 90 200 1.5; tap 90 200 1.5; shot 04-titel
tap 300 125 2.5; shot 05-musik-laeuft
sleep 5; shot 06-naechster-titel
tap 60 666 2; tap 40 60 1.5; tap 40 60 1.5; tap 40 60 1.5
tap 177 132 1.5; shot 07-filme
drag 500 700 500 300 10; sleep 2
tap 90 250 2.2; shot 08-film-bedienung
xdotool mousemove 450 716 mousedown 1 mousemove 650 716; sleep .3; shot 09-ziehen; xdotool mouseup 1; sleep 1.2; shot 10-gesprungen
key XF86HomePage; sleep 1; kill -9 $P1; wait $P1 2>/dev/null; echo "--- Server weg" >> $OUT/plex.log; tap 630 480 1.5; shot 11-server-weg
key XF86HomePage; shot 12-home
