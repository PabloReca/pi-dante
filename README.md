# pi-dante

Turn a Raspberry Pi 5 into a USB audio interface for audio-over-IP networks, compatible with part of the Dante protocol.

> **Unofficial and experimental.** Not made, approved or endorsed by Audinate. Dante is a trademark of Audinate. Do not rely on this where an audio dropout matters.

## Status

| Feature | State |
|---|---|
| 2x2 network audio at 48 kHz | Works, tested with a DA22TR |
| PTPv1 clock (follower) | Works |
| USB Audio Class 2 bridge | Written, not tested yet |
| Own audio daemon (replacing `alsaloop`) | Planned |
| HTTP API and web UI | Planned |
| Installable package / SD image | Planned |

## Requirements

- Raspberry Pi 5, Raspberry Pi OS Lite (64-bit, Debian 13)
- A PTPv1 clock leader on the network, such as a hardware Dante device
- For USB: the USB-C port in peripheral mode, set with `dtoverlay=dwc2,dr_mode=peripheral`

## Build

```sh
sudo apt install build-essential pkg-config libasound2-dev
cargo build --release --locked
```

## Documentation

- [Architecture](docs/architecture.md)
- [Upstream sources](docs/upstream.md)
- [Credits](CREDITS.md)

## License

[GPL-3.0-or-later](LICENSE). Third-party crates keep their own licenses; see [CREDITS.md](CREDITS.md).
