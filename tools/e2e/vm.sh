#!/bin/bash
# Run the USB tests in a VM with the given kernel. Needs virtme-ng, KVM and a release build.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
OUT="$ROOT/target/vm"
rm -rf "$OUT"; mkdir -p "$OUT"
cat > "$OUT/guest.sh" <<G
#!/bin/bash
exec > $OUT/log 2>&1
cd $ROOT
ip link set lo up
ip link add net0 type dummy && ip addr add 10.9.0.1/24 dev net0 && ip link set net0 up multicast on
ip route add default via 10.9.0.2 || true
ok=0
python3 tools/e2e/usb_loop.py target/release net0 0 60 && python3 tools/e2e/usb_loop.py target/release net0 100 90 && ok=1
echo "result: \$ok" ; echo \$ok > $OUT/result
G
chmod +x "$OUT/guest.sh"
timeout 840 vng --run "$1" --user root --cpus 4 --memory 4G --rw -- "$OUT/guest.sh" || echo "vng exit $?"
cat "$OUT/log" || true
test "$(cat "$OUT/result")" = 1
