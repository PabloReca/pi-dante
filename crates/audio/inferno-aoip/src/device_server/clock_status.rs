//! What Dante Controller's Clock Status tab shows for this device.

/// This device's part in the network clock (PTPv1, primary interface, multicast).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockRole {
  /// Following `leader`, a PTPv1 clock identity (MAC address and two zero bytes).
  Follower { leader: [u8; 8] },
  /// Has found a leader but is not locked to it yet.
  Uncalibrated { leader: [u8; 8] },
  /// Giving the clock.
  Leader,
  /// Looking for a leader.
  Listening,
}

/// Reply to the clock status request (0x0021), without the 32-byte header. The layout is a
/// Dante Ultimo device's; only the fields below are filled in, the rest is copied as is.
/// Ports are listed as PTPv1 primary multicast (the one this device uses), PTPv2 secondary and
/// PTPv2 primary multicast, the last two disabled.
pub fn clock_stats(mac: [u8; 6], freq_offset: i32, role: ClockRole) -> Vec<u8> {
  let own = [mac[0], mac[1], mac[2], mac[3], mac[4], mac[5], 0, 0];
  let (leader, state) = match role {
    ClockRole::Follower { leader } => (leader, 9u16),
    ClockRole::Uncalibrated { leader } => (leader, 8),
    ClockRole::Leader => (own, 6),
    ClockRole::Listening => (own, 4),
  };
  let mut b = hex::decode(TEMPLATE).expect("template is hex");
  b[8..12].copy_from_slice(&freq_offset.to_be_bytes());
  b[12..18].copy_from_slice(&mac);
  b[20..28].copy_from_slice(&leader);
  b[28..36].copy_from_slice(&leader);
  b[40..42].copy_from_slice(&state.to_be_bytes());
  b[108..110].copy_from_slice(&state.to_be_bytes());
  b[152..160].copy_from_slice(&eui64(own));
  b[160..168].copy_from_slice(&eui64(leader));
  b[168..176].copy_from_slice(&eui64(leader));
  b
}

/// PTPv1 clock identity (MAC and two zero bytes) as the EUI-64 PTPv2 and Dante use.
fn eui64(id: [u8; 8]) -> [u8; 8] {
  [id[0], id[1], id[2], 0xff, 0xfe, id[3], id[4], id[5]]
}

/// State words are PTPv2 port states (6 leader, 9 follower, 3 disabled).
const TEMPLATE: &str = concat!(
  // 0: flags, frequency offset (8), MAC (12), leader twice (20, 28)
  "000300030000009f00000000000000000000000000000000000000000000000000000000",
  // 36: summary; port state at 40
  "000100340009000002940000",
  "00030d40000000020000000000000000000000000000000000000001",
  // 76: port list
  "00600c000000000c009800200003000000681000",
  // 96: three ports; the first one's state at 108
  "00000001010201000000000200090007",
  "00010002020202000000000200030003",
  "00010003020201000000000200030007",
  // 144: own, leader and parent identities (152, 160, 168)
  "0003000700b80004",
  "000000000000000000000000000000000000000000000000",
  "000100000001000000010000",
);

#[cfg(test)]
mod tests {
  use super::*;

  /// A Dante Ultimo device (KT DN32-MIX) following a WING, captured on 2026-12-04.
  const ULTIMO_FOLLOWER: &str = concat!(
    "000300030000009f0000333a001dc186f2dd0000001dc100624c0000001dc100",
    "624c000000010034000900000294000000030d40000000020000000000000000",
    "00000000000000000000000100600c000000000c009800200003000000681000",
    "0000000101020100000000020009000700010002020202000000000200030003",
    "000100030202010000000002000300070003000700b80004001dc1fffe86f2dd",
    "001dc1fffe00624c001dc1fffe00624c000100000001000000010000",
  );
  const WING: [u8; 8] = [0x00, 0x1d, 0xc1, 0x00, 0x62, 0x4c, 0, 0];
  const KT_MAC: [u8; 6] = [0x00, 0x1d, 0xc1, 0x86, 0xf2, 0xdd];

  #[test]
  fn follower_matches_a_dante_device() {
    let got = clock_stats(KT_MAC, 0x333a, ClockRole::Follower { leader: WING });
    assert_eq!(hex::encode(got), ULTIMO_FOLLOWER);
  }

  fn states(b: &[u8]) -> (u16, u16) {
    (u16::from_be_bytes([b[40], b[41]]), u16::from_be_bytes([b[108], b[109]]))
  }

  #[test]
  fn port_state_uses_ptpv2_numbers() {
    let leader = |role| states(&clock_stats(KT_MAC, 0, role));
    assert_eq!(leader(ClockRole::Follower { leader: WING }), (9, 9));
    assert_eq!(leader(ClockRole::Uncalibrated { leader: WING }), (8, 8));
    assert_eq!(leader(ClockRole::Leader), (6, 6));
    assert_eq!(leader(ClockRole::Listening), (4, 4));
  }

  #[test]
  fn a_leader_names_itself() {
    let b = clock_stats(KT_MAC, 0, ClockRole::Leader);
    let own = [0x00, 0x1d, 0xc1, 0x86, 0xf2, 0xdd, 0, 0];
    let own_eui = [0x00, 0x1d, 0xc1, 0xff, 0xfe, 0x86, 0xf2, 0xdd];
    assert_eq!(b[20..28], own);
    assert_eq!(b[28..36], own);
    assert_eq!(b[152..160], own_eui);
    assert_eq!(b[160..168], own_eui);
    assert_eq!(b[168..176], own_eui);
  }
}
