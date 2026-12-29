#!/bin/bash
# Hinterlegt den Schluessel dieser VM auf dem iPad; fragt einmal nach dessen root-Passwort
cd ~/Project-Cascadia
S=(ssh -F devices/a5/tools/mtdump/ssh_config -o ConnectTimeout=10 -o "ProxyCommand=python3 $PWD/lib/usbmux.py connect 22" root@ios)
if ! "${S[@]}" -o BatchMode=yes true 2>/dev/null; then
  echo "Passwort des iPads eingeben (Standard von OpenSSH auf iOS: alpine)."
  "${S[@]}" -o PreferredAuthentications=keyboard-interactive,password 'umask 077; mkdir -p ~/.ssh; read k; grep -qF "$k" ~/.ssh/authorized_keys 2>/dev/null || echo "$k" >> ~/.ssh/authorized_keys; chown -R root:wheel ~/.ssh' < ~/.ssh/cascadia.pub
fi
"${S[@]}" -o BatchMode=yes 'uname -m' && echo "Zugang steht." || echo "Hat nicht geklappt."
