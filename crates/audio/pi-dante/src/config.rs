use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// Most channels each way.
pub const MAX_CHANNELS: usize = 64;
/// Most channels each way over USB, with pi-dante's kernel module (packaging/uac2): 64 of 32 bits
/// are 1792 bytes per microframe, two high-bandwidth transactions.
pub const MAX_USB_CHANNELS: usize = 64;

#[derive(serde::Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Channels {
    pub rx: usize,
    pub tx: usize,
}

impl Channels {
    /// `usb`: the local device is the USB sound card, which has fewer channels.
    pub fn check(self, usb: bool) -> Result<(), String> {
        if self.rx > MAX_CHANNELS || self.tx > MAX_CHANNELS {
            return Err(format!("channels must be between 0 and {MAX_CHANNELS}"));
        }
        if self.rx == 0 && self.tx == 0 {
            return Err("at least one channel is needed".into());
        }
        if usb && (self.rx > MAX_USB_CHANNELS || self.tx > MAX_USB_CHANNELS) {
            return Err(format!("the USB sound card allows up to {MAX_USB_CHANNELS} channels each way"));
        }
        Ok(())
    }
}

#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Subscription {
    /// Local receive channel, starting at 1.
    pub rx: usize,
    /// Transmit channel name on the other device.
    pub channel: String,
    /// Name of the other device.
    pub device: String,
}

