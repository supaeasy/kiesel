set -x
sudo apt-get update -q
sudo env DEBIAN_FRONTEND=noninteractive apt-get install -y -q docker.io qemu-user-static binfmt-support nfs-kernel-server rpcbind iptables libusb-1.0-0 usbmuxd libimobiledevice-utils
sudo usermod -aG docker kiesel
sudo systemctl enable --now docker
echo SETUP1-ENDE
