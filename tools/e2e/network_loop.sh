#!/bin/bash
# Tone (A) -> network -> loopback (B) -> network -> recording (A), with a simulated clock.
# Usage: network_loop.sh [seconds], then check_tone.py. Needs a release build of bins and examples.
ROOT=$(cd "$(dirname "$0")/../.." && pwd); mkdir -p /tmp/pdt; cd /tmp/pdt; rm -f *.raw *.log
BIN=$ROOT/target/release
cat > a.toml <<T
name = "pdtest-a"
mode = "tone"
tone_hz = 997.0
clock_path = "/tmp/pdt-clock"
inferno = { PROCESS_ID = "101", ALT_PORT = "14400" }
subscriptions = [{ rx = 1, channel = "01", device = "pdtest-b" }, { rx = 2, channel = "02", device = "pdtest-b" }]
T
cat > b.toml <<T
name = "pdtest-b"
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
python3 - <<'P'
import array,math
a=array.array('i'); a.frombytes(open('rx.raw','rb').read()[:]) if True else 0
L=a[0::2]; R=a[1::2]; n=len(L); print('frames',n,n/48000)
if n:
    first=next((i for i,v in enumerate(L) if v),None); print('first nonzero',first, 'peak',max(map(abs,L))/2**31)
    if first is not None:
        s=L[first+48000:]; k=2*math.cos(2*math.pi*997/48000); pk=max(map(abs,s))
        bad=[i for i in range(1,len(s)-1) if abs(s[i+1]+s[i-1]-k*s[i])>pk*1e-4+1024]
        print('checked',len(s),'frames; glitches',len(bad),bad[:10],'zeros runs',sum(1 for i in range(len(s)-4) if not any(s[i:i+4])),'L==R',L==R)
P
