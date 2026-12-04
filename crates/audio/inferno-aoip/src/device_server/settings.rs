use std::{
  collections::BTreeMap,
  env,
  net::{IpAddr, Ipv4Addr},
  path::PathBuf,
  sync::{Arc, RwLock},
};

use netdev::mac::MacAddr;

use crate::device_info::{Channel, DeviceId, DeviceInfo};
use crate::protocol::flows_control::PORT as FLOWS_CONTROL_PORT;
use crate::protocol::mcast::INFO_REQUEST_PORT;
use crate::protocol::proto_arc::PORT as ARC_PORT;
use crate::protocol::proto_cmc::PORT as CMC_PORT;

fn create_self_info(
  app_name: &str,
  short_app_name: &str,
  my_ip: Option<Ipv4Addr>,
  settings: &BTreeMap<String, String>,
) -> DeviceInfo {
  // TODO: change expect to non-fatal errors, with current approach an app using ALSA plugin may be crashed for a bening reason

  let my_ipv4 = my_ip
    .or_else(|| {
      settings.get("BIND_IP").map(|ipstr| {
        ipstr.parse().unwrap_or_else(|_| {
          // At boot the interface may not have its address yet.
          let mut told = false;
          wait_for_address(
            || {
              netdev::get_interfaces()
                .iter()
                .find(|iface| &iface.name == ipstr)
                .expect("invalid setting BIND_IP, must contain IP address or network interface name")
                .ipv4
                .first()
                .map(|n| n.addr())
            },
            || {
              if !told {
                log::warn!("waiting for an IPv4 address on {ipstr}");
                told = true;
              }
              std::thread::sleep(std::time::Duration::from_secs(1));
            },
          )
        })
      })
    })
    .unwrap_or_else(|| match local_ip_address::local_ip().expect("unknown local IP, cannot continue") {
      IpAddr::V4(a) => a,
      other => panic!("got local IP which is not IPv4: {other:?}"),
    });
  let interfaces = netdev::get_interfaces();

  let process_id: u16 =
    settings.get("PROCESS_ID").map(|s| s.parse().expect("PROCESS_ID must be u16")).unwrap_or(0);

  // TODO make hostname and sample rate configurable from DC
  let friendly_hostname = settings
    .get("NAME")
    .map(|s| if s.len() > 31 { s[0..31].to_owned() } else { s.clone() })
    .unwrap_or_else(|| {
      format!(
        "{} {}",
        if app_name.len() > 22 { &app_name[0..22] } else { &app_name },
        hex::encode(&my_ipv4.octets())
      )
    });
  let short_app_name = if short_app_name.len() > 14 { &short_app_name[0..14] } else { short_app_name };

  let sample_rate = settings
    .get("SAMPLE_RATE")
    .map(|s| s.parse().expect("invalid SAMPLE_RATE, must be integer"))
    .unwrap_or(48000);

  let mut netmask = Ipv4Addr::new(0, 0, 0, 0);
  let mut gateway = Ipv4Addr::new(0, 0, 0, 0);
  let mut mac_address = MacAddr::zero();
  let mut speed = 0;
  for iface in interfaces {
    let mut our_iface = false;
    for network in iface.ipv4 {
      if network.addr() == my_ipv4 {
        netmask = network.netmask();
        our_iface = true;
        break;
      }
    }
    if our_iface {
      speed =
        [iface.transmit_speed.unwrap_or(0), iface.receive_speed.unwrap_or(0)].iter().max().unwrap_or(&0)
          / 1_000_000;
      if speed == 0 {
        speed = sysfs_link_speed(std::path::Path::new("/sys/class/net"), &iface.name).unwrap_or(0);
      }
      if let Some(gws) = iface.gateway {
        for gw in gws.ipv4 {
          if (gw.to_bits() & netmask.to_bits()) == (my_ipv4.to_bits() & netmask.to_bits()) {
            gateway = gw;
            break;
          }
        }
      }
      if let Some(mac) = iface.mac_addr {
        mac_address = mac;
      }
      break;
    }
  }

  let devid = device_id(settings.get("DEVICE_ID"), mac_address.octets(), my_ipv4, process_id);

  let latency_ns = settings
    .get("RX_LATENCY_NS")
    .map(|s| s.parse().expect("invalid RX_LATENCY_NS, must be integer"))
    .unwrap_or(10_000_000);

  let mut result = DeviceInfo {
    ip_address: my_ipv4,
    netmask,
    gateway,
    mac_address,
    link_speed: speed.clamp(0, 10000).try_into().unwrap(),

    board_name: "Inferno-AoIP".to_owned(),
    manufacturer: "Inferno-AoIP".to_owned(),
    model_name: app_name.to_owned(),
    factory_device_id: devid,
    process_id,
    vendor_string: "Audinate Dante-compatible".to_owned(),
    factory_hostname: format!("{short_app_name}-{}", hex::encode(devid)),
    friendly_hostname,
    model_number: "_000000000000000b".to_owned(),
    rx_channels: vec![],
    tx_channels: vec![],
    bits_per_sample: 24, // TODO make it configurable
    pcm_type: 0xe,
    latency_ns,
    sample_rate,

    arc_port: ARC_PORT,
    cmc_port: CMC_PORT,
    flows_control_port: FLOWS_CONTROL_PORT,
    info_request_port: INFO_REQUEST_PORT,
  };

  if let Some(altport) = settings.get("ALT_PORT").map(|s| s.parse().expect("ALT_PORT must be u16")) {
    result.arc_port = altport;
    result.cmc_port = altport + 1;
    result.flows_control_port = altport + 2;
    result.info_request_port = altport + 3;
  }

  result
}

