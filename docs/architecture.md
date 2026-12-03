# Architecture

```
PTP leader --PTPv1--> pi-dante clock --/tmp/ptp-usrvclock--> pi-dante audio <--> audio network
                                                                  |
                                                          local audio device (USB)
```

One binary with a subcommand for each service, so one can fail without stopping the other:

- **`pi-dante clock`** follows the network clock (Statime) and exports it over a Unix socket.
- **`pi-dante audio`** runs Inferno in-process. Network audio stays up while the local device comes and goes.

- **`pi-dante web`** serves the UI and API. It runs without privileges and only talks to the others over sockets in `/run/pi-dante`.
- **`pi-dante clock --auto-lead`** follows the network clock and, after 15 s without a leader, runs **`pi-dante lead`** instead: it gives a PTPv1 clock and stops when a better leader appears (any real device, or a pi-dante with a lower MAC address).
- **`pi-dante usb`** creates the USB sound card and switches the port to peripheral mode.

Reading the state is open; changes need the password. Sources are saved by Inferno. Channel counts chosen in the web are saved in `/var/lib/pi-dante` and win over `audio.toml`. The oscillator switch takes effect at once and is not kept across restarts.

The local device and the network have different clocks. `crates/audio/engine` measures the drift and resamples to follow it. It does no I/O, so it is tested by simulation.

Inferno reads transmit audio exactly at the media clock and ignores its own transmit latency, so audio is written 10 ms ahead of it.

## Layout

| Path | Contents |
|---|---|
| `crates/audio/pi-dante` | The program |
| `crates/audio/engine` | Bridge between the local and network clocks |
| `crates/audio` (others) | Inferno and dependencies |
| `crates/clock` | Statime and dependencies |
| `crates/control` | Messages between the services |
| `crates/web` | API, system metrics and the Svelte UI |
| `packaging` | Debian package, services and settings |
| `tools/e2e` | End-to-end tests, also run by CI |
| `tools/netdebug` | Network diagnostics; some need `PI_IP=<address of the Pi>` |
