# Kurzer Durchgang für das ARM-Programm in der Emulation: gleiche Tipps, lange Pausen.
sleep 25; shot 01-start
tap 400 480 25; shot 02-browser
tap 500 60 2; typ "127.0.0.1:$A/w.html" 25; shot 03-seite
key XF86HomePage; sleep 3; tap 630 480 12; shot 04-plex
