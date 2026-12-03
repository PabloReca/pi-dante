//! Raspberry Pi health, read from /proc, /sys and vcgencmd.

use serde::Serialize;
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

#[derive(Serialize, Debug, Default, Clone)]
pub struct System {
    pub model: Option<String>,
    pub hostname: Option<String>,
    pub kernel: Option<String>,
    pub uptime_s: Option<u64>,
    pub load: Option<[f64; 3]>,
    /// Busy percentage of each core since the previous reading.
    pub cores: Vec<f64>,
    pub cpu_mhz: Option<u64>,
    pub memory: Option<Usage>,
    pub disk: Option<Usage>,
    pub temperature_c: Option<f64>,
    pub fan_rpm: Option<u64>,
    /// Sum of the rails measured by the power chip. Excludes USB, fan and PoE losses.
    pub power_w: Option<f64>,
    pub throttled: Option<Throttled>,
    pub network: Vec<Network>,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Usage {
    pub used: u64,
    pub total: u64,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Throttled {
    pub undervoltage: bool,
    pub frequency_capped: bool,
    pub throttled: bool,
    pub hot: bool,
    /// Any of the above happened since boot.
    pub since_boot: bool,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct Network {
    pub name: String,
    pub up: bool,
    pub mbps: Option<u64>,
    pub address: Option<String>,
    pub rx_bps: f64,
    pub tx_bps: f64,
    pub errors: u64,
}

/// Busy and total ticks for each core.
fn cpu_ticks(stat: &str) -> Vec<(u64, u64)> {
    stat.lines()
        .filter(|l| l.starts_with("cpu") && l.as_bytes().get(3).is_some_and(u8::is_ascii_digit))
        .map(|l| {
            let v: Vec<u64> = l.split_whitespace().skip(1).take(8).filter_map(|x| x.parse().ok()).collect();
            let total: u64 = v.iter().sum();
            let idle = v.get(3).unwrap_or(&0) + v.get(4).unwrap_or(&0);
            (total - idle, total)
        })
        .collect()
}

fn memory(meminfo: &str) -> Option<Usage> {
    let field = |name: &str| -> Option<u64> {
        let l = meminfo.lines().find(|l| l.starts_with(name))?;
        Some(l.split_whitespace().nth(1)?.parse::<u64>().ok()? * 1024)
    };
    let total = field("MemTotal:")?;
    Some(Usage {
        used: total.saturating_sub(field("MemAvailable:")?),
        total,
    })
}

/// Pairs `NAME_A current(..)=x` with `NAME_V volt(..)=y`.
fn power(adc: &str) -> Option<f64> {
    let mut amps = HashMap::new();
    let mut volts = HashMap::new();
    for line in adc.lines() {
        let (Some(name), Some((_, value))) = (line.split_whitespace().next(), line.split_once('=')) else {
            continue;
        };
        let Ok(v) = value.trim_end_matches(['A', 'V']).parse::<f64>() else {
            continue;
        };
        if let Some(rail) = name.strip_suffix("_A") {
            amps.insert(rail, v);
        } else if let Some(rail) = name.strip_suffix("_V") {
            volts.insert(rail, v);
        }
    }
    if amps.is_empty() {
        return None;
    }
    Some(amps.iter().filter_map(|(rail, a)| volts.get(rail).map(|v| a * v)).sum())
}

fn throttled(text: &str) -> Option<Throttled> {
    let bits = u32::from_str_radix(text.trim().strip_prefix("throttled=0x")?, 16).ok()?;
    let bit = |n: u32| bits & (1 << n) != 0;
    Some(Throttled {
        undervoltage: bit(0),
        frequency_capped: bit(1),
        throttled: bit(2),
        hot: bit(3),
        since_boot: bits >> 16 & 0xf != 0,
    })
}

fn disk(path: &Path) -> Option<Usage> {
    let c = std::ffi::CString::new(path.to_str()?).ok()?;
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 {
        return None;
    }
    let unit = s.f_frsize as u64;
    let total = s.f_blocks as u64 * unit;
    Some(Usage {
        used: total.saturating_sub(s.f_bfree as u64 * unit),
        total,
    })
}

fn ipv4_of(name: &str) -> Option<String> {
    let mut list: *mut libc::ifaddrs = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut list) } != 0 {
        return None;
    }
    let mut found = None;
    let mut p = list;
    while !p.is_null() {
        let a = unsafe { &*p };
        let ifname = unsafe { std::ffi::CStr::from_ptr(a.ifa_name) };
        if found.is_none()
            && !a.ifa_addr.is_null()
            && ifname.to_bytes() == name.as_bytes()
            && unsafe { (*a.ifa_addr).sa_family } as i32 == libc::AF_INET
        {
            let sin = unsafe { &*(a.ifa_addr as *const libc::sockaddr_in) };
            found = Some(std::net::Ipv4Addr::from(u32::from_be(sin.sin_addr.s_addr)).to_string());
        }
        p = a.ifa_next;
    }
    unsafe { libc::freeifaddrs(list) };
    found
}

/// Keeps the previous counters, to report rates.
pub struct Reader {
    root: PathBuf,
    ticks: Vec<(u64, u64)>,
    bytes: HashMap<String, (u64, u64)>,
    last: Instant,
}

impl Reader {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let mut r = Self {
            root: root.into(),
            ticks: vec![],
            bytes: HashMap::new(),
            last: Instant::now(),
        };
        r.files();
        r
    }

