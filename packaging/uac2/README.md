# pi-dante's USB audio modules

The kernel's UAC2 gadget (`usb_f_uac2` and `u_audio`) with `pidante-uac2.patch` applied. The
sources are `drivers/usb/gadget/function/f_uac2.c`, `u_audio.c`, `u_audio.h` and `u_uac2.h` from
raspberrypi/linux at `0b41724521c9adf5399409d02aece6c1df0a4432` (kernel 6.18.60+rpt).

## One clock

The stock gadget declares one clock for playback and another for capture. macOS then shows two
devices ("Playback Inactive" and "Capture Inactive"), and Windows' driver supports "one single
clock source only". With the patch:

- when both directions are on, playback and capture share one clock;
- the streaming interface names use `function_name` instead of the fixed
  "Playback/Capture Active/Inactive" strings.

## 64 channels

The stock gadget takes channels as a mask of the 27 speaker positions UAC2 defines, and at most
1024 bytes per microframe. 64 channels of 32 bits at 48 kHz need 64 × 4 × 7 = 1792 bytes (6
frames per microframe, plus one of margin). With the patch:

- `p_channels` and `c_channels` give a plain count (up to 255) of channels without a speaker
  position (`bmChannelConfig` 0); 0 keeps the mask;
- on high speed, more than 1024 bytes go in 2 or 3 transactions per microframe (USB 2.0 section
  5.9.2, high-bandwidth endpoints), up to 3072 bytes: 109 channels of 32 bits;
- `u_audio` sizes its requests and buffers for all the transactions of a microframe, and its ALSA
  buffer holds 1 MiB (4096 frames of 64 channels);
- mute and volume controls are refused past 61 channels: their descriptor would pass 255 bytes;
- when nothing fits one transaction, `bInterval` is 1, not 0: upstream ends its search at 0,
  which is invalid for isochronous endpoints, and macOS then ignores the card.

The Pi 5's USB controller (dwc2) supports this: it uses buffer DMA (`GAHBCFG` 0x31), not
descriptor DMA (`GHWCFG4` bit 30 is 0), the mode in which Linux refuses high-bandwidth
isochronous OUT. Its FIFOs (`dtoverlay=dwc2`) are 512 words for each IN endpoint, more than
1792 bytes, and 558 words for everything received.

Changing `u_audio` changes its interface: while this module is installed, the stock
`usb_f_uac1` (UAC1 gadget) does not load.

## Install

The .deb installs it with DKMS when `dkms` and the kernel headers are present, so it is rebuilt
for new kernels. If the build fails, the stock modules stay in use: the card shows up as two
devices again, with up to 27 channels each way.

GPL-2.0-or-later, like the kernel files it comes from.
