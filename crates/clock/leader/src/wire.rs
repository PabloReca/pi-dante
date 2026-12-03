//! IEEE 1588-2002 (PTPv1) messages.

pub const SYNC: u8 = 0;
pub const DELAY_REQ: u8 = 1;
pub const FOLLOW_UP: u8 = 2;
pub const DELAY_RESP: u8 = 3;

pub const SYNC_LEN: usize = 124;
pub const FOLLOW_UP_LEN: usize = 52;
pub const DELAY_RESP_LEN: usize = 60;
const HEADER: usize = 40;
const PORT: u16 = 1;
/// Four Sync messages per second.
pub const LOG_SYNC_INTERVAL: i8 = -2;
/// "Uncalibrated local oscillator", the usual stratum of audio devices.
const STRATUM: u8 = 4;
/// Deliberately poor, so that real devices look better.
const VARIANCE: i16 = i16::MIN + 1;

pub type Mac = [u8; 6];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timestamp {
    pub seconds: u32,
    pub nanos: u32,
}

impl Timestamp {
    pub fn from_ns(ns: u64) -> Self {
        Self {
            seconds: (ns / 1_000_000_000) as u32,
            nanos: (ns % 1_000_000_000) as u32,
        }
    }

    fn put(&self, b: &mut [u8]) {
        b[..4].copy_from_slice(&self.seconds.to_be_bytes());
        b[4..8].copy_from_slice(&self.nanos.to_be_bytes());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub control: u8,
    pub mac: Mac,
    pub port: u16,
    pub sequence: u16,
}

/// Header of a PTPv1 message in the default subdomain.
pub fn parse(b: &[u8]) -> Option<Header> {
    if b.len() < HEADER || b[..2] != [0, 1] || &b[4..9] != b"_DFLT" || b[9..20].iter().any(|x| *x != 0) {
        return None;
    }
    let len = match b[32] {
        SYNC | DELAY_REQ => SYNC_LEN,
        FOLLOW_UP => FOLLOW_UP_LEN,
        DELAY_RESP => DELAY_RESP_LEN,
        _ => return None,
    };
    (b.len() >= len).then(|| Header {
        control: b[32],
        mac: b[22..28].try_into().unwrap(),
        port: u16::from_be_bytes([b[28], b[29]]),
        sequence: u16::from_be_bytes([b[30], b[31]]),
    })
}

fn message<const N: usize>(control: u8, mac: Mac, sequence: u16) -> [u8; N] {
    let mut b = [0u8; N];
    b[1] = 1; // version
    b[3] = 1; // network version
    b[4..9].copy_from_slice(b"_DFLT");
    b[20] = if control == SYNC { 1 } else { 2 }; // event or general
    b[21] = 1; // Ethernet
    b[22..28].copy_from_slice(&mac);
    b[28..30].copy_from_slice(&PORT.to_be_bytes());
    b[30..32].copy_from_slice(&sequence.to_be_bytes());
    b[32] = control;
    if control == SYNC {
        b[35] = 1 << 3; // a Follow_Up with the exact time comes next
    }
    b
}

/// Whether a Sync comes from another pi-dante: same stratum and the same deliberately poor variance.
pub fn sync_from_pi_dante(b: &[u8]) -> bool {
    b.len() >= SYNC_LEN && b[HEADER + 27] == STRATUM && b[HEADER + 34..HEADER + 36] == VARIANCE.to_be_bytes()
}

/// Whether to stop leading on hearing `peer`. Real devices always win; between two pi-dante
/// the lower MAC address leads, so they do not take turns forever.
pub fn yield_to(own: Mac, peer: Mac, peer_is_pi_dante: bool) -> bool {
    !peer_is_pi_dante || peer < own
}

pub fn sync(mac: Mac, sequence: u16, t: Timestamp) -> [u8; SYNC_LEN] {
    let mut m = message::<SYNC_LEN>(SYNC, mac, sequence);
    let b = &mut m[HEADER..];
    t.put(b);
    // Grandmaster: ourselves.
    b[13] = 1;
    b[14..20].copy_from_slice(&mac);
    b[20..22].copy_from_slice(&PORT.to_be_bytes());
    b[22..24].copy_from_slice(&sequence.to_be_bytes());
    b[27] = STRATUM;
    b[28..32].copy_from_slice(b"DFLT");
    b[34..36].copy_from_slice(&VARIANCE.to_be_bytes());
    b[43] = LOG_SYNC_INTERVAL as u8;
    b[46..48].copy_from_slice(&VARIANCE.to_be_bytes());
    b[55] = STRATUM;
    b[56..60].copy_from_slice(b"DFLT");
    // Parent: ourselves.
    b[61] = 1;
    b[62..68].copy_from_slice(&mac);
    b[70..72].copy_from_slice(&PORT.to_be_bytes());
    m
}

pub fn follow_up(mac: Mac, sequence: u16, sync_sequence: u16, t: Timestamp) -> [u8; FOLLOW_UP_LEN] {
    let mut m = message::<FOLLOW_UP_LEN>(FOLLOW_UP, mac, sequence);
    m[HEADER + 2..HEADER + 4].copy_from_slice(&sync_sequence.to_be_bytes());
    t.put(&mut m[HEADER + 4..]);
    m
}

pub fn delay_resp(mac: Mac, sequence: u16, request: &Header, received: Timestamp) -> [u8; DELAY_RESP_LEN] {
    let mut m = message::<DELAY_RESP_LEN>(DELAY_RESP, mac, sequence);
    let b = &mut m[HEADER..];
    received.put(b);
    b[9] = 1;
    b[10..16].copy_from_slice(&request.mac);
    b[16..18].copy_from_slice(&request.port.to_be_bytes());
    b[18..20].copy_from_slice(&request.sequence.to_be_bytes());
    m
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: Mac = [1, 2, 3, 4, 5, 6];

    #[test]
    fn recognises_another_pi_dante() {
        let m = sync(ME, 1, Timestamp::from_ns(0));
        assert!(sync_from_pi_dante(&m));
        let mut real = m;
        real[HEADER + 34..HEADER + 36].copy_from_slice(&(-4000i16).to_be_bytes());
        assert!(!sync_from_pi_dante(&real));
        assert!(yield_to(ME, [9; 6], false), "a real device always wins");
        assert!(yield_to(ME, [0; 6], true) && !yield_to(ME, [9; 6], true), "the lower address leads");
    }

    #[test]
    fn messages_parse_back() {
        let t = Timestamp::from_ns(7_000_000_009);
        for (m, control) in [(sync(ME, 5, t).to_vec(), SYNC), (follow_up(ME, 5, 5, t).to_vec(), FOLLOW_UP)] {
            assert_eq!(
                parse(&m),
                Some(Header {
                    control,
                    mac: ME,
                    port: 1,
                    sequence: 5
                })
            );
        }
    }

    #[test]
    fn timestamps_and_references() {
        let t = Timestamp::from_ns(7_000_000_009);
        let f = follow_up(ME, 9, 300, t);
        assert_eq!(f[42..52], [1, 44, 0, 0, 0, 7, 0, 0, 0, 9]);
        let req = Header {
            control: DELAY_REQ,
            mac: [9; 6],
            port: 2,
            sequence: 0x0304,
        };
        let r = delay_resp(ME, 1, &req, t);
        assert_eq!(r[40..48], [0, 0, 0, 7, 0, 0, 0, 9]);
        assert_eq!(r[50..60], [9, 9, 9, 9, 9, 9, 0, 2, 3, 4]);
    }

    #[test]
    fn ignores_everything_else() {
        let good = sync(ME, 1, Timestamp::from_ns(0));
        assert!(parse(&good).is_some());
        assert!(parse(&good[..100]).is_none());
        for (i, v) in [(1, 2), (5, b'X'), (12, 1), (32, 4)] {
            let mut bad = good;
            bad[i] = v;
            assert!(parse(&bad).is_none(), "byte {i}");
        }
    }
}
