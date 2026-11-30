#!/bin/bash
# Create or remove a USB Audio Class 2.0 gadget (2 in x 2 out, 48 kHz, 32 bit).
# Usage (root): usb-gadget.sh start|stop
set -e
G=/sys/kernel/config/usb_gadget/dante
NAME="RPi-Dante USB"
case "$1" in
start)
  modprobe libcomposite
  [ -d $G ] && { echo "gadget already exists"; exit 0; }
  mkdir -p $G && cd $G
  echo 0x1d6b > idVendor        # Linux Foundation
  echo 0x0104 > idProduct       # Multifunction Composite Gadget
  echo 0x0100 > bcdDevice
  echo 0x0200 > bcdUSB
  echo 0xEF > bDeviceClass; echo 0x02 > bDeviceSubClass; echo 0x01 > bDeviceProtocol
  mkdir -p strings/0x409
  echo "$(cat /proc/device-tree/serial-number 2>/dev/null | tr -d '\0' || echo 0001)" > strings/0x409/serialnumber
  echo "Inferno" > strings/0x409/manufacturer
  echo "$NAME" > strings/0x409/product
  mkdir -p functions/uac2.usb0
  F=functions/uac2.usb0
  # p_* = Pi -> host (what the host records) = network RX
  # c_* = host -> Pi (what the host plays)   = network TX
  echo 3     > $F/p_chmask;  echo 48000 > $F/p_srate; echo 4 > $F/p_ssize
  echo 3     > $F/c_chmask;  echo 48000 > $F/c_srate; echo 4 > $F/c_ssize
  [ -e $F/c_sync ] && echo adaptive > $F/c_sync
  [ -e $F/function_name ] && echo "$NAME" > $F/function_name
  mkdir -p configs/c.1/strings/0x409
  echo "UAC2" > configs/c.1/strings/0x409/configuration
  echo 250 > configs/c.1/MaxPower
  ln -s $F configs/c.1/
  UDC=$(ls /sys/class/udc | head -n1)
  [ -z "$UDC" ] && { echo "No UDC: set dtoverlay=dwc2,dr_mode=peripheral and reboot"; exit 1; }
  echo "$UDC" > UDC
  echo "UAC2 gadget active on $UDC"
  ;;
stop)
  [ -d $G ] || exit 0
  cd $G
  echo "" > UDC 2>/dev/null || true
  rm -f configs/c.1/uac2.usb0
  rmdir configs/c.1/strings/0x409 configs/c.1 functions/uac2.usb0 strings/0x409 2>/dev/null || true
  cd / && rmdir $G
  echo "gadget removed"
  ;;
*) echo "Usage: $0 start|stop"; exit 1;;
esac