    fn text(&self, path: &str) -> Option<String> {
        let s = fs::read_to_string(self.root.join(path)).ok()?;
        Some(s.trim_end_matches(['\0', '\n']).to_owned())
    }

    fn number(&self, path: &str) -> Option<u64> {
        self.text(path)?.trim().parse().ok()
    }

    fn cores(&mut self) -> Vec<f64> {
        let now = cpu_ticks(&self.text("proc/stat").unwrap_or_default());
        let out = now
            .iter()
            .zip(&self.ticks)
            .map(|(n, o)| {
                let total = n.1.saturating_sub(o.1);
                if total == 0 {
                    0.0
                } else {
                    100.0 * n.0.saturating_sub(o.0) as f64 / total as f64
                }
            })
            .collect();
        self.ticks = now;
        out
    }

    fn hwmon(&self, file: &str) -> Option<u64> {
        for dir in fs::read_dir(self.root.join("sys/class/hwmon")).ok()?.flatten() {
            if let Some(v) = fs::read_to_string(dir.path().join(file)).ok().and_then(|s| s.trim().parse().ok()) {
                return Some(v);
            }
        }
        None
    }

    fn network(&mut self, seconds: f64) -> Vec<Network> {
        let Ok(dirs) = fs::read_dir(self.root.join("sys/class/net")) else {
            return vec![];
        };
        let mut names: Vec<String> = dirs.flatten().filter_map(|d| d.file_name().into_string().ok()).collect();
        names.retain(|n| n.starts_with("eth") || n.starts_with("en") || n.starts_with("wlan"));
        names.sort();
        names
            .into_iter()
            .map(|name| {
                let base = format!("sys/class/net/{name}");
                let stat = |f: &str| self.number(&format!("{base}/statistics/{f}")).unwrap_or(0);
                let (rx, tx, errors) = (stat("rx_bytes"), stat("tx_bytes"), stat("rx_errors") + stat("tx_errors"));
                let old = self.bytes.insert(name.clone(), (rx, tx)).unwrap_or((rx, tx));
                let rate = |a: u64, b: u64| {
                    if seconds > 0.0 {
                        a.saturating_sub(b) as f64 * 8.0 / seconds
                    } else {
                        0.0
                    }
                };
                Network {
                    up: self.text(&format!("{base}/operstate")).as_deref() == Some("up"),
                    mbps: self.number(&format!("{base}/speed")),
                    address: ipv4_of(&name),
                    rx_bps: rate(rx, old.0),
                    tx_bps: rate(tx, old.1),
                    errors,
                    name,
                }
            })
            .collect()
    }

    /// Everything that needs no external command.
    pub fn files(&mut self) -> System {
        let seconds = self.last.elapsed().as_secs_f64();
        self.last = Instant::now();
        let loads: Option<Vec<f64>> = self
            .text("proc/loadavg")
            .map(|s| s.split_whitespace().take(3).filter_map(|x| x.parse().ok()).collect());
        System {
            model: self.text("proc/device-tree/model"),
            hostname: self.text("etc/hostname"),
            kernel: self.text("proc/sys/kernel/osrelease"),
            uptime_s: self.text("proc/uptime").and_then(|s| s.split('.').next()?.parse().ok()),
            load: loads.and_then(|v| v.try_into().ok()),
            cores: self.cores(),
            cpu_mhz: self.number("sys/devices/system/cpu/cpu0/cpufreq/scaling_cur_freq").map(|k| k / 1000),
            memory: self.text("proc/meminfo").and_then(|s| memory(&s)),
            disk: disk(&self.root),
            temperature_c: self.number("sys/class/thermal/thermal_zone0/temp").map(|m| m as f64 / 1000.0),
            fan_rpm: self.hwmon("fan1_input"),
            network: self.network(seconds),
            ..Default::default()
        }
    }

