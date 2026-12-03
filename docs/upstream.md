# Upstream sources

Imported on 2026-11-30 as plain source, with no submodules or subtrees. This project maintains its own copy.

| Path | Source | Commit |
|---|---|---|
| `crates/audio/inferno-aoip` | https://github.com/teodly/inferno | `9767558e0905c9e9c960f5a60e050fbdc38300b7` |
| `crates/audio/alsa-sys-all` | https://gitlab.com/lumifaza/alsa-sys-all | `83324fc89b831f3da107e6d704bc7149f08b4e0f` |
| `crates/audio/searchfire` | https://gitlab.com/lumifaza/searchfire | `ccb19023aaaae6e5cc7e812e32453e106814ea0c` |
| `crates/clock/usrvclock` | https://gitlab.com/lumifaza/usrvclock-rs | `7d847750d5ddbe969d34dbc5875a03b95c2ce16e` |
| `crates/clock/{statime,statime-linux}` | https://github.com/teodly/statime | `244f20a56c173b1881f2e5e83652bb8b8209b2ab` |
| `crates/clock/clock-steering` | https://github.com/teodly/clock-steering | `7335adfbe18f7a4776b451b23ee503983fb24a3c` |
| `crates/clock/timestamped-socket` | https://github.com/teodly/timestamped-socket | `beb690d7735d3bfea0e77fad771910cb1522054d` |

## Local changes

- One Cargo workspace and lockfile instead of one per upstream project.
- `statime-linux` uses the bundled `usrvclock` 0.2.0 instead of 0.1.1 from git. Both speak protocol version 1.0.
- Unused files removed: STM32 port, fuzzing, validation captures, upstream packaging, CI and docs.
- `usrvclock`: the `now_computations` test no longer depends on how precisely `sleep` wakes up.
- `usrvclock`: the async client reconnects when the server is restarted.
- `statime-linux`: `main.rs` split into `daemon.rs`, so the daemon can run inside `pi-dante`.
- `inferno-aoip`: `DeviceServer::subscription` added, to read the state of a receive channel.
- Removed what pi-dante does not build or ship: Inferno's `alsa-plugin` and `inferno2pipe`, the `statime` and `statime-metrics-exporter` programs (and the metrics formatting), examples, unused dependencies, and unused imports and dead code reported by the compiler.
