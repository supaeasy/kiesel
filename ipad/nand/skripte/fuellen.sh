cd ~/c104/devices/a5; export IMAGE=cascadia-build YES=1 LANG=C.UTF-8
~/p 'kill -STOP $(ps -o pid,args | grep "sh /etc/xdg/labwc/autostart" | grep -v grep | awk "{print \$1}"); killall kiesel; sync'
sudo tar -C /srv/cascadia-root --numeric-owner --exclude=./root/.local/share/kiesel/web/cache --exclude='./var/cache/apk/*' --exclude='./tmp/*' --exclude='./run/*' --exclude='./proc/*' --exclude='./sys/*' --exclude='./dev/*' --exclude=./root/vxd --exclude=./root/kt --exclude='./var/lib/iosnand/*' -cf ~/kiesel-root.tar . ; echo "tar $?"
sudo chown kiesel ~/kiesel-root.tar; ls -l ~/kiesel-root.tar; tar tf ~/kiesel-root.tar | grep -E '^\./(dev|proc|sys|run|tmp|etc/nfsroot|root/\.local/share/kiesel/plex|usr/local/bin/kiesel|lib/firmware/vxd390.fw|etc/xdg/labwc/autostart|sbin/p105-keys)/?$'
bash tools/nand-volume/nand-volume.sh fill ~/kiesel-root.tar; echo "FUELLEN-ENDE $?"
