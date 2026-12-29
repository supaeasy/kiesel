#!/bin/sh
exec ssh -i ~/.ssh/cascadia -o StrictHostKeyChecking=no -o UserKnownHostsFile=/dev/null -o LogLevel=ERROR -o ConnectTimeout=5 -o BatchMode=yes root@10.55.0.2 "$@"
