//! Log lines of the pi-dante services, read from the systemd journal.
//!
//! The services log one JSON object per line ({"timestamp","level","target","message"}); older
//! text lines and systemd's own messages ("Started ...") are shown too.

use serde::Serialize;
use serde_json::Value;
use std::process::Stdio;
use tokio::process::Command;

/// Most lines one request returns (the newest ones).
pub const LIMIT: usize = 2000;

const UNITS: [&str; 5] = ["pi-dante", "pi-dante-clock", "pi-dante-audio", "pi-dante-web", "pi-dante-usb"];

#[derive(Debug, Serialize, PartialEq)]
pub struct Line {
    /// Seconds since 1970.
    pub t: f64,
    /// clock, audio, web, usb, or pi-dante for the service as a whole.
    pub service: String,
    /// error, warn, info, debug or trace.
    pub level: String,
    pub target: String,
    pub message: String,
}

/// Lines between `since` and `until` (seconds since 1970), oldest first.
pub async fn read(journalctl: &str, since: f64, until: Option<f64>, limit: usize) -> Result<Vec<Line>, String> {
    let mut cmd = Command::new(journalctl);
    cmd.args(["--output=json", "--no-pager", "--quiet"]);
    for unit in UNITS {
        cmd.arg(format!("--unit={unit}.service"));
    }
    cmd.arg(format!("--since=@{since:.6}"));
    if let Some(until) = until {
        cmd.arg(format!("--until=@{until:.6}"));
    }
    cmd.arg(format!("--lines={}", limit.min(LIMIT)));
    let out = cmd
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| format!("{journalctl}: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    // journalctl's --since is whole seconds: drop what came before.
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter_map(parse)
        .filter(|l| l.t > since)
        .collect())
}

/// One line of `journalctl --output=json`.
pub fn parse(json: &str) -> Option<Line> {
    let entry: Value = serde_json::from_str(json).ok()?;
    let field = |k: &str| entry.get(k).and_then(Value::as_str);
    let t = field("__REALTIME_TIMESTAMP")?.parse::<f64>().ok()? / 1e6;
    let unit = field("_SYSTEMD_UNIT").filter(|u| u.starts_with("pi-dante")).or(field("UNIT"))?;
    let service = unit.trim_end_matches(".service").trim_start_matches("pi-dante-").to_string();
    let message = match entry.get("MESSAGE")? {
        Value::String(s) => s.clone(),
        // Not valid UTF-8: journalctl gives the bytes.
        Value::Array(bytes) => String::from_utf8_lossy(&bytes.iter().filter_map(|b| b.as_u64().map(|b| b as u8)).collect::<Vec<_>>()).into(),
        _ => return None,
    };
    let from_priority = match field("PRIORITY").and_then(|p| p.parse::<u8>().ok()) {
        Some(0..=3) => "error",
        Some(4) => "warn",
        Some(7) => "debug",
        _ => "info",
    };
    let systemd = field("_PID") == Some("1") || field("SYSLOG_IDENTIFIER") == Some("systemd");
    let (level, target, message) = from_json(&message)
        .or_else(|| from_text(&message))
        .unwrap_or_else(|| (from_priority.into(), if systemd { "systemd".into() } else { String::new() }, message));
    Some(Line {
        t,
        service,
        level,
        target,
        message,
    })
}

/// {"timestamp","level","target","message"}, as pi-dante writes; the clock's tracing lines
/// put the original target in "log.target".
fn from_json(message: &str) -> Option<(String, String, String)> {
    let v: Value = serde_json::from_str(message.trim()).ok()?;
    let s = |k: &str| v.get(k).and_then(Value::as_str);
    let text = s("message").or_else(|| v.get("fields")?.get("message")?.as_str())?;
    let target = s("log.target")
        .or_else(|| v.get("fields")?.get("log.target")?.as_str())
        .or(s("target"))
        .unwrap_or("");
    Some((s("level")?.to_lowercase(), target.into(), text.into()))
}

/// "[2026-12-03T08:12:44Z INFO  target] message", the text format before 0.5.
fn from_text(message: &str) -> Option<(String, String, String)> {
    let rest = message.strip_prefix('[')?;
    let (head, text) = rest.split_once("] ")?;
    let mut words = head.split_whitespace();
    let _time = words.next()?;
    let level = words.next()?.to_lowercase();
    if !["error", "warn", "info", "debug", "trace"].contains(&level.as_str()) {
        return None;
    }
    Some((level, words.next().unwrap_or("").into(), text.into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(unit: &str, priority: &str, message: &str) -> String {
        serde_json::json!({
            "__REALTIME_TIMESTAMP": "1764749564123456",
            "_SYSTEMD_UNIT": unit,
            "PRIORITY": priority,
            "_PID": "1234",
            "MESSAGE": message,
        })
        .to_string()
    }

    #[test]
    fn json_lines() {
        let l = parse(&entry(
            "pi-dante-audio.service",
            "6",
            r#"{"timestamp":"2026-12-03T08:12:44.123456Z","level":"WARN","target":"inferno_aoip::flows_tx","message":"send returned error"}"#,
        ))
        .unwrap();
        assert_eq!(
            l,
            Line {
                t: 1764749564123456.0 / 1e6,
                service: "audio".into(),
                level: "warn".into(),
                target: "inferno_aoip::flows_tx".into(),
                message: "send returned error".into()
            }
        );
    }

    #[test]
    fn clock_tracing_lines() {
        let l = parse(&entry(
            "pi-dante-clock.service",
            "6",
            r#"{"timestamp":"2026-12-03T08:52:42.779928Z","level":"INFO","message":"Stepped clock by -1.5s","target":"log","log.target":"statime::filters::kalman"}"#,
        ))
        .unwrap();
        assert_eq!(
            (l.service.as_str(), l.level.as_str(), l.target.as_str()),
            ("clock", "info", "statime::filters::kalman")
        );
        assert_eq!(l.message, "Stepped clock by -1.5s");
    }

    #[test]
    fn text_and_systemd_lines() {
        let old = parse(&entry(
            "pi-dante-clock.service",
            "6",
            "[2026-12-03T08:13:09Z INFO  pi_dante_leader] giving the clock",
        ))
        .unwrap();
        assert_eq!(
            (old.level.as_str(), old.target.as_str(), old.message.as_str()),
            ("info", "pi_dante_leader", "giving the clock")
        );

        let mut systemd: Value = serde_json::from_str(&entry("init.scope", "3", "pi-dante-audio.service: Failed with result 'exit-code'.")).unwrap();
        systemd["UNIT"] = "pi-dante-audio.service".into();
        systemd["_PID"] = "1".into();
        let l = parse(&systemd.to_string()).unwrap();
        assert_eq!((l.service.as_str(), l.level.as_str(), l.target.as_str()), ("audio", "error", "systemd"));

        let whole = parse(&entry("pi-dante.service", "6", "plain")).unwrap();
        assert_eq!((whole.service.as_str(), whole.level.as_str()), ("pi-dante", "info"));
    }

    #[test]
    fn bytes_and_junk() {
        let mut v: Value = serde_json::from_str(&entry("pi-dante-web.service", "6", "")).unwrap();
        v["MESSAGE"] = serde_json::json!([104, 105, 255]);
        assert_eq!(parse(&v.to_string()).unwrap().message, "hi\u{fffd}");
        assert!(parse("not json").is_none());
        assert!(parse(&entry("ssh.service", "6", "x")).is_none());
    }
}
