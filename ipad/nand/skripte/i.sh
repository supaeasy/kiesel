#!/bin/bash
# Befehl in iOS ausfuehren
exec ssh -F ~/c104/devices/a5/tools/mtdump/ssh_config -o ConnectTimeout=${T:-20} -o BatchMode=yes -o "ProxyCommand=python3 $HOME/c104/lib/usbmux.py connect 22" root@ios "$@"
