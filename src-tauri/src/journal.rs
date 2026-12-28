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
    count: u32,
}

static EVENTS: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());
static TRAFFIC: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());
const LIMIT: usize = 300;

pub fn record(level: &'static str, source: &'static str, message: impl Into<String>) {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64;
    let message = message.into();
    let mut list = EVENTS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(last) = list.front_mut()
        && last.level == level
        && last.source == source
        && last.message == message
        && time.saturating_sub(last.time) < 2000
    {
        last.count = last.count.saturating_add(1);
        last.time = time;
        return;
    }
    list.push_front(Entry {
        time,
        level,
        source,
        message,
        count: 1,
    });
    list.truncate(LIMIT);
}

fn entries(traffic: bool) -> std::sync::MutexGuard<'static, VecDeque<Entry>> {
    if traffic { &TRAFFIC } else { &EVENTS }
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

#[tauri::command]
pub fn read_events(traffic: bool) -> Vec<Entry> {
    entries(traffic).iter().rev().cloned().collect()
}
#[tauri::command]
pub fn clear_events(traffic: bool) {
    entries(traffic).clear()
}

// Parse only the socket endpoints and routing tags. Ignore paths, queries,
// credential fields and everything after the route (e.g. email, user IDs).
fn access(line: &str) -> Option<String> {
    let (_, line) = line.split_once("from ")?;
    let (source, rest) = line.split_once(" accepted ")?;
    let source = source
        .trim()
        .trim_start_matches("tcp:")
        .trim_start_matches("udp:");
    let src = source.parse::<std::net::SocketAddr>().ok()?;
    let mut parts = rest.split_whitespace();
    let raw = parts.next()?;
    let transport = if raw.starts_with("udp:") {
        "udp"
    } else {
        "tcp"
    };
    let raw = raw.split_once("://").map_or(raw, |(_, v)| v);
    let addr = raw
        .trim_start_matches("tcp:")
        .trim_start_matches("udp:")
        .trim_start_matches("//")
        .split(['/', '?', '#'])
        .next()?
        .rsplit('@')
        .next()?;
    if addr.is_empty()
        || addr.len() > 265
        || !addr
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-:[]_".contains(&b))
    {
        return None;
    }
    let mut message = format!("from {src} accepted {transport}:{addr}");
    if let Some((_, tail)) = rest.split_once(" [")
        && let Some((route, _)) = tail.split_once(']')
        && route.len() <= 96
        && !route.is_empty()
        && route
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b" -_>.|".contains(&b))
        && !route
            .split_whitespace()
            .any(|tag| uuid::Uuid::parse_str(tag).is_ok())
    {
        message.push_str(&format!(" [{route}]"));
    }
    Some(message)
}

#[test]
fn access_excludes_secrets() {
    let line = "from 127.0.0.1:1345 accepted https://user:key@example.org:443/private?secret [ponyx-in -> proxy] email: hidden";
    assert_eq!(
        access(line).unwrap(),
        "from 127.0.0.1:1345 accepted tcp:example.org:443 [ponyx-in -> proxy]"
    );
    assert!(access("from server invalid config").is_none());
}

// A raw diagnostic may contain destinations, UUIDs, subscription URLs or passwords.
// Only fixed categories ever leave this function.
fn classify(line: &str) -> Option<(&'static str, &'static str)> {
    let s = line.to_ascii_lowercase();
    if s.contains("xray ") && s.contains(" started") {
        return None;
    }
    let error = s.contains("[error]") || s.contains("failed to start") || s.contains("fatal");
    let msg = if s.contains("access is denied") || s.contains("permission denied") {
        "Недостаточно прав для запуска"
    } else if s.contains("wintun") && (error || s.contains("fail")) {
        "Не удалось открыть адаптер Wintun"
    } else if s.contains("failed to load") && (s.contains("geosite") || s.contains("geoip")) {
        "Ошибка загрузки баз Geo"
    } else if s.contains("no such host")
        || s.contains("failed to lookup")
        || s.contains("dns") && s.contains("fail")
    {
        "Не удалось разрешить имя через DNS"
    } else if s.contains("timeout") || s.contains("deadline exceeded") {
        "Сервер не ответил вовремя"
    } else if s.contains("connection refused") || s.contains("actively refused") {
        "Сервер отклонил соединение"
    } else if s.contains("handshake")
        || s.contains("certificate")
        || s.contains("reality") && s.contains("invalid")
    {
        "Ошибка защищённого соединения. Проверьте TLS и REALITY"
    } else if s.contains("address already in use") || s.contains("failed to listen") {
        "Не удалось открыть локальный порт"
    } else if s.contains("failed to find an available destination") || s.contains("failed to dial")
    {
        "Не удалось установить исходящее соединение"
    } else if s.contains("failed to load config") || s.contains("failed to build config") {
        "Ошибка параметров конфигурации"
    } else if s.contains("deprecated") {
        "В профиле используются устаревшие параметры"
    } else if error {
        "Ошибка ядра при обработке конфигурации или соединения"
    } else if s.contains("[warning]") {
        "Ядро сообщило о предупреждении"
    } else {
        return None;
    };
    Some((if error { "error" } else { "warn" }, msg))
}
pub fn diagnostic(line: &str) {
    if let Some(message) = access(line) {
        let mut list = entries(true);
        list.push_front(Entry {
            time: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64,
            level: "info",
            source: "Xray",
            message,
            count: 1,
        });
        list.truncate(LIMIT);
    } else if let Some((level, msg)) = classify(line) {
        record(level, "Xray", msg)
    }
}
#[test]
fn diagnostics_exclude_remote_data() {
    assert_eq!(classify("[Warning] Xray 1.0 started"), None);
    assert_eq!(
        classify("[Warning] refused https://example.org/key?private timeout"),
        Some(("warn", "Сервер не ответил вовремя"))
    );
    assert_eq!(
        classify("from example.org accepted tcp:example.org:443"),
        None
    );
    assert_eq!(
        classify("[Error] failed to listen at secret"),
        Some(("error", "Не удалось открыть локальный порт"))
    );
}