    pub async fn read(&mut self) -> System {
        let mut s = self.files();
        s.power_w = vcgencmd("pmic_read_adc").await.and_then(|t| power(&t));
        s.throttled = vcgencmd("get_throttled").await.and_then(|t| throttled(&t));
        s
    }
}

async fn vcgencmd(command: &str) -> Option<String> {
    let run = tokio::process::Command::new("vcgencmd").arg(command).kill_on_drop(true).output();
    let out = tokio::time::timeout(std::time::Duration::from_secs(2), run).await.ok()?.ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Captured on a Raspberry Pi 5.
    const ADC: &str = "\
 3V7_WL_SW_A current(0)=0.00000000A
   3V3_SYS_A current(1)=0.15322100A
   1V8_SYS_A current(2)=0.19225820A
   1V1_SYS_A current(5)=0.17664330A
    0V8_SW_A current(6)=0.26642890A
  VDD_CORE_A current(7)=0.56259000A
      HDMI_A current(22)=0.00622710A
 3V7_WL_SW_V volt(8)=3.70441600V
   3V3_SYS_V volt(9)=3.31374500V
   1V8_SYS_V volt(10)=1.80121900V
   1V1_SYS_V volt(13)=1.10695900V
    0V8_SW_V volt(14)=0.80109810V
  VDD_CORE_V volt(15)=0.89504180V
      HDMI_V volt(23)=5.14426000V
     EXT5V_V volt(24)=5.14292000V
";

    #[test]
    fn power_sums_matching_rails() {
        let w = power(ADC).unwrap();
        assert!((w - 1.798).abs() < 0.01, "{w}");
        assert_eq!(power("error"), None);
    }

    #[test]
    fn throttled_bits() {
        let t = throttled("throttled=0x50005\n").unwrap();
        assert!(t.undervoltage && t.throttled && t.since_boot && !t.hot && !t.frequency_capped);
        assert!(!throttled("throttled=0x0").unwrap().since_boot);
        assert_eq!(throttled("VCHI initialization failed"), None);
    }

    #[test]
    fn memory_uses_available() {
        let m = memory("MemTotal:  4000 kB\nMemFree: 100 kB\nMemAvailable: 3000 kB\n").unwrap();
        assert_eq!(
            m,
            Usage {
                used: 1000 * 1024,
                total: 4000 * 1024
            }
        );
    }

    #[test]
    fn rates_come_from_two_readings() {
        let root = std::env::temp_dir().join(format!("pi-dante-sys-{}", std::process::id()));
        let put = |p: &str, v: &str| {
            let f = root.join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, v).unwrap();
        };
        put("proc/stat", "cpu  0 0 0 0\ncpu0 100 0 0 900 0 0 0 0\ncpu1 0 0 0 1000 0 0 0 0\n");
        put("sys/class/net/eth0/statistics/rx_bytes", "1000\n");
        put("sys/class/net/eth0/statistics/rx_dropped", "282\n"); // unknown protocols, not errors
        put("sys/class/net/eth0/statistics/rx_errors", "2\n");
        put("sys/class/net/eth0/operstate", "up\n");
        put("sys/class/net/eth0/speed", "1000\n");
        put("sys/class/net/lo/operstate", "up\n");
        put("sys/class/hwmon/hwmon2/fan1_input", "3000\n");
        put("sys/class/thermal/thermal_zone0/temp", "39500\n");
        let mut r = Reader::new(&root);
        put("proc/stat", "cpu  0 0 0 0\ncpu0 150 0 0 950 0 0 0 0\ncpu1 0 0 0 1100 0 0 0 0\n");
        put("sys/class/net/eth0/statistics/rx_bytes", "126000\n");
        std::thread::sleep(std::time::Duration::from_millis(50));
        let s = r.files();
        assert_eq!(s.cores, vec![50.0, 0.0]);
        assert_eq!((s.temperature_c, s.fan_rpm), (Some(39.5), Some(3000)));
        assert_eq!(s.network.len(), 1);
        let n = &s.network[0];
        assert_eq!(n.errors, 2);
        assert!(n.up && n.mbps == Some(1000) && n.rx_bps > 1e5 && n.rx_bps <= 2.1e7, "{n:?}");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nothing_available_is_fine() {
        let s = Reader::new("/nonexistent").files();
        assert!(s.cores.is_empty() && s.memory.is_none() && s.network.is_empty());
    }
}
