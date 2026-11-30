//! Stand-in for the PTP daemon: exports CLOCK_MONOTONIC as the media clock. For tests only.

use std::time::Duration;

fn main() {
    let path = std::env::args().nth(1).expect("usage: fake_clock <socket>");
    let mut server = usrvclock::Server::new(path.into()).expect("cannot create the clock socket");
    let overlay = usrvclock::ClockOverlay { clock_id: libc::CLOCK_MONOTONIC as i64, last_sync: 0, shift: 0, freq_scale: 0.0 };
    loop {
        server.send(overlay);
        std::thread::sleep(Duration::from_millis(100));
    }
}
