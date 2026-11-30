#!/bin/bash
# Send a sine tone on network TX (no USB needed).
# Usage: test-tone.sh [frequency_hz=1000] [seconds=0 (endless)]
# Needs pi-dante-clock running and synchronised, and the USB bridge stopped.
FREQ=${1:-1000}
SECS=${2:-0}
for svc in pi-dante-loopback pi-dante-usb; do
  if systemctl is-active -q $svc 2>/dev/null; then
    echo "$svc is running and owns the device. Stop it with: sudo systemctl stop $svc"; exit 1
  fi
done
ulimit -r 95 2>/dev/null || echo "Warning: no realtime priority (ulimit -r = $(ulimit -r))"
echo "${FREQ} Hz tone on TX 1-2 of RPi-Dante. Route TX01/TX02 to a receiver. Ctrl+C to stop."
export RUST_LOG=${RUST_LOG:-info}
if [ "$SECS" -gt 0 ]; then T="timeout --foreground $SECS"; fi
# -l 0 = loop forever; S32_LE is Inferno's native format
exec $T speaker-test -D inferno -c 2 -r 48000 -F S32_LE -t sine -f "$FREQ" -l 0 -P 4 -p 50000
