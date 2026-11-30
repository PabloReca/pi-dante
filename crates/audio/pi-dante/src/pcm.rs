//! Small safe wrapper over the ALSA calls the daemon needs.

use alsa_sys_all::*;
use std::ffi::{CStr, CString};

pub struct Pcm {
    handle: *mut snd_pcm_t,
    channels: usize,
}

// The handle is only used by the thread that owns the Pcm.
unsafe impl Send for Pcm {}

fn check(code: i64, what: &str) -> Result<i64, String> {
    if code < 0 {
        let msg = unsafe { CStr::from_ptr(snd_strerror(code as i32)) };
        return Err(format!("{what}: {}", msg.to_string_lossy()));
    }
    Ok(code)
}

impl Pcm {
    /// Open interleaved S32_LE. `buffer` and `period` are in frames.
    pub fn open(device: &str, capture: bool, channels: usize, rate: u32, period: usize, buffer: usize) -> Result<Self, String> {
        let name = CString::new(device).map_err(|e| e.to_string())?;
        let stream = if capture { SND_PCM_STREAM_CAPTURE } else { SND_PCM_STREAM_PLAYBACK };
        let mut handle = std::ptr::null_mut();
        unsafe {
            check(snd_pcm_open(&mut handle, name.as_ptr(), stream, SND_PCM_NONBLOCK as i32) as i64, "open")?;
            let pcm = Pcm { handle, channels };
            let mut hw = std::ptr::null_mut();
            check(snd_pcm_hw_params_malloc(&mut hw) as i64, "hw params")?;
            let r = pcm.set_hw(hw, rate, period, buffer);
            snd_pcm_hw_params_free(hw);
            r?;
            let mut sw = std::ptr::null_mut();
            check(snd_pcm_sw_params_malloc(&mut sw) as i64, "sw params")?;
            let r = pcm.set_sw(sw, period, buffer, capture);
            snd_pcm_sw_params_free(sw);
            r?;
            Ok(pcm)
        }
    }

    unsafe fn set_hw(&self, hw: *mut snd_pcm_hw_params_t, rate: u32, period: usize, buffer: usize) -> Result<(), String> {
        let h = self.handle;
        check(snd_pcm_hw_params_any(h, hw) as i64, "hw any")?;
        check(snd_pcm_hw_params_set_access(h, hw, SND_PCM_ACCESS_RW_INTERLEAVED) as i64, "access")?;
        check(snd_pcm_hw_params_set_format(h, hw, SND_PCM_FORMAT_S32_LE) as i64, "format S32_LE")?;
        check(snd_pcm_hw_params_set_channels(h, hw, self.channels as u32) as i64, "channels")?;
        check(snd_pcm_hw_params_set_rate(h, hw, rate, 0) as i64, "rate")?;
        let mut p = period as snd_pcm_uframes_t;
        check(snd_pcm_hw_params_set_period_size_near(h, hw, &mut p, std::ptr::null_mut()) as i64, "period")?;
        let mut b = buffer as snd_pcm_uframes_t;
        check(snd_pcm_hw_params_set_buffer_size_near(h, hw, &mut b) as i64, "buffer")?;
        check(snd_pcm_hw_params(h, hw) as i64, "apply hw params")?;
        Ok(())
    }

    unsafe fn set_sw(&self, sw: *mut snd_pcm_sw_params_t, period: usize, buffer: usize, capture: bool) -> Result<(), String> {
        let h = self.handle;
        check(snd_pcm_sw_params_current(h, sw) as i64, "sw current")?;
        check(snd_pcm_sw_params_set_avail_min(h, sw, period as snd_pcm_uframes_t) as i64, "avail min")?;
        let threshold = if capture { 1 } else { buffer - period };
        check(snd_pcm_sw_params_set_start_threshold(h, sw, threshold as snd_pcm_uframes_t) as i64, "start threshold")?;
        check(snd_pcm_sw_params(h, sw) as i64, "apply sw params")?;
        Ok(())
    }

    pub fn start(&self) -> Result<(), String> {
        unsafe { check(snd_pcm_start(self.handle) as i64, "start").map(|_| ()) }
    }

    pub fn recover(&self) -> Result<(), String> {
        unsafe {
            snd_pcm_drop(self.handle);
            check(snd_pcm_prepare(self.handle) as i64, "prepare").map(|_| ())
        }
    }

    /// True when a period is ready, false on timeout.
    pub fn wait(&self, ms: i32) -> Result<bool, String> {
        unsafe { check(snd_pcm_wait(self.handle, ms) as i64, "wait").map(|r| r > 0) }
    }

    pub fn available(&self) -> Result<usize, String> {
        unsafe { check(snd_pcm_avail(self.handle) as i64, "avail").map(|n| n as usize) }
    }

    pub fn read(&self, buf: &mut [i32]) -> Result<usize, String> {
        let frames = (buf.len() / self.channels) as snd_pcm_uframes_t;
        unsafe { check(snd_pcm_readi(self.handle, buf.as_mut_ptr().cast(), frames) as i64, "read").map(|n| n as usize) }
    }

    pub fn write(&self, buf: &[i32]) -> Result<usize, String> {
        let frames = (buf.len() / self.channels) as snd_pcm_uframes_t;
        unsafe { check(snd_pcm_writei(self.handle, buf.as_ptr().cast(), frames) as i64, "write").map(|n| n as usize) }
    }
}

impl Drop for Pcm {
    fn drop(&mut self) {
        unsafe {
            snd_pcm_close(self.handle);
        }
    }
}
