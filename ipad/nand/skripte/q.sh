#!/bin/bash
# Befehl auf Kiesel ueber WLAN
exec ssh -i ~/.ssh/cascadia -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o ConnectTimeout=6 -o BatchMode=yes root@$(cat ~/kiesel-ip) "$@"
