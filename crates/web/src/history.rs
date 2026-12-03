//! The last hour of health readings, one per second, for the charts.

use crate::system::System;
use pi_dante_control::AudioStatus;
use serde_json::{json, Value};
use std::collections::VecDeque;

pub const KEEP: usize = 3600;

/// One reading. `None` where the value was not available.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Point {
    /// Unix time in seconds.
    pub t: u64,
    pub cores: Vec<f64>,
    pub temperature_c: Option<f64>,
    pub power_w: Option<f64>,
    pub memory_used: Option<u64>,
    pub rx_bps: Option<f64>,
    pub tx_bps: Option<f64>,
    pub undervoltage: bool,
    pub offset_ns: Option<f64>,
    pub delay_ns: Option<f64>,
    pub drift_in_ppm: Option<f64>,
    pub drift_out_ppm: Option<f64>,
    pub xruns: Option<u64>,
    pub resyncs: Option<u64>,
}

impl Point {
    pub fn new(t: u64, system: &System, audio: Option<&AudioStatus>, clock: Option<&Value>) -> Self {
        // The interface that carries the audio: the busiest one that is up.
        let net = system
            .network
            .iter()
            .filter(|n| n.up)
            .max_by(|a, b| (a.rx_bps + a.tx_bps).total_cmp(&(b.rx_bps + b.tx_bps)));
        // The clock service reports nanoseconds scaled by 2^32, and only while following.
        let following = clock.is_some_and(|c| c["port_state"] == "Slave");
        let ns = |key: &str| clock.filter(|_| following).and_then(|c| c[key].as_f64()).map(|v| v / 4294967296.0);
        let usb = audio.and_then(|a| a.usb.as_ref());
        Self {
            t,
            cores: system.cores.clone(),
            temperature_c: system.temperature_c,
            power_w: system.power_w,
            memory_used: system.memory.as_ref().map(|m| m.used),
            rx_bps: net.map(|n| n.rx_bps),
            tx_bps: net.map(|n| n.tx_bps),
            undervoltage: system.throttled.as_ref().is_some_and(|t| t.undervoltage),
            offset_ns: ns("offset"),
            delay_ns: ns("delay"),
            drift_in_ppm: usb.filter(|u| u.capture.active).map(|u| u.capture.drift_ppm),
            drift_out_ppm: usb.filter(|u| u.playback.active).map(|u| u.playback.drift_ppm),
            xruns: usb.map(|u| u.capture.xruns + u.playback.xruns),
            resyncs: usb.map(|u| u.capture.resyncs + u.playback.resyncs),
        }
    }
}

#[derive(Default)]
pub struct History {
    points: VecDeque<Point>,
}

impl History {
    pub fn push(&mut self, p: Point) {
        if self.points.back().is_some_and(|last| last.t >= p.t) {
            return;
        }
        if self.points.len() == KEEP {
            self.points.pop_front();
        }
        self.points.push_back(p);
    }

    pub fn len(&self) -> usize {
        self.points.len()
    }

    pub fn is_empty(&self) -> bool {
        self.points.is_empty()
    }

    /// One array per series, the way chart libraries take them. Only points after `since`.
    pub fn columns(&self, since: u64) -> Value {
        let p: Vec<&Point> = self.points.iter().filter(|p| p.t > since).collect();
        let cores = p.iter().map(|p| p.cores.len()).max().unwrap_or(0);
        let col = |f: &dyn Fn(&Point) -> Value| Value::Array(p.iter().map(|x| f(x)).collect());
        json!({
            "t": col(&|x| json!(x.t)),
            "cores": (0..cores).map(|c| col(&|x| json!(x.cores.get(c)))).collect::<Vec<_>>(),
            "temperature_c": col(&|x| json!(x.temperature_c)),
            "power_w": col(&|x| json!(x.power_w)),
            "memory_used": col(&|x| json!(x.memory_used)),
            "rx_bps": col(&|x| json!(x.rx_bps)),
            "tx_bps": col(&|x| json!(x.tx_bps)),
            "undervoltage": col(&|x| json!(x.undervoltage)),
            "offset_ns": col(&|x| json!(x.offset_ns)),
            "delay_ns": col(&|x| json!(x.delay_ns)),
            "drift_in_ppm": col(&|x| json!(x.drift_in_ppm)),
            "drift_out_ppm": col(&|x| json!(x.drift_out_ppm)),
            "xruns": col(&|x| json!(x.xruns)),
            "resyncs": col(&|x| json!(x.resyncs)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(t: u64) -> Point {
        Point {
            t,
            cores: vec![t as f64, 1.0],
            ..Default::default()
        }
    }

    #[test]
    fn keeps_the_last_hour() {
        let mut h = History::default();
        for t in 1..=KEEP as u64 + 10 {
            h.push(at(t));
        }
        assert_eq!(h.len(), KEEP);
        let c = h.columns(0);
        assert_eq!(c["t"][0], 11);
        assert_eq!(c["cores"][0][0], 11.0);
        assert_eq!(c["cores"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn ignores_repeated_times_and_filters_by_time() {
        let mut h = History::default();
        h.push(at(5));
        h.push(at(5));
        h.push(at(4));
        h.push(at(6));
        assert_eq!(h.len(), 2);
        assert_eq!(h.columns(5)["t"], json!([6]));
    }

    #[test]
    fn reads_clock_only_while_following() {
        let s = System::default();
        let raw = 1500.0 * 4294967296.0;
        let follow = json!({ "port_state": "Slave", "offset": raw, "delay": raw });
        assert_eq!(Point::new(1, &s, None, Some(&follow)).offset_ns, Some(1500.0));
        let listen = json!({ "port_state": "Listening", "offset": raw });
        assert_eq!(Point::new(1, &s, None, Some(&listen)).offset_ns, None);
    }
}
