# pi-dante

Turn a Raspberry Pi 5 into a USB audio interface for audio-over-IP networks, compatible with part of the Dante protocol.

> **Unofficial and experimental.** Not made, approved or endorsed by Audinate. Dante is a trademark of Audinate. Do not rely on this where an audio dropout matters.

## Status

| Feature | State |
|---|---|
| Network audio engine, 2x2 at 48 kHz | Tested between two instances with a simulated clock |
| Audio with real Dante hardware and PTP | Not tested with this engine yet |
| PTPv1 clock (follower) | Same daemon as before, now built into `pi-dante` |
| USB Audio Class 2 bridge | Written, not tested yet, not part of the package |
| HTTP API and web UI | Planned |

## Requirements

- Raspberry Pi 5, Raspberry Pi OS Lite (64-bit, Debian 13)
- A PTPv1 clock leader on the network, such as a hardware Dante device

## Install

Download `pi-dante_arm64.deb` from the [releases](https://github.com/PabloReca/pi-dante/releases), then:

```sh
sudo apt install ./pi-dante_arm64.deb
```

This starts two services: `pi-dante-clock` and `pi-dante-audio`. Settings are in `/etc/pi-dante`.

## Build

```sh
sudo apt install build-essential pkg-config libasound2-dev
cargo build --release --locked -p pi-dante
```

## Documentation

- [Architecture](docs/architecture.md)
- [Upstream sources](docs/upstream.md)
- [Credits](CREDITS.md)

## License

[GPL-3.0-or-later](LICENSE). Third-party crates keep their own licenses; see [CREDITS.md](CREDITS.md).