#[derive(Clone)] // TODO: this shouldn't need to be clonable, fix the ALSA plugin
pub struct Settings {
  pub self_info: DeviceInfo,
  pub tx_latency_ns: u32,
  pub clock_path: Option<PathBuf>,
  pub use_safe_clock: bool,
  pub tx_source_bit_depth: u8,
}

impl Settings {
  pub fn new(
    app_name: &str,
    short_app_name: &str,
    my_ip: Option<Ipv4Addr>,
    config: &BTreeMap<String, String>,
  ) -> Self {
    // convert all settings keys to upper case:
    let mut config: BTreeMap<String, String> =
      config.clone().into_iter().map(|(k, v)| (k.to_ascii_uppercase(), v)).collect();

    // add settings from env vars if not already set:
    env::vars().for_each(|(env_key, env_value)| {
      if let Some(key) = env_key.strip_prefix("INFERNO_") {
        let key = key.to_ascii_uppercase();
        config.entry(key).or_insert(env_value);
      }
    });
    let self_info = create_self_info(app_name, short_app_name, my_ip, &config);

    let use_safe_clock = config
      .get("USE_SAFE_CLOCK")
      .map(|s| s.parse().expect("invalid USE_SAFE_CLOCK, must be boolean"))
      .unwrap_or(false);
    let tx_source_bit_depth = config
      .get("TX_SOURCE_BIT_DEPTH")
      .map(|s| s.parse::<u8>().expect("invalid TX_SOURCE_BIT_DEPTH, must be one of: 16, 24, 32"))
      .unwrap_or(32);
    assert!(
      matches!(tx_source_bit_depth, 16 | 24 | 32),
      "invalid TX_SOURCE_BIT_DEPTH, must be one of: 16, 24, 32"
    );

    let mut result = Self {
      self_info,
      tx_latency_ns: config
        .get("TX_LATENCY_NS")
        .map(|p| p.parse().expect("invalid TX_LATENCY_NS, must be integer"))
        .unwrap_or(10_000_000),
      clock_path: config.get("CLOCK_PATH").map(|p| p.try_into().unwrap()),
      use_safe_clock,
      tx_source_bit_depth,
    };

    // the following should be harmless, as the application still has the chance to overwrite it
    let rx_count =
      config.get("RX_CHANNELS").map(|s| s.parse().expect("number of channels must be u16")).unwrap_or(2);
    result.make_rx_channels(rx_count);
    let tx_count =
      config.get("TX_CHANNELS").map(|s| s.parse().expect("number of channels must be u16")).unwrap_or(2);
    result.make_tx_channels(tx_count);

    result
  }
  pub fn make_rx_channels(&mut self, count: usize) {
    self.self_info.rx_channels = (1..=count)
      .map(|id| Channel {
        factory_name: format!("{id:02}"),
        friendly_name: Arc::new(RwLock::new(format!("{id:02}"))),
      })
      .collect();
  }
  pub fn make_tx_channels(&mut self, count: usize) {
    self.self_info.tx_channels = (1..=count)
      .map(|id| Channel {
        factory_name: format!("{id:02}"),
        friendly_name: Arc::new(RwLock::new(format!("{id:02}"))),
      })
      .collect();
  }
}

