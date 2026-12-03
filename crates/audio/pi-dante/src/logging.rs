//! Logs as one JSON object per line: {"timestamp","level","target","message"}.
//! The web reads them back from the journal (see pi_dante_web::logs). In a terminal, plain text.

use std::io::{IsTerminal, Write};

pub fn init() {
    let mut builder = env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info"));
    if std::io::stderr().is_terminal() {
        builder.format(|buf, record| writeln!(buf, "{}: {}", record.level(), record.args()));
    } else {
        builder.format(|buf, record| {
            let line = line(
                &buf.timestamp_micros().to_string(),
                record.level(),
                record.target(),
                &record.args().to_string(),
            );
            writeln!(buf, "{line}")
        });
    }
    builder.init();
}

fn line(timestamp: &str, level: log::Level, target: &str, message: &str) -> String {
    serde_json::json!({ "timestamp": timestamp, "level": level.as_str(), "target": target, "message": message }).to_string()
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_json_object() {
        let l = super::line("2026-12-03T08:12:44.123456Z", log::Level::Warn, "pi_dante", "a \"quoted\"\nline");
        let v: serde_json::Value = serde_json::from_str(&l).unwrap();
        assert!(!l.contains('\n'));
        assert_eq!(v["level"], "WARN");
        assert_eq!(v["target"], "pi_dante");
        assert_eq!(v["message"], "a \"quoted\"\nline");
    }
}
