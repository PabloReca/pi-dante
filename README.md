# pi-dante

Turn a Raspberry Pi 5 into a USB audio interface for audio-over-IP networks, compatible with part of the Dante protocol.

> **Unofficial and experimental.** Not made, approved or endorsed by Audinate. Dante is a trademark of Audinate. Do not rely on this where an audio dropout matters.

## Status

| Feature | State |
|---|---|
| Network audio, 2x2 at 48 kHz | Tested between two instances with a simulated clock |
| USB audio, following the computer's clock | Tested with a virtual sound card, also 100 ppm off |
| PTPv1 clock (leader, for tests) | Tested against our own follower |
| Web UI and API | Tested in a browser and end to end |
| PTPv1 clock (follower) | Starts and waits for a leader; not tested with one yet in this version |
| USB-C to a Mac, Pi on PoE | Shows up as one sound card at 480 Mbit/s; audio not tested yet |
| Real Dante hardware, Windows, long runs | **Not tested yet** |

## Requirements

- Raspberry Pi 5, Raspberry Pi OS Lite (64-bit, Debian 13)
- A PTPv1 clock leader on the network, such as a hardware Dante device

## Install

Download `pi-dante_arm64.deb` from the [releases](https://github.com/PabloReca/pi-dante/releases), then:

```sh
sudo apt install ./pi-dante_arm64.deb
```

This starts `pi-dante-clock`, `pi-dante-audio` and `pi-dante-web`. Settings are in `/etc/pi-dante`.

Open `http://<address of the Pi>/`. It is read only until you set a password:

```sh
sudo pi-dante set-password
```

The web interface uses plain HTTP. Use it only on a network you trust.

### USB

```sh
sudo pi-dante usb enable    # edits config.txt and keeps a backup
sudo reboot
```

Then choose the USB mode in the web interface and connect the USB-C port to the computer. `sudo pi-dante usb disable` undoes it.

The card shows up as one device named "pi-dante". That needs the one-clock kernel module the package builds with DKMS (`sudo apt install dkms linux-headers-rpi-2712` first, see `packaging/uac2`); without it the computer shows two devices.

**Power:** on PoE, the Pi 5 puts its 5 V on the USB-C port. A USB cable then joins two 5 V supplies, and a Mac did not connect at all. It worked only after removing the protection MOSFET marked G73 next to the USB-C port, which cuts that path (the Pi can then no longer be powered over USB-C). That is a board modification at your own risk.

### Without a clock leader

Software such as Dante Virtual Soundcard needs a leader. For tests, the Pi can be one:

```sh
sudo systemctl start pi-dante-leader
```

It stops when it hears another leader, and it does not start at boot. Do not use it on a network with real equipment.

## Build

```sh
sudo apt install build-essential pkg-config libasound2-dev
(cd crates/web/ui && npm ci && npm run build)
cargo build --release --locked -p pi-dante
```

## Documentation

- [Architecture](docs/architecture.md)
- [Upstream sources](docs/upstream.md)
- [Credits](CREDITS.md)

## License

[GPL-3.0-or-later](LICENSE). Third-party crates keep their own licenses; see [CREDITS.md](CREDITS.md).
