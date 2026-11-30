use pi_dante_control::Mode;
use serde::Deserialize;
use std::{collections::BTreeMap, fs, path::{Path, PathBuf}};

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
    pub mode: Mode,
    pub channels: usize,
    pub latency_ms: f64,
    pub clock_path: String,
    /// ALSA device of the USB gadget.
    pub device: String,
    pub tone_hz: f64,
    pub control_socket: PathBuf,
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
            mode: Mode::Usb,
            channels: 2,
            latency_ms: 10.0,
            clock_path: "/tmp/ptp-usrvclock".into(),
            device: "hw:UAC2Gadget".into(),
            tone_hz: 1000.0,
            control_socket: pi_dante_control::AUDIO_SOCKET.into(),
            state_dir: "/var/lib/pi-dante".into(),
            subscriptions: Vec::new(),
            inferno: BTreeMap::new(),
        }
    }
}

impl Config {
    pub fn parse(text: &str) -> Result<Self, String> {
        let c: Config = toml::from_str(text).map_err(|e| e.to_string())?;
        if !(1..=8).contains(&c.channels) {
            return Err("channels must be between 1 and 8".into());
        }
        if !(1.0..=100.0).contains(&c.latency_ms) {
            return Err("latency_ms must be between 1 and 100".into());
        }
        if let Some(s) = c.subscriptions.iter().find(|s| s.rx == 0 || s.rx > c.channels) {
            return Err(format!("subscription uses rx {}, but there are {} channels", s.rx, c.channels));
        }
        Ok(c)
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let mut c = Self::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if let Some(mode) = c.saved_mode() {
            c.mode = mode;
        }
        Ok(c)
    }

    fn mode_file(&self) -> PathBuf {
        self.state_dir.join("mode.json")
    }

    /// Mode chosen from the web, which wins over the settings file.
    fn saved_mode(&self) -> Option<Mode> {
        serde_json::from_str(&fs::read_to_string(self.mode_file()).ok()?).ok()
    }

    pub fn save_mode(&self, mode: Mode) -> Result<(), String> {
        let tmp = self.state_dir.join("mode.json.new");
        let text = serde_json::to_string(&mode).map_err(|e| e.to_string())?;
        fs::write(&tmp, text).and_then(|_| fs::rename(&tmp, self.mode_file())).map_err(|e| format!("cannot save the mode: {e}"))
    }

    pub fn inferno_settings(&self) -> BTreeMap<String, String> {
        let latency = ((self.latency_ms * 1e6) as u64).to_string();
        let mut m = self.inferno.clone();
        for (k, v) in [
            ("NAME", self.name.clone()),
            ("BIND_IP", self.interface.clone()),
            ("SAMPLE_RATE", "48000".into()),
            ("RX_CHANNELS", self.channels.to_string()),
            ("TX_CHANNELS", self.channels.to_string()),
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
        assert_eq!((c.mode, c.channels), (Mode::Usb, 2));
        assert_eq!(c.inferno_settings()["RX_LATENCY_NS"], "10000000");
    }

    #[test]
    fn saved_mode_wins() {
        let dir = std::env::temp_dir().join(format!("pi-dante-mode-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("audio.toml");
        fs::write(&file, format!("mode = \"loopback\"\nstate_dir = {:?}", dir)).unwrap();
        let c = Config::load(&file).unwrap();
        assert_eq!(c.mode, Mode::Loopback);
        c.save_mode(Mode::Tone).unwrap();
        assert_eq!(Config::load(&file).unwrap().mode, Mode::Tone);
        fs::write(dir.join("mode.json"), "garbage").unwrap();
        assert_eq!(Config::load(&file).unwrap().mode, Mode::Loopback);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejects_bad_values() {
        for bad in ["channels = 0", "latency_ms = 0.1", "typo = 1", "[[subscriptions]]\nrx = 3\nchannel = \"01\"\ndevice = \"x\""] {
            assert!(Config::parse(bad).is_err(), "{bad}");
        }
    }
}
