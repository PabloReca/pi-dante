# <img src="crates/web/ui/public/icon.svg" alt="" width="40" valign="middle"> pi-dante

Turn a Raspberry Pi 5 into a USB audio interface for audio-over-IP networks, compatible with part of the Dante protocol.

> **Unofficial and experimental.** Not made, approved or endorsed by Audinate. Dante is a trademark of Audinate. Do not rely on this where an audio dropout matters.

## Status

| Feature | State |
|---|---|
| With Dante hardware (Behringer WING, Klark Teknik DN30R, Dante Virtual Soundcard) | Follows the WING's clock from boot, receives its 64 channels, shows up in Dante Controller 4.18 as "Follower" |
| USB audio, following the computer's clock | 64x64 with a Mac and with Windows 11 (WASAPI): every channel at its level and in order; 30 minutes 64x64 both ways at once on Windows: no xruns, no resyncs, no cuts |
| Network audio, 0 to 64 channels each way at 48 kHz | 64 channels from the WING to the Pi and on to Windows over USB, no cuts |
| PTPv1 clock: leads while no other device does | Leads on a network without a leader and Dante Virtual Soundcard follows it; handing over to a real leader not tested yet |
| Web UI and API: oscillator on all outputs or one, meters, observability charts and logs (last hour) | Tested in a browser and end to end |
| Monitor mode: listen to one or two channels (inputs or outputs) in the browser, 24 bits | Tested end to end in Chromium over plain HTTP, with simulated devices: the main audio is unchanged while someone listens; not yet on a Pi |
| USB-C to a computer | A Mac (Pi on PoE) and Windows 11 Pro, at 480 Mbit/s |
| ASIO4ALL (Windows) | 64x64 in one ASIO stream for 2 minutes: every channel at its level, no xruns, no cuts (about 48 ms each way with ASIO4ALL's default buffer) |

## Pending

- **Handing the clock over to a real Dante leader.** pi-dante leads when nobody else does and steps back for a better leader; tested with Dante Virtual Soundcard and between two Pis, not with Dante hardware.
- **Statime's `test_software_timestamping`** fails on kernel 7.2 (Podman's VM) over loopback; the clock works on the Pi's 6.18. Check on newer kernels.
- **Major updates of vendored crates** (Inferno, Searchfire): rand 0.10, interprocess 2, binary_serde 2, thiserror 2, trust-dns to hickory.
- **Monitor mode on a Pi.** Measure on the Pi with USB 64x64 for 30 minutes, with and without someone listening: dropouts, resyncs, transmit lag, and how often the monitor reads late (on inputs the USB playback takes the audio about 5 ms after the clock). `PI_IP=<address> tools/netdebug/monitor_on_pi.py 30` does it through the web.
- **Latency over USB on Windows and Mac.** Measure it on both (end to end and, if possible, per stage), then lower it if possible. The only figure so far is about 48 ms each way with ASIO4ALL's default buffer; Mac is not measured.

## Hardware

What it is being built and tried on:

- Raspberry Pi 5
- Waveshare PoE HAT (exact model not identified): power and network over one cable
- **Board modification:** the MOSFET marked G73, next to the USB-C port, is removed (desoldered, nothing bridged in its place). It is only needed to connect USB-C to a computer while the Pi is on PoE, see [Power](#power)

## Requirements

- Raspberry Pi 5, Raspberry Pi OS Lite (64-bit, Debian 13)
- Ideally a hardware Dante device as clock leader. Without one, the Pi gives the clock itself.

## Install

Download `pi-dante_arm64.deb` from the [releases](https://github.com/PabloReca/pi-dante/releases), then:

```sh
sudo apt install ./pi-dante_arm64.deb
```

This starts `pi-dante`, one service with the network clock, audio and web inside (and the USB sound card when enabled). Settings are in `/etc/pi-dante`.

```sh
systemctl status pi-dante          # running?
sudo systemctl restart pi-dante    # restart everything
journalctl -u 'pi-dante*' -f       # logs, also in the web under Observability
```

Open `http://<address of the Pi>/`. It is read only until you set a password:

```sh
sudo pi-dante set-password
```

The web interface uses plain HTTP. Use it only on a network you trust.

### Monitor mode

In the Tools tab, the **Monitor** card plays one channel (mono) or two (left and right) of the inputs or outputs in the browser, after logging in. On a computer connected by cable it is about 60–80 ms behind; 1.2 Mbit/s for one channel and 2.4 for two (24 bits). Chrome, Edge and Firefox; not Safari.

- One listener at a time. If someone is listening, the card says who (browser and address) and since when, and **Take control** moves it to you at once; the other browser is told who took it.
- Listening never holds up the audio: what the browser or the network cannot take is dropped, and the card warns about the bandwidth.
- **Max. latency** (200 ms by default, kept by each browser) is the most delay allowed on pi-dante's side: half the network round trip, the buffer and one block. It stops by itself and stays grey until **Try again** when the network does not fit in it, or the delay stays over it for 3 s. From home through Tailscale (round trips of about 100 ms) set 400 ms or more. The delay of the computer's own output (Bluetooth headphones, for example) is shown but does not count.
- The audio travels unencrypted, like Dante itself.

### USB

```sh
sudo pi-dante usb enable    # edits config.txt and keeps a backup
sudo reboot
```

Then connect the USB-C port to the computer: the Pi bridges it to the network. The oscillator (web, Tools tab) sends a test tone instead, to all outputs or a single one, at -60 to 0 dBFS (-9 by default); changes take effect at once. `sudo pi-dante usb disable` undoes it.

The card shows up as one device named "pi-dante". That needs the one-clock kernel module the package builds with DKMS (`sudo apt install dkms linux-headers-rpi-2712` first, see `packaging/uac2`); without it the computer shows two devices, with up to 27 channels each way.

#### Power

On PoE, the Pi 5 puts its 5 V on the USB-C port. A USB cable then joins two 5 V supplies, and a Mac did not connect at all. It worked only after removing the protection MOSFET marked G73 next to the USB-C port, which cuts that path (the Pi can then no longer be powered over USB-C). With it removed, a Mac connected directly while the Pi was on PoE. That is a board modification at your own risk.

### Clock leader

The Pi follows the network clock. If no device gives a clock for 15 seconds, the Pi gives it, so software such as Dante Virtual Soundcard still works. It hands the clock over as soon as a real device leads, since it announces itself as a poor clock; choose the leader in Dante Controller on that device. Between two pi-dante, the one with the lower MAC address leads.

Its clock uses software timestamps: fine for software devices, not as good as a hardware leader.

## Build

```sh
sudo apt install build-essential pkg-config libasound2-dev
(cd crates/web/ui && pnpm install --frozen-lockfile && pnpm build)
cargo build --release --locked -p pi-dante
```

## Documentation

- [Architecture](docs/architecture.md)
- [Upstream sources](docs/upstream.md)
- [Credits](CREDITS.md)

## License

[GPL-3.0-or-later](LICENSE). Third-party crates keep their own licenses; see [CREDITS.md](CREDITS.md).
