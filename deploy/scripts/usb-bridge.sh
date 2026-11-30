#!/bin/bash
# Two-way bridge in ONE process (Inferno must be opened only once):
#   USB host -> network TX 1-2   and   network RX 1-2 -> USB host
# The USB and PTP clocks differ; resampling compensates for the drift (-S 4).
set -e
CARD=$(aplay -l | awk -F'[: ]+' '/UAC2/{print $2; exit}')
[ -z "$CARD" ] && { echo "UAC2 card not found (is the gadget active?)"; exit 1; }
CFG=$(mktemp)
LAT=${LATENCY_US:-20000}
cat > "$CFG" <<EOT
-C hw:$CARD,0 -P inferno -f S32_LE -c 2 -r 48000 -t $LAT -S 4 -A 2 -T 1
-C inferno -P hw:$CARD,0 -f S32_LE -c 2 -r 48000 -t $LAT -S 4 -A 2 -T 1
EOT
echo "USB bridge (hw:$CARD,0) <-> Inferno, latency $LAT us"
export RUST_LOG=${RUST_LOG:-info}
exec alsaloop -g "$CFG"
