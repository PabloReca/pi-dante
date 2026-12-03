//! USB Audio Class 2 gadget: makes the Pi look like a sound card to a computer.

use std::{
    fs, io,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

/// The stock kernel module takes channels as a mask of the 27 speaker positions UAC2 defines.
const STOCK_MAX_CHANNELS: usize = 27;

const BEGIN: &str = "# pi-dante usb begin";
const END: &str = "# pi-dante usb end";
const BLOCK: &str = "[pi5]\ndtoverlay=dwc2,dr_mode=peripheral\n[all]";

/// Add the USB peripheral setting to the text of config.txt.
pub fn enable_boot(text: &str) -> String {
    let clean = disable_boot(text);
    let gap = if clean.is_empty() || clean.ends_with('\n') { "" } else { "\n" };
    format!("{clean}{gap}{BEGIN}\n{BLOCK}\n{END}\n")
}

/// Remove it again, leaving everything else untouched.
pub fn disable_boot(text: &str) -> String {
    let (Some(a), Some(b)) = (text.find(BEGIN), text.find(END)) else {
        return text.to_owned();
    };
    if b < a {
        return text.to_owned();
    }
    let rest = text[b + END.len()..].strip_prefix('\n').unwrap_or(&text[b + END.len()..]);
    format!("{}{rest}", &text[..a])
}

pub struct Gadget {
    sys: PathBuf,
    /// To the computer: what the network sends us.
    playback: usize,
    /// From the computer: what we send to the network.
    capture: usize,
}

impl Gadget {
    /// `rx` network channels go to the computer, `tx` network channels come from it.
    pub fn new(sys: impl Into<PathBuf>, rx: usize, tx: usize) -> Self {
        Self {
            sys: sys.into(),
            playback: rx,
            capture: tx,
        }
    }

    fn dir(&self) -> PathBuf {
        self.sys.join("kernel/config/usb_gadget/pi-dante")
    }

    /// Name of the USB controller, when the port is in peripheral mode.
    pub fn controller(&self) -> Option<String> {
        fs::read_dir(self.sys.join("class/udc"))
            .ok()?
            .flatten()
            .next()?
            .file_name()
            .into_string()
            .ok()
    }

    /// "configured" when a computer is connected.
    pub fn state(&self) -> Option<String> {
        let udc = self.controller()?;
        fs::read_to_string(self.sys.join("class/udc").join(udc).join("state"))
            .ok()
            .map(|s| s.trim().to_owned())
    }

    pub fn running(&self) -> bool {
        fs::read_to_string(self.dir().join("UDC")).is_ok_and(|s| !s.trim().is_empty())
    }

    pub fn start(&self, serial: &str) -> Result<(), String> {
        let udc = self
            .controller()
            .ok_or("the USB port is not in peripheral mode: run 'pi-dante usb enable' and reboot")?;
        // Rebuilt every time: the channel counts may have changed.
        self.stop().map_err(|e| format!("cannot remove the old USB gadget: {e}"))?;
        self.build(serial, &udc).map_err(|e| {
            let _ = self.stop();
            format!("cannot create the USB gadget: {e}")
        })
    }

    fn build(&self, serial: &str, udc: &str) -> io::Result<()> {
        let g = self.dir();
        let put = |path: &str, value: &str| -> io::Result<()> {
            fs::write(g.join(path), value).map_err(|e| io::Error::new(e.kind(), format!("{path}: {e}")))
        };
        for d in ["", "strings/0x409", "functions/uac2.usb0", "configs/c.1", "configs/c.1/strings/0x409"] {
            fs::create_dir_all(g.join(d))?;
        }
        put("idVendor", "0x1d6b")?; // Linux Foundation
        put("idProduct", "0x0101")?; // Audio Gadget
        put("bcdDevice", "0x0100")?;
        put("bcdUSB", "0x0200")?;
        put("bDeviceClass", "0xEF")?;
        put("bDeviceSubClass", "0x02")?;
        put("bDeviceProtocol", "0x01")?;
        put("strings/0x409/serialnumber", serial)?;
        put("strings/0x409/manufacturer", "pi-dante")?;
        put("strings/0x409/product", "pi-dante")?;
        // pi-dante's module (packaging/uac2) also takes a plain count, up to 64 and beyond.
        let counts = g.join("functions/uac2.usb0/p_channels").exists();
        let most = self.playback.max(self.capture);
        if !counts && most > STOCK_MAX_CHANNELS {
            return Err(io::Error::other(format!(
                "{most} channels need pi-dante's USB module (DKMS package pi-dante-uac2); the stock one takes up to {STOCK_MAX_CHANNELS}"
            )));
        }
        let mask = |n: usize| (((1u64 << n) - 1) as u32).to_string();
        // c_*: from the computer. p_*: to the computer. 0 channels leaves that direction out.
        for (side, n) in [("c", self.capture), ("p", self.playback)] {
            if counts {
                put(&format!("functions/uac2.usb0/{side}_chmask"), "0")?;
                put(&format!("functions/uac2.usb0/{side}_channels"), &n.to_string())?;
                // They do not fit a descriptor past 61 channels, and pi-dante does not apply them.
                put(&format!("functions/uac2.usb0/{side}_mute_present"), "0")?;
                put(&format!("functions/uac2.usb0/{side}_volume_present"), "0")?;
            } else {
                put(&format!("functions/uac2.usb0/{side}_chmask"), &mask(n))?;
            }
            put(&format!("functions/uac2.usb0/{side}_srate"), "48000")?;
            put(&format!("functions/uac2.usb0/{side}_ssize"), "4")?;
        }
        put("functions/uac2.usb0/c_sync", "adaptive")?;
        // Names the computer shows. Older kernels lack these files.
        for name in ["function_name", "if_ctrl_name", "clksrc_in_name", "clksrc_out_name"] {
            let _ = put(&format!("functions/uac2.usb0/{name}"), "pi-dante");
        }
        put("configs/c.1/strings/0x409/configuration", "Audio")?;
        put("configs/c.1/MaxPower", "250")?;
        symlink(g.join("functions/uac2.usb0"), g.join("configs/c.1/uac2.usb0"))?;
        put("UDC", udc)
    }

    pub fn stop(&self) -> io::Result<()> {
        let g = self.dir();
        if !g.exists() {
            return Ok(());
        }
        let _ = fs::write(g.join("UDC"), "\n");
        let _ = fs::remove_file(g.join("configs/c.1/uac2.usb0"));
        // configfs removes the attribute files with their directory.
        for d in ["configs/c.1/strings/0x409", "configs/c.1", "functions/uac2.usb0", "strings/0x409", ""] {
            let _ = fs::remove_dir(g.join(d));
        }
        if g.exists() {
            return Err(io::Error::other("the USB gadget is still in use"));
        }
        Ok(())
    }
}

/// Edit config.txt, keeping a copy of the original.
pub fn edit_boot(path: &Path, enable: bool) -> Result<bool, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let new = if enable { enable_boot(&text) } else { disable_boot(&text) };
    if new == text {
        return Ok(false);
    }
    let write = || -> io::Result<()> {
        let backup = path.with_file_name("config.txt.pi-dante-backup");
        if !backup.exists() {
            fs::write(backup, &text)?;
        }
        let tmp = path.with_file_name("config.txt.pi-dante-new");
        let mut f = fs::File::create(&tmp)?;
        io::Write::write_all(&mut f, new.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    };
    write().map(|_| true).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORIGINAL: &str = "dtparam=audio=on\n[cm5]\ndtoverlay=dwc2,dr_mode=host\n[pi5]\ndtoverlay=nospi10\n[all]\n";

    #[test]
    fn boot_setting_is_reversible() {
        for text in [ORIGINAL, "", "no newline at the end"] {
            let on = enable_boot(text);
            assert!(on.contains("dr_mode=peripheral"));
            assert_eq!(enable_boot(&on), on);
            assert_eq!(disable_boot(&on).trim_end(), text.trim_end());
        }
        assert_eq!(disable_boot(ORIGINAL), ORIGINAL);
    }

    #[test]
    fn edit_keeps_a_backup() {
        let d = std::env::temp_dir().join(format!("pi-dante-boot-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let f = d.join("config.txt");
        fs::write(&f, ORIGINAL).unwrap();
        assert!(edit_boot(&f, true).unwrap() && !edit_boot(&f, true).unwrap());
        assert_eq!(fs::read_to_string(d.join("config.txt.pi-dante-backup")).unwrap(), ORIGINAL);
        assert!(edit_boot(&f, false).unwrap());
        assert_eq!(fs::read_to_string(&f).unwrap(), ORIGINAL);
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn gadget_layout() {
        let d = std::env::temp_dir().join(format!("pi-dante-gadget-{}", std::process::id()));
        fs::create_dir_all(d.join("kernel/config/usb_gadget")).unwrap();
        let g = Gadget::new(&d, 3, 0);
        assert!(g.start("1").unwrap_err().contains("peripheral"));
        fs::create_dir_all(d.join("class/udc/1000480000.usb")).unwrap();
        g.start("123").unwrap();
        let read = |p: &str| fs::read_to_string(g.dir().join(p)).unwrap();
        assert_eq!(
            (read("functions/uac2.usb0/p_chmask"), read("functions/uac2.usb0/c_chmask"), read("UDC")),
            ("7".into(), "0".into(), "1000480000.usb".into())
        );
        assert_eq!(read("functions/uac2.usb0/if_ctrl_name"), "pi-dante");
        assert!(g.running() && g.dir().join("configs/c.1/uac2.usb0").is_symlink());
        // Starting again rebuilds it; a plain directory, unlike configfs, cannot be removed with its files.
        assert!(g.start("123").unwrap_err().contains("cannot remove the old USB gadget"));
        fs::remove_dir_all(d).unwrap();
    }

    /// A fake configfs: the function directory already has the attributes the module offers.
    fn fake(name: &str, attributes: &[&str]) -> (PathBuf, Gadget, Gadget) {
        let d = std::env::temp_dir().join(format!("pi-dante-{name}-{}", std::process::id()));
        let f = d.join("kernel/config/usb_gadget/pi-dante/functions/uac2.usb0");
        fs::create_dir_all(&f).unwrap();
        for a in attributes {
            fs::write(f.join(a), "0").unwrap();
        }
        fs::create_dir_all(d.join("class/udc/1000480000.usb")).unwrap();
        (d.clone(), Gadget::new(&d, 64, 64), Gadget::new(&d, 27, 2))
    }

    #[test]
    fn counts_with_the_pi_dante_module() {
        let (d, g, _) = fake("count", &["p_channels", "c_channels"]);
        g.build("1", "1000480000.usb").unwrap();
        let read = |p: &str| fs::read_to_string(g.dir().join("functions/uac2.usb0").join(p)).unwrap();
        // A count, not a mask: past the 27 speaker positions. Mute and volume controls do not fit
        // 64 channels in a descriptor, and pi-dante does not apply them.
        for side in ["p", "c"] {
            assert_eq!(read(&format!("{side}_channels")), "64");
            assert_eq!(read(&format!("{side}_chmask")), "0");
            assert_eq!(read(&format!("{side}_mute_present")), "0");
            assert_eq!(read(&format!("{side}_volume_present")), "0");
        }
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn stock_module_takes_up_to_27() {
        let (d, wide, narrow) = fake("stock", &[]);
        assert!(wide.build("1", "1000480000.usb").unwrap_err().to_string().contains("pi-dante-uac2"));
        narrow.build("1", "1000480000.usb").unwrap();
        let read = |p: &str| fs::read_to_string(narrow.dir().join("functions/uac2.usb0").join(p)).unwrap();
        assert_eq!((read("p_chmask"), read("c_chmask")), ("134217727".into(), "3".into()));
        fs::remove_dir_all(d).unwrap();
    }
}
