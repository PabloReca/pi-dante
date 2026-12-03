# Changelog

## 0.5.0

- One service, `pi-dante`, starts, stops and restarts the clock, audio, web and USB card (upgrading from 0.4 moves the old enablements).
- No more modes or loopback: the USB card is always bridged, and the oscillator plays on all outputs or one at once, with no restart, while the others keep the computer's audio.
- The packaged `audio.toml` used to set `mode = "loopback"`, so installed Pis echoed instead of bridging USB; it now names the USB card.
- Dante Controller shows the channels again (0.4.0 reported every transmit channel as renamed).
- Oscillator level typed in the web, -60 to 0 dBFS, -9 by default (was -20).
- Web: Inputs and Outputs as labels, no Outputs card on the Audio tab, no focus outline on typing boxes.
- Monitoring: dropouts and resyncs as bars of new events; every processor core is drawn; the history is asked for every 2 s instead of nonstop.
- Removed vendored code that is not built or shipped.
- Upgrading the kernel and pi-dante together no longer leaves the new kernel without the one-clock USB module.
- The web shows the package's version, and a clock state while it listens before leading.
- Logs as JSON lines; the Monitoring tab shows them with filters.
- Web: white and red, new logo, console-style meters (IEC scale, peak hold, clip), tabs that do not jump, neutral chart colours.
- CI: rustfmt, clippy, every test, Ubuntu 26.04, Rust cache, USB tests in parallel; pnpm instead of npm; builds in Podman (`tools/build`).
