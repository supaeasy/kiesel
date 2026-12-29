# Legt die VM "kiesel" auf F: an. Braucht VirtualBox, das Ubuntu-Abbild und seed.iso (aus user-data/meta-data).
# Anmelden: ssh -i ~/.ssh/kiesel-vm -p 2222 kiesel@127.0.0.1
$ErrorActionPreference = 'Stop'
$ziel = 'F:\kiesel-vm'
$tmp  = Join-Path $env:TEMP 'kiesel-umbau.vdi'
$disk = "$ziel\kiesel\kiesel.vmdk"
function Invoke-VBox { & 'C:\Program Files\Oracle\VirtualBox\VBoxManage.exe' @args; if ($LASTEXITCODE) { throw "VBoxManage $($args -join ' ')" } }

if (Test-Path $disk) { throw "$disk gibt es schon" }
Invoke-VBox createvm --name kiesel --ostype Ubuntu_64 --basefolder $ziel --register
# F: ist FAT32 (hoechstens 4 GB je Datei): vergroessern geht nur als VDI, laufen soll sie in 2-GB-Stuecken
Invoke-VBox clonemedium disk "$ziel\downloads\noble-server-cloudimg-amd64.vmdk" $tmp --format VDI
Invoke-VBox modifymedium disk $tmp --resize 19456
Invoke-VBox clonemedium disk $tmp $disk --format VMDK --variant Split2G
Invoke-VBox closemedium disk $tmp --delete

# Ein Kern und KVM-Modus: neben Hyper-V (WSL) friert der Gast sonst ein, github.com/VirtualBox/virtualbox/issues/726
Invoke-VBox modifyvm kiesel --memory 3072 --cpus 1 --paravirtprovider kvm --graphicscontroller vmsvga --vram 16 --audio-enabled off `
    --nic1 nat --nictype1 virtio --natpf1 'ssh,tcp,127.0.0.1,2222,,22' --usbxhci on --rtcuseutc on `
    --uart1 0x3F8 4 --uartmode1 file "$ziel\konsole.log"
Invoke-VBox storagectl kiesel --name SATA --add sata --portcount 2 --hostiocache on
Invoke-VBox storageattach kiesel --storagectl SATA --port 0 --type hdd --medium $disk
Invoke-VBox storageattach kiesel --storagectl SATA --port 1 --type dvddrive --medium "$ziel\seed.iso"
# iPad in iOS/DFU/Recovery (Apple) und mit laufendem Linux (0525:a4aa)
Invoke-VBox usbfilter add 0 --target kiesel --name 'iPad (Apple)' --vendorid 05ac
Invoke-VBox usbfilter add 1 --target kiesel --name 'iPad (Linux)' --vendorid 0525 --productid a4aa
