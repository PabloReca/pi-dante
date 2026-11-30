#!/bin/bash
# Tone (A) -> network -> loopback (B) -> network -> recording (A), with a simulated clock.
# Usage: network_loop.sh [seconds], then check_tone.py. Needs a release build of bins and examples.
ROOT=$(cd "$(dirname "$0")/../.." && pwd); mkdir -p /tmp/pdt; cd /tmp/pdt; rm -f *.raw *.log
BIN=$ROOT/target/release
cat > a.toml <<T
name = "pdtest-a"
interface = "${INTERFACE:-eth0}"
mode = "tone"
tone_hz = 997.0
clock_path = "/tmp/pdt-clock"
inferno = { PROCESS_ID = "101", ALT_PORT = "14400" }
subscriptions = [{ rx = 1, channel = "01", device = "pdtest-b" }, { rx = 2, channel = "02", device = "pdtest-b" }]
T
cat > b.toml <<T
name = "pdtest-b"
interface = "${INTERFACE:-eth0}"
mode = "loopback"
clock_path = "/tmp/pdt-clock"
inferno = { PROCESS_ID = "102", ALT_PORT = "14500" }
subscriptions = [{ rx = 1, channel = "01", device = "pdtest-a" }, { rx = 2, channel = "02", device = "pdtest-a" }]
T
$BIN/examples/fake_clock /tmp/pdt-clock > clock.log 2>&1 & C=$!
export HOME=/tmp/pdt
sleep 1
$BIN/pi-dante audio --config a.toml --record rx.raw > a.log 2>&1 & A=$!
$BIN/pi-dante audio --config b.toml > b.log 2>&1 & B=$!
sleep ${1:-40}
ps -o pid,pcpu,rss,args -p $A,$B | cut -c1-90
kill -TERM $A $B; sleep 4; kill -0 $A 2>/dev/null && echo "A did not exit"; kill -0 $B 2>/dev/null && echo "B did not exit"; kill -9 $A $B $C 2>/dev/null
for l in a b; do echo "--- $l"; sort $l.log | uniq -c >/dev/null; head -40 $l.log | cut -c1-190; done; ls -la rx.raw
