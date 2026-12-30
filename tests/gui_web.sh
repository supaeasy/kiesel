# Start, Kontrollblatt, WLAN, Browser. Die Bilder werden von Hand angesehen.
shot 01-start
drag 500 12 500 150 10 02-blatt-am-finger
tap 150 110 1; shot 03-wlan
tap 500 165 1; typ falsch 1; shot 04-falsches-passwort; cat $T/befehle
# Dasselbe Netz ist jetzt bekannt, hat aber ein neues Passwort
F=/etc/wifi/networks/4d65696e204e65747a.conf; mkdir -p ${F%/*}; touch $F
tap 150 110 .5; tap 150 110 1; tap 500 165 1.5; shot 04b-neues-passwort; rm -f $F; typ neu12345 1
pruef "neues Passwort für ein bekanntes Netz" $T/befehle 'connect Mein Netz neu12345'
tap 850 110 .5; shot 05-aus-sicherheitsfrage; tap 850 110 .5
cp $T/befehle "$OUT/befehle.txt"
xdotool mousemove 500 700 click 1; sleep .8
tap 400 480 1.5
tap 500 60 1; tap 470 545; tap 1000 545; shot 06-tastatur; key ctrl+a
typ "127.0.0.1:$A/w.html" 2; shot 07-seite
tap 300 700 .2; xdotool click --repeat 5 5; sleep .8; shot 08-gescrollt
xdotool click --repeat 9 4; sleep .8
tap 200 145 2; shot 09-neuer-tab
tap 920 60 1; shot 10-tabs
tap 300 130 2; shot 11-tab-zurueck
# Den aktuellen Tab schliessen und sofort eine Adresse eintippen
tap 920 60 1; tap 995 130 1; shot 11b-geschlossen; tap 500 60 1; key ctrl+a; typ "127.0.0.1:$A/w.html?danach" 2; shot 11c-neue-seite
pruef "Adresse nach dem Schliessen des Tabs" $OUT/web.log 'w.html\?danach'
pkill -f "WebKitWebProcess" ; sleep 1.5; shot 12-seite-abgestuerzt
key XF86HomePage; shot 13-home
