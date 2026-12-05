#!/bin/bash
# Run a USB test in a VM with the given kernel. Needs virtme-ng, KVM and a release build.
# Usage: vm.sh <kernel> [clean|drift|stall|monitor|all]
#   clean: 30 s of audio; drift: the computer's clock 100 ppm off for 90 s (corrections pile up);
#   stall: the daemon frozen 200 ms once, the audio must come back within 0.5 s;
#   monitor: like clean, with someone listening to an input and an output all along.
set -euo pipefail
case "${2:-all}" in
    clean) ARGS="0 30" ;;
    drift) ARGS="100 90" ;;
    stall) ARGS="0 30 200" ;;
    monitor) ARGS="0 30"; export MONITOR=1 ;;
    all) for p in clean drift stall monitor; do "$0" "$1" "$p"; done; exit ;;
    *) echo "unknown test $2" >&2; exit 2 ;;
esac
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUT="$ROOT/target/vm"
rm -rf "$OUT"; mkdir -p "$OUT"
cat > "$OUT/guest.sh" <<G
#!/bin/bash
exec > $OUT/log 2>&1
cd $ROOT
ip link set lo up
# The guest's / is the host's over 9p, where reading a recording while it still grows sometimes
# fails with ENODATA (seen in CI, 2026-12): the test's files go to memory instead.
mount -t tmpfs -o size=1G tmpfs /tmp
ip link add net0 type dummy && ip addr add 10.9.0.1/24 dev net0 && ip link set net0 up multicast on
ip route add default via 10.9.0.2 || true
ok=0
MONITOR=${MONITOR:-} python3 tools/e2e/usb_loop.py target/release net0 $ARGS && ok=1
echo "result: \$ok" ; echo \$ok > $OUT/result
G
chmod +x "$OUT/guest.sh"
# Keep the host from pausing the VM, which would look like dropouts.
timeout 840 nice -n -20 chrt -r 20 vng --run "$1" --user root --cpus 4 --memory 4G --rw -- "$OUT/guest.sh" || echo "vng exit $?"
cat "$OUT/log" || true
test "$(cat "$OUT/result")" = 1
