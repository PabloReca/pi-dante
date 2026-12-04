//! Integration test: Inferno answers Dante Controller's channel queries the way a real Dante device does.
//!
//! The expected bytes were captured on 2026-12-03 from Dante Virtual Soundcard (16 receive and
//! 32 transmit channels, none renamed). Dante Controller hid every channel of pi-dante 0.4.0
//! because it reported unrenamed transmit channels as renamed.

use std::collections::BTreeMap;
use std::net::{Ipv4Addr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use inferno_aoip::device_server::{DeviceServer, Settings};

const ARC_PORT: u16 = 9300;
const CLOCK_PATH: &str = "/tmp/inferno-test-arc-usrvclock";

/// Format shared by every channel, written once after the channel entries (both devices send these bytes).
const DVS_COMMON_DESCRIPTOR: &str = "0000bb8001010018040000180018000e";
/// Answer to 0x2010 (transmit channel names) when no channel was renamed: no entries at all.
const DVS_TX_FRIENDLY_NAMES_NONE: &str = "2729010c123420100001200000";

fn query(socket: &UdpSocket, opcode: u16, content: &[u8]) -> Vec<u8> {
  let mut packet = vec![0x27, 0x29];
  packet.extend_from_slice(&(10 + content.len() as u16).to_be_bytes());
  packet.extend_from_slice(&0x1234u16.to_be_bytes());
  packet.extend_from_slice(&opcode.to_be_bytes());
  packet.extend_from_slice(&[0, 0]);
  packet.extend_from_slice(content);
  socket.send_to(&packet, (Ipv4Addr::LOCALHOST, ARC_PORT)).unwrap();
  let mut buf = [0u8; 2048];
  let n = socket.recv(&mut buf).expect("no answer from the ARC server");
  buf[..n].to_vec()
}

fn hex(bytes: &[u8]) -> String {
  bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn channel_queries_match_dante_virtual_soundcard() {
  let _ = std::fs::remove_file(CLOCK_PATH);
  let running = Arc::new(AtomicBool::new(true));
  let clock = {
    let running = running.clone();
    std::thread::spawn(move || {
      let mut server = usrvclock::Server::new(CLOCK_PATH.into()).unwrap();
      let overlay = usrvclock::ClockOverlay { clock_id: 1, last_sync: 0, shift: 0, freq_scale: 0.0 };
      while running.load(Ordering::Relaxed) {
        server.send(overlay);
        std::thread::sleep(Duration::from_millis(100));
      }
    })
  };
  tokio::time::sleep(Duration::from_millis(300)).await;

  let mut config = BTreeMap::new();
  for (k, v) in [
    ("NAME", "arc-test"),
    ("PROCESS_ID", "3"),
    ("ALT_PORT", "9300"),
    ("RX_CHANNELS", "20"),
    ("TX_CHANNELS", "2"),
    ("SAMPLE_RATE", "48000"),
    ("CLOCK_PATH", CLOCK_PATH),
    ("BIND_IP", "127.0.0.1"),
  ] {
    config.insert(k.to_string(), v.to_string());
  }
  let mut settings = Settings::new("arc-test", "arc-test", Some(Ipv4Addr::LOCALHOST), &config);
  settings.make_rx_channels(20);
  settings.make_tx_channels(2);
  let mut server = DeviceServer::start(settings).await;
  let _receiver = server.receive_realtime().await;
  tokio::time::sleep(Duration::from_millis(500)).await;

  let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
  socket.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
  let first_page = [0, 1, 0, 1, 0, 0];

  // Transmit channels: id, 7, descriptor offset, name offset; names "01", "02".
  let tx = query(&socket, 0x2000, &first_page);
  let tx_hex = hex(&tx);
  assert!(tx_hex.contains(DVS_COMMON_DESCRIPTOR), "{tx_hex}");
  assert_eq!(&tx[12..16], &[0, 1, 0, 7], "{tx_hex}");
  assert!(tx_hex.ends_with("303100303200"), "{tx_hex}");

  // Transmit names: none renamed, so no entries (Dante Controller hides the channels otherwise).
  let names = query(&socket, 0x2010, &first_page);
  let dvs = DVS_TX_FRIENDLY_NAMES_NONE;
  assert_eq!(names[6..10], [0x20, 0x10, 0, 1], "{}", hex(&names));
  assert_eq!(names[11], 0, "renamed entries in {} (DVS: {dvs})", hex(&names));
  // DVS pads the empty page with 8 bytes per channel (0x010c bytes for its 32); network-audio-controller
  // checks that length.
  assert_eq!(names.len(), 12 + 8 * usize::from(names[10]), "{} (DVS: {dvs})", hex(&names));

  // 0x2204, asked by Dante Controller 4.18 at start-up: the WING and DVS give the same answer
  // (captured on 2026-12-04); without one, Dante Controller asks again and again.
  let answer = query(&socket, 0x2204, &[0, 0, 0, 1, 0, 1, 0, 0]);
  assert_eq!(hex(&answer[6..]), "2204000104000000000000000000", "{}", hex(&answer));

  // Receive channels come 16 to a page, as on Dante devices: network-audio-controller rejects
  // pages that announce more.
  let rx = query(&socket, 0x3000, &first_page);
  assert_eq!(rx[10], 16, "page size in {}", hex(&rx));

  server.shutdown().await;
  running.store(false, Ordering::Relaxed);
  clock.join().unwrap();
}
