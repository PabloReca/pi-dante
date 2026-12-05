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

## Monitor mode

Listening in the browser must never hold up the audio, so every step drops instead of waiting:

```
rings --peek--> monitor thread --try_send, 8 blocks--> monitor.sock --> web --WebSocket, 30 blocks unacknowledged--> browser
```

- The `monitor` thread (`crates/audio/pi-dante/src/monitor.rs`, normal priority, asleep while nobody listens) reads the chosen channels up to the media clock every millisecond with `MediaRing::peek`, which leaves the audio for the others. The USB playback takes received audio about 5 ms after the clock, so a block read later than 4 ms is marked late; one far behind jumps to the present and marks the gap (`crates/audio/engine/src/tap.rs`).
- Blocks are 10 ms, 24 bits. When the web does not read, the queue of 8 blocks is full and blocks are dropped and counted (`monitor` in the status). The format is in `crates/control/src/monitor.rs`.
- The web (`crates/web/src/monitor.rs`) passes frames to the browser and drops them while 30 are unacknowledged, so a slow network loses audio instead of adding delay. It answers pings, closes when the session ends, and checks the Origin header.
- The page is plain HTTP, where browsers have no AudioWorklet, so the browser (`crates/web/ui/src/listen.ts`) schedules each block as an AudioBufferSourceNode right after the previous one, about 50 ms ahead, and follows the clock difference with a resampler that changes the speed by 0.05% at most.
- One listener at a time: a new one replaces the old, which gets a `taken` event with who and when.

## Layout

| Path | Contents |
|---|---|
| `crates/audio/pi-dante` | The program |
| `crates/audio/engine` | Bridge between the local and network clocks |
| `crates/audio` (others) | Inferno and dependencies |
| `crates/clock` | Statime and dependencies |
| `crates/control` | Messages between the services |
| `crates/web` | API, system metrics, monitor WebSocket and the Svelte UI |
| `packaging` | Debian package, services and settings |
| `tools/e2e` | End-to-end tests, also run by CI; `browser` runs the UI against the real binaries in Chromium |
| `tools/netdebug` | Network diagnostics; some need `PI_IP=<address of the Pi>` |