#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    pub name: String,
    pub interface: String,
    /// Ignored since 0.5, when modes were replaced by the oscillator switch.
    pub mode: Option<String>,
    /// Sets both receive and transmit channels. Older setting.
    pub channels: Option<usize>,
    pub rx_channels: usize,
    pub tx_channels: usize,
    pub latency_ms: f64,
    pub clock_path: String,
    /// ALSA device of the USB sound card. Empty: network only.
    pub device: String,
    /// Oscillator: on at start, frequency and level.
    pub tone: bool,
    pub tone_hz: f64,
    pub tone_dbfs: f64,
    pub control_socket: PathBuf,
    /// Listening from the web.
    pub monitor_socket: PathBuf,
    /// Where settings changed from the web are kept.
    pub state_dir: PathBuf,
    pub subscriptions: Vec<Subscription>,
    /// Extra Inferno settings, such as PROCESS_ID or ALT_PORT.
    pub inferno: BTreeMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            name: "pi-dante".into(),
            interface: "eth0".into(),
            mode: None,
            channels: None,
            rx_channels: 2,
            tx_channels: 2,
            latency_ms: 10.0,
            clock_path: "/tmp/ptp-usrvclock".into(),
            device: "hw:UAC2Gadget".into(),
            tone: false,
            tone_hz: 1000.0,
            tone_dbfs: -9.0,
            control_socket: pi_dante_control::AUDIO_SOCKET.into(),
            monitor_socket: pi_dante_control::MONITOR_SOCKET.into(),
            state_dir: "/var/lib/pi-dante".into(),
            subscriptions: Vec::new(),
            inferno: BTreeMap::new(),
        }
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut c: Config = toml::from_str(text).map_err(|e| e.to_string())?;
        if let Some(n) = c.channels {
            (c.rx_channels, c.tx_channels) = (n, n);
        }
        c.counts().check(c.usb())?;
        if !(1.0..=100.0).contains(&c.latency_ms) {
            return Err("latency_ms must be between 1 and 100".into());
        }
        if !(-60.0..=0.0).contains(&c.tone_dbfs) || !(20.0..=20000.0).contains(&c.tone_hz) {
            return Err("tone_dbfs must be between -60 and 0, and tone_hz between 20 and 20000".into());
        }
        c.check_subscriptions()?;
        Ok(c)
    }

    pub fn counts(&self) -> Channels {
        Channels {
            rx: self.rx_channels,
            tx: self.tx_channels,
        }
    }

    fn check_subscriptions(&self) -> Result<(), String> {
        match self.subscriptions.iter().find(|s| s.rx == 0 || s.rx > self.rx_channels) {
            Some(s) => Err(format!(
                "subscription uses rx {}, but there are {} receive channels",
                s.rx, self.rx_channels
            )),
            None => Ok(()),
        }
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut c = Self::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        // Saved from the web; ignored if it does not suit the file.
        if let Some(n) = c.saved_channels().filter(|n| n.check(c.usb()).is_ok()) {
            (c.rx_channels, c.tx_channels) = (n.rx, n.tx);
            c.subscriptions.retain(|s| s.rx <= n.rx);
        }
        if c.counts().check(c.usb()).is_err() {
            (c.rx_channels, c.tx_channels) = (c.rx_channels.min(MAX_USB_CHANNELS), c.tx_channels.min(MAX_USB_CHANNELS));
        }
        Ok(c)
    }

    /// The local device is the USB sound card.
    pub fn usb(&self) -> bool {
        !self.device.is_empty()
    }

    /// Where the channel counts chosen from the web are kept. The USB service watches it.
    pub fn channels_file(&self) -> PathBuf {
        self.state_dir.join("channels.json")
    }

    fn saved_channels(&self) -> Option<Channels> {
        serde_json::from_str(&fs::read_to_string(self.channels_file()).ok()?).ok()
    }

    pub fn save_channels(&self, n: Channels) -> Result<(), String> {
        n.check(self.usb())?;
        self.save("channels.json", &n).map_err(|e| format!("cannot save the channels: {e}"))
    }

    fn save(&self, name: &str, value: &impl serde::Serialize) -> std::io::Result<()> {
        let tmp = self.state_dir.join(format!("{name}.new"));
        let text = serde_json::to_string(value).map_err(std::io::Error::other)?;
        fs::write(&tmp, text).and_then(|_| fs::rename(&tmp, self.state_dir.join(name)))
    }

    pub fn inferno_settings(&self) -> BTreeMap<String, String> {
        let latency = ((self.latency_ms * 1e6) as u64).to_string();
        let mut m = self.inferno.clone();
        for (k, v) in [
            ("NAME", self.name.clone()),
            ("BIND_IP", self.interface.clone()),
            ("SAMPLE_RATE", "48000".into()),
            ("RX_CHANNELS", self.rx_channels.to_string()),
            ("TX_CHANNELS", self.tx_channels.to_string()),
            ("RX_LATENCY_NS", latency.clone()),
            ("TX_LATENCY_NS", latency),
            ("CLOCK_PATH", self.clock_path.clone()),
        ] {
            m.insert(k.into(), v);
        }
        m
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_config_is_valid() {
        let c = Config::parse("").unwrap();
        assert_eq!((c.usb(), c.tone, c.rx_channels, c.tx_channels), (true, false, 2, 2));
        assert_eq!(c.inferno_settings()["RX_LATENCY_NS"], "10000000");
    }

    #[test]
    fn old_mode_setting_is_ignored() {
        let c = Config::parse("mode = \"loopback\"\ntone = true\ntone_dbfs = -12").unwrap();
        assert!(c.tone && c.usb());
        assert_eq!(c.tone_dbfs, -12.0);
    }

    #[test]
    fn channel_counts() {
        let c = Config::parse("device = \"\"\nrx_channels = 64\ntx_channels = 0").unwrap();
        assert_eq!((c.rx_channels, c.tx_channels), (64, 0));
        let c = Config::parse("channels = 4").unwrap();
        assert_eq!((c.rx_channels, c.tx_channels), (4, 4));
        let dir = std::env::temp_dir().join(format!("pi-dante-channels-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("audio.toml");
        fs::write(
            &file,
            format!(
                "device = \"\"\nstate_dir = {:?}\n[[subscriptions]]\nrx = 2\nchannel = \"01\"\ndevice = \"x\"",
                dir
            ),
        )
        .unwrap();
        let c = Config::load(&file).unwrap();
        c.save_channels(Channels { rx: 1, tx: 40 }).unwrap();
        let c = Config::load(&file).unwrap();
        assert_eq!((c.rx_channels, c.tx_channels, c.subscriptions.len()), (1, 40, 0));
        // The USB sound card takes 64 each way too.
        fs::write(&file, format!("state_dir = {:?}", dir)).unwrap();
        c.save_channels(Channels { rx: 64, tx: 64 }).unwrap();
        let c = Config::load(&file).unwrap();
        assert_eq!((c.usb(), c.rx_channels, c.tx_channels), (true, 64, 64));
        assert!(c.save_channels(Channels { rx: 0, tx: 0 }).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_bad_values() {
        for bad in [
            "channels = 0",
            "rx_channels = 65",
            "tx_channels = 65",
            "tone_dbfs = 3",
            "latency_ms = 0.1",
            "typo = 1",
            "[[subscriptions]]\nrx = 3\nchannel = \"01\"\ndevice = \"x\"",
        ] {
            assert!(Config::parse(bad).is_err(), "{bad}");
        }
    }
}
