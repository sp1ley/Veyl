use serde::Serialize;
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Serialize, Clone)]
pub struct Entry {
    time: u64,
    level: &'static str,
    source: &'static str,
    message: String,
    raw: bool,
    summary: &'static str,
    count: u32,
}

const LIMIT: usize = 300;
struct Log {
    revision: u64,
    rows: VecDeque<Entry>,
}

impl Log {
    const fn new() -> Self {
        Self {
            revision: 0,
            rows: VecDeque::new(),
        }
    }

    fn push(&mut self, entry: Entry) {
        self.revision += 1;
        if let Some(last) = self.rows.back_mut()
            && last.level == entry.level
            && last.source == entry.source
            && last.raw == entry.raw
            && last.message == entry.message
            && entry.time.saturating_sub(last.time) < 2000
        {
            last.count = last.count.saturating_add(1);
            last.time = entry.time;
            return;
        }
        if self.rows.len() == LIMIT {
            self.rows.pop_front();
        }
        self.rows.push_back(entry);
    }
}

static EVENTS: Mutex<Log> = Mutex::new(Log::new());
static TRAFFIC: Mutex<Log> = Mutex::new(Log::new());

fn entries(traffic: bool) -> std::sync::MutexGuard<'static, Log> {
    if traffic { &TRAFFIC } else { &EVENTS }
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn append(traffic: bool, raw: bool, level: &'static str, source: &'static str, message: String) {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    entries(traffic).push(Entry {
        time,
        level,
        source,
        message,
        raw,
        summary: "",
        count: 1,
    });
}

pub fn record(level: &'static str, source: &'static str, message: impl Into<String>) {
    append(false, false, level, source, message.into());
}

#[tauri::command]
pub fn read_events(traffic: bool, revision: Option<u64>) -> Option<(u64, Vec<Entry>)> {
    let log = entries(traffic);
    if Some(log.revision) == revision {
        return None;
    }
    let version = log.revision;
    let mut rows = log.rows.iter().cloned().collect::<Vec<_>>();
    drop(log);
    for entry in &mut rows {
        entry.summary = summary(&entry.message);
    }
    Some((version, rows))
}

#[tauri::command]
pub fn clear_events(traffic: bool) {
    let mut log = entries(traffic);
    log.rows.clear();
    log.revision += 1;
}

fn classify(line: &str) -> (bool, &'static str) {
    // Drop the optional date/time for classification only. Never translate,
    // normalize or combine different Xray lines, including their timestamps.
    let header = line.trim_start_matches(|c: char| c.is_ascii_digit() || "/-: .".contains(c));
    if header.starts_with("[Debug]") {
        (false, "debug")
    } else if header.starts_with("[Warning]") {
        (false, "warn")
    } else if header.starts_with("[Error]")
        || header.starts_with("[Fatal]")
        || header.starts_with("Failed")
        || header.starts_with("panic:")
        || header.starts_with("fatal")
    {
        (false, "error")
    } else if header.starts_with("from ") && header.contains(" accepted ") {
        (true, "info")
    } else {
        (false, "info")
    }
}

pub fn diagnostic(line: &str) {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.is_empty() {
        return;
    }
    let (traffic, level) = classify(line);
    append(traffic, true, level, "Xray", line.into());
}

// Export only fixed labels, never fragments of an untrusted log line. Free
// text can contain unlabelled passwords, URLs, paths or opaque identifiers.
fn summary(line: &str) -> &'static str {
    let lower = line.to_lowercase();
    for (pattern, label) in [
        (" accepted udp:", "accepted UDP"),
        (" accepted tcp:", "accepted TCP"),
        (" accepted ", "accepted"),
        ("rejected", "rejected"),
        ("failed to load config", "configuration error"),
        ("failed to start", "startup error"),
        ("permission denied", "permission denied"),
        ("access is denied", "access denied"),
        ("connection refused", "connection refused"),
        ("connection reset", "connection reset"),
        ("no such host", "DNS resolution failed"),
        ("timeout", "timeout"),
        ("deadline exceeded", "deadline exceeded"),
        ("handshake", "handshake"),
        ("certificate", "certificate"),
        ("failed to dial", "dial failure"),
        ("failed to listen", "listener failure"),
        ("deprecated", "deprecated option"),
        ("wintun", "Wintun"),
        ("dns", "DNS"),
        ("kill switch", "Kill Switch"),
        (" started", "started"),
        ("запущено", "started"),
        ("отключено", "disconnected"),
        ("завершился", "process exited"),
        ("подключение", "connecting"),
    ] {
        if lower.contains(pattern) {
            return label;
        }
    }
    "[redacted]"
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_levels_and_access() {
        for (prefix, level) in [
            ("Debug", "debug"),
            ("Info", "info"),
            ("Warning", "warn"),
            ("Error", "error"),
        ] {
            assert_eq!(
                classify(&format!(
                    "2026/01/02 12:00:00.123 [{prefix}] [42] test [Error]"
                )),
                (false, level)
            );
        }
        assert_eq!(
            classify("2026/01/02 12:00:00 from tcp:127.0.0.1:55 accepted tcp:test:443"),
            (true, "info")
        );
        assert_eq!(classify("Failed to start: main"), (false, "error"));
    }

    #[test]
    fn only_exact_repeats_and_bounded() {
        let mut log = Log::new();
        let entry = |message: &str| Entry {
            time: 0,
            level: "warn",
            source: "Xray",
            message: message.into(),
            raw: true,
            summary: "",
            count: 1,
        };
        for s in ["a", "b", "b", "b "] {
            log.push(entry(s));
        }
        assert_eq!(log.rows.len(), 3);
        assert_eq!(log.rows[1].count, 2);
        for n in 0..10000 {
            log.push(entry(&n.to_string()));
        }
        assert_eq!(log.rows.len(), LIMIT);
        assert_eq!(log.revision, 10004);
    }

    #[test]
    fn secrets_are_never_exported() {
        assert_eq!(
            summary(
                "from [fd00::2]:123 accepted tcp:example.org:443 [in -> secret] email: a@b.com"
            ),
            "accepted TCP"
        );
        assert_eq!(
            summary("https://user:pass@hidden.tld/private?key=abc timeout 192.0.2.3"),
            "timeout"
        );
        assert_eq!(
            summary(r"C:\Users\alice\secret vless://password@server:443"),
            "[redacted]"
        );
    }
}
