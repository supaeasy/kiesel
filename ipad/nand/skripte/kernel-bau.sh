set -e
D="$(cd "$(dirname "$0")" && pwd)"
rm -rf /work/a5; mkdir -p /work/a5; cd /work/a5; tar xzf "$D/a5.tgz" --no-same-owner
cp scripts/build-kernel.sh.orig scripts/build-kernel.sh; rm -f build/extern-fertig
ln -s /work/linux build/linux
nohup bash -c 'export KBUILD_BUILD_USER=kiesel KBUILD_BUILD_HOST=bau; bash scripts/build-kernel.sh; echo "KERNEL-ENDE $?"' > /work/kernel.log 2>&1 < /dev/null &
wait
tail -40 /work/kernel.log
