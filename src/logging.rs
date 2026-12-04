use std::fs::OpenOptions;
use std::io::Write;

use chrono::Local;
use serde_json::json;

use crate::config;

pub fn log(level: &str, event: &str, message: &str) {
    let _ = config::ensure_dirs();
    let path = config::logs_dir().join(format!("app-{}.log", Local::now().format("%Y%m%d")));
    let line = json!({
        "ts": Local::now().format("%Y-%m-%dT%H:%M:%S").to_string(),
        "level": level,
        "event": event,
        "message": message
    });
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(file, "{}", line);
    }
}

pub fn info(event: &str, message: &str) {
    log("INFO", event, message);
}

pub fn warn(event: &str, message: &str) {
    log("WARN", event, message);
}

pub fn error(event: &str, message: &str) {
    log("ERROR", event, message);
}
