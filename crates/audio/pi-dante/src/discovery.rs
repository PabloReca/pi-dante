//! Finds transmit channels that other devices announce over mDNS.

use pi_dante_control::Device;
use searchfire::{
    discovery::{DiscoveryBuilder, DiscoveryEvent, DiscoveryHandle},
    dns::rr::RData,
    net::{IpVersion, TargetInterface},
};
use std::sync::PoisonError;
use std::{
    collections::BTreeMap,
    net::Ipv4Addr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const EXPIRY: Duration = Duration::from_secs(45);

struct Entry {
    /// Channel number in the device, when announced.
    id: Option<u32>,
    /// The factory name, as opposed to the name the user gave.
    factory: bool,
    seen: Instant,
}

#[derive(Default)]
pub struct Table(BTreeMap<(String, String), Entry>);

impl Table {
    /// `label` is `channel@device`.
    fn add(&mut self, label: &str, id: Option<u32>, factory: bool) {
        let Some((channel, device)) = label.split_once('@') else { return };
        if channel.is_empty() || device.is_empty() {
            return;
        }
        let key = (device.to_owned(), channel.to_owned());
        let old = self.0.get(&key);
        let entry = Entry {
            id: id.or(old.and_then(|e| e.id)),
            factory: factory || (id.is_none() && old.is_some_and(|e| e.factory)),
            seen: Instant::now(),
        };
        self.0.insert(key, entry);
    }

    /// Devices other than `own`, with one name for each channel.
    pub fn devices(&mut self, own: &str) -> Vec<Device> {
        self.0.retain(|_, e| e.seen.elapsed() < EXPIRY);
        let mut out: BTreeMap<&str, BTreeMap<(u32, &str), &str>> = BTreeMap::new();
        for ((device, channel), e) in self.0.iter().filter(|((d, _), _)| d != own) {
            let has_better = e.factory && e.id.is_some() && self.0.iter().any(|((d, _), o)| d == device && o.id == e.id && !o.factory);
            if !has_better {
                out.entry(device).or_default().insert((e.id.unwrap_or(u32::MAX), channel), channel);
            }
        }
        out.into_iter()
            .map(|(name, c)| Device {
                name: name.to_owned(),
                channels: c.into_values().map(str::to_owned).collect(),
            })
            .collect()
    }
}

/// Keep the handle: dropping it stops the discovery.
pub fn start(address: Ipv4Addr, table: Arc<Mutex<Table>>) -> Result<DiscoveryHandle, String> {
    let discovery = DiscoveryBuilder::new()
        .interface_v4(TargetInterface::Specific(address))
        .loopback()
        .service("_netaudio-chan._udp.local.")
        .map_err(|e| format!("{e:?}"))?
        .build(IpVersion::V4)
        .map_err(|e| format!("{e:?}"))?;
    Ok(discovery.run_in_background(move |event| {
        let (DiscoveryEvent::ResponderFound(r) | DiscoveryEvent::ResponseUpdate { new: r, .. }) = event else {
            return;
        };
        let m = &r.last_response;
        for answer in m.answers() {
            let Some(RData::PTR(name)) = answer.data() else { continue };
            let Some(label) = name.iter().next().and_then(|l| std::str::from_utf8(l).ok()) else {
                continue;
            };
            let txt: Vec<String> = m
                .answers()
                .iter()
                .chain(m.additionals())
                .filter(|rr| rr.name().to_lowercase() == name.to_lowercase())
                .filter_map(|rr| rr.data().and_then(|d| d.as_txt()))
                .flat_map(|t| t.txt_data().iter().map(|b| String::from_utf8_lossy(b).into_owned()).collect::<Vec<_>>())
                .collect();
            let id = txt.iter().find_map(|t| t.strip_prefix("id=")?.parse().ok());
            table
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .add(label, id, txt.iter().any(|t| t == "default"));
        }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_name_per_channel() {
        let mut t = Table::default();
        t.add("01@mixer", Some(1), true);
        t.add("Vocals@mixer", Some(1), false);
        t.add("02@mixer", Some(2), true);
        t.add("10@mixer", Some(10), true);
        t.add("01@own", Some(1), true);
        t.add("Left", None, false);
        t.add("X@other", None, false);
        assert_eq!(
            t.devices("own"),
            vec![
                Device {
                    name: "mixer".into(),
                    channels: vec!["Vocals".into(), "02".into(), "10".into()]
                },
                Device {
                    name: "other".into(),
                    channels: vec!["X".into()]
                },
            ]
        );
    }
}