/// Link speed in Mbit/s from `<net>/<name>/speed` (sysfs), for when netdev does not know it.
/// The kernel writes -1 there while the link is down.
fn sysfs_link_speed(net: &std::path::Path, name: &str) -> Option<u64> {
  std::fs::read_to_string(net.join(name).join("speed")).ok()?.trim().parse().ok()
}

/// Calls `lookup` until it gives an address, calling `pause` in between.
fn wait_for_address(mut lookup: impl FnMut() -> Option<Ipv4Addr>, mut pause: impl FnMut()) -> Ipv4Addr {
  loop {
    if let Some(ip) = lookup() {
      return ip;
    }
    pause();
  }
}

/// Dante device id: the DEVICE_ID setting, else the MAC as EUI-64 like real devices, else (several
/// instances on one host, or no MAC) the IP address and process id.
fn device_id(setting: Option<&String>, mac: [u8; 6], ip: Ipv4Addr, process_id: u16) -> DeviceId {
  let mut devid = [0u8; 8];
  if let Some(idstr) = setting {
    hex::decode_to_slice(idstr, &mut devid).expect("invalid DEVICE_ID, should contain hex data");
  } else if process_id == 0 && mac != [0; 6] {
    devid = [mac[0], mac[1], mac[2], 0xff, 0xfe, mac[3], mac[4], mac[5]];
  } else {
    devid = legacy_device_id(ip, process_id);
  }
  devid
}

/// The id Inferno used before 0.6 (IP address and process id); its saved state is moved over.
pub(crate) fn legacy_device_id(ip: Ipv4Addr, process_id: u16) -> DeviceId {
  let mut devid = [0u8; 8];
  devid[2..6].copy_from_slice(&ip.octets());
  devid[6..8].copy_from_slice(&process_id.to_be_bytes());
  devid
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn device_id_from_the_mac_like_real_devices() {
    let mac = [0x88, 0xa2, 0x9e, 0xa2, 0x95, 0x6b];
    let ip = Ipv4Addr::new(192, 168, 10, 105);
    assert_eq!(hex::encode(device_id(None, mac, ip, 0)), "88a29efffea2956b");
    // Several instances on one host (tests) keep the IP and process id.
    assert_eq!(hex::encode(device_id(None, mac, ip, 3)), "0000c0a80a690003");
    assert_eq!(hex::encode(device_id(None, [0; 6], ip, 0)), "0000c0a80a690000");
    let set = "0011223344556677".to_string();
    assert_eq!(hex::encode(device_id(Some(&set), mac, ip, 0)), "0011223344556677");
  }

  #[test]
  fn waits_for_the_interface_to_get_an_address() {
    let mut answers = vec![Some(Ipv4Addr::new(192, 168, 10, 105)), None, None];
    let mut pauses = 0;
    let ip = wait_for_address(|| answers.pop().unwrap(), || pauses += 1);
    assert_eq!(ip, Ipv4Addr::new(192, 168, 10, 105));
    assert_eq!(pauses, 2);
  }

  #[test]
  fn link_speed_from_sysfs() {
    let dir = std::env::temp_dir().join(format!("inferno-speed-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("eth0")).unwrap();
    std::fs::create_dir_all(dir.join("eth1")).unwrap();
    std::fs::write(dir.join("eth0/speed"), "1000\n").unwrap();
    std::fs::write(dir.join("eth1/speed"), "-1\n").unwrap();
    assert_eq!(sysfs_link_speed(&dir, "eth0"), Some(1000));
    assert_eq!(sysfs_link_speed(&dir, "eth1"), None);
    assert_eq!(sysfs_link_speed(&dir, "wlan0"), None);
    std::fs::remove_dir_all(dir).unwrap();
  }
}
