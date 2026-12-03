# Changelog

## 0.5.0

- One service, `pi-dante`, starts, stops and restarts the clock, audio, web and USB card (upgrading from 0.4 moves the old enablements).
- No more modes or loopback: the USB card is always bridged, and the oscillator plays on all or chosen outputs at once, with no restart, while the others keep the computer's audio.
- The packaged `audio.toml` used to set `mode = "loopback"`, so installed Pis echoed instead of bridging USB; it now names the USB card.
- Dante Controller shows the channels again (0.4.0 reported every transmit channel as renamed).
- Logs as JSON lines; the Monitoring tab shows them with filters.
- Web: white and red, new logo, console-style meters (IEC scale, peak hold, clip), tabs that do not jump, neutral chart colours.
- CI: rustfmt, clippy, every test, Ubuntu 26.04, Rust cache, USB tests in parallel; pnpm instead of npm; builds in Podman (`tools/build`).
