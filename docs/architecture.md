# Architecture

```
PTP leader --PTPv1--> statime --/tmp/ptp-usrvclock--> inferno <--> audio network
                                                        |
                                                   ALSA plugin
                                                        |
                                          alsaloop <--> USB gadget (UAC2) <--> computer
```

- **statime** follows the network clock and exports it over a Unix socket.
- **inferno** sends and receives network audio against that clock.
- **alsa-plugin** exposes Inferno as an ALSA device.
- **alsaloop** bridges that device to the USB gadget and resamples between the two clocks. It will be replaced by our own daemon.

## Layout

| Path | Contents |
|---|---|
| `crates/audio` | Network audio: Inferno, its ALSA plugin and dependencies |
| `crates/clock` | PTP clock: Statime and dependencies |
| `deploy` | systemd units, configuration and scripts for the Pi |
| `tools/netdebug` | Network diagnostics; some need `PI_IP=<address of the Pi>` |
