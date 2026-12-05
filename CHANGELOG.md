# Changelog

## 0.7.2

- Monitor: a maximum latency set in the card (100 to 1000 ms, 200 by default), kept by each browser. The network test checks that half the round trip, the buffer and a block fit in it, instead of a fixed 10 ms, so it also works through Tailscale from home with a higher maximum. On a network that varies the buffer starts larger, and it may grow after dropouts up to what the maximum allows.
- Meters: while the tab is shown they ask only for the levels, ten times a second, without waiting for the previous answer, so they move smoothly also through a slow link (they used to update about twice a second from home).

## 0.7.1

- Tools comes before Observability in the tabs.
- Monitor: after a dropout the buffer grows by 20 ms, and now comes back by 10 ms every 30 s without one (it used to stay larger until the end).

## 0.7.0

- Tabs: Settings (channels and audio; was Audio), Meters, Tools (the oscillator and the monitor) and Observability (was Monitoring, so it is not confused with monitor mode). On a phone the tabs take two rows when they do not fit.
- Monitor mode: listen in the browser to one channel (mono) or two (left and right), inputs or outputs, 24 bits, about 80 ms behind on a cable. Needs the password. One listener at a time; anyone logged in can take control, and the other one is told who and when. Not in Safari.
- Listening never holds up the audio: blocks the browser or the network cannot take are dropped (counted, and warned about as "not enough bandwidth"). It stops by itself when the network is too slow (95% of round trips over 10 ms) or the delay on pi-dante's side stays over 200 ms for 3 s.

## 0.6.1

- Web: levels below -60 dBFS (a WING sends about -100 dBFS of noise on unused inputs) broke the page, which stopped updating; the channel counts next to Apply stayed empty.
- Releases are normal releases, no longer pre-releases.

## 0.6.0

- USB sound card with up to 64 channels each way (was 27): pi-dante's kernel module takes a channel count and sends more than 1024 bytes per microframe in 2 or 3 transactions. It now also builds `u_audio`; while it is installed the stock UAC1 gadget does not load.
- The kernel wrote `bInterval` 0, which computers refuse, when the audio did not fit one transaction per microframe.
- The USB sound card has no mute or volume controls: they did not fit 64 channels, and pi-dante never applied them.
- Dante Controller shows the Pi's clock role ("Follower", "Leader") instead of N/A, and no longer offers "Enable Sync To External", which the Pi cannot do.
- Dante device id from the MAC address, like Dante hardware (it came from the IP address); saved subscriptions are moved over.
- Answers Dante Controller 4.18's 0x2204 query, and reports the real link speed (it said 0).
- network-audio-controller (netaudio) can list and route pi-dante: receive channels 16 to a page, and the transmit names page padded like Dante Virtual Soundcard.
- At boot the audio waits for the network address instead of crashing once.
- The clock log no longer writes a line for every measurement and every other device's DelayReq.
- Tested with a Behringer WING and Klark Teknik DN30R, and with Windows 11 over USB (WASAPI for 30 minutes, ASIO4ALL), 64x64.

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
