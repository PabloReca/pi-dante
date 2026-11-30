# Architecture

```
PTP leader --PTPv1--> pi-dante clock --/tmp/ptp-usrvclock--> pi-dante audio <--> audio network
                                                                  |
                                                          local audio device (USB)
```

One binary with a subcommand for each service, so one can fail without stopping the other:

- **`pi-dante clock`** follows the network clock (Statime) and exports it over a Unix socket.
- **`pi-dante audio`** runs Inferno in-process. Network audio stays up while the local device comes and goes.

The local device and the network have different clocks. `crates/audio/engine` measures the drift and resamples to follow it. It does no I/O, so it is tested by simulation.

Inferno reads transmit audio exactly at the media clock and ignores its own transmit latency, so audio is written 10 ms ahead of it.

## Layout

| Path | Contents |
|---|---|
| `crates/audio/pi-dante` | The program |
| `crates/audio/engine` | Bridge between the local and network clocks |
| `crates/audio` (others) | Inferno and dependencies |
| `crates/clock` | Statime and dependencies |
| `packaging` | Debian package, services and settings |
| `tools/e2e` | End-to-end tests, also run by CI |
| `tools/netdebug` | Network diagnostics; some need `PI_IP=<address of the Pi>` |
