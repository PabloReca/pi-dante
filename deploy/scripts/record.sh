#!/bin/bash
# Record network RX 1-2 to a WAV file and show a VU meter.
# Usage: record.sh [seconds=10] [file=/tmp/pi-dante-rx.wav]
SECS=${1:-10}
OUT=${2:-/tmp/pi-dante-rx.wav}
for svc in pi-dante-loopback pi-dante-usb; do
  if systemctl is-active -q $svc 2>/dev/null; then
    echo "$svc is running and owns the device. Stop it with: sudo systemctl stop $svc"; exit 1
  fi
done
ulimit -r 95 2>/dev/null || echo "Warning: no realtime priority (ulimit -r = $(ulimit -r))"
echo "Recording RX 1-2 of RPi-Dante for ${SECS}s to $OUT. Route a source to RX01/RX02."
export RUST_LOG=${RUST_LOG:-info}
exec arecord -D inferno -f S32_LE -c 2 -r 48000 -d "$SECS" -V stereo "$OUT"
