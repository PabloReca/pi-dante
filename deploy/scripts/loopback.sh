#!/bin/bash
# Loop network RX 1-2 back to TX 1-2, to test a round trip with another device.
for svc in pi-dante-loopback pi-dante-usb; do systemctl is-active -q $svc 2>/dev/null && { echo "Stop it first: sudo systemctl stop $svc"; exit 1; }; done
export RUST_LOG=${RUST_LOG:-info}
exec alsaloop -C inferno -P inferno -f S32_LE -c 2 -r 48000 -t 20000
