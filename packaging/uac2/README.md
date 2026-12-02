# usb_f_uac2 with one clock

The kernel's UAC2 gadget declares one clock for playback and another for capture.
macOS then shows two devices ("Playback Inactive" and "Capture Inactive"), and
Windows' driver supports "one single clock source only".

This is `drivers/usb/gadget/function/f_uac2.c` from raspberrypi/linux at
`0b41724521c9adf5399409d02aece6c1df0a4432` (kernel 6.18.60+rpt) with
`pidante-uac2.patch` applied:

- when both directions are on, playback and capture share one clock;
- the streaming interface names use `function_name` instead of the fixed
  "Playback/Capture Active/Inactive" strings.

The .deb installs it with DKMS when `dkms` and the kernel headers are present,
so it is rebuilt for new kernels. If the build fails, the stock module stays in
use and the card shows up as two devices again.

GPL-2.0-or-later, like the kernel file it comes from.
