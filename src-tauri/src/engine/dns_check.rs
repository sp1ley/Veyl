//! Verify the Windows adapter's DNS route independently of the Xray process
//! startup message. Never fall back to another adapter or to the system resolver.
use crate::{journal, profiles::DNS_PEER};
use std::{
    io,
    net::UdpSocket,
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    thread,
    time::Duration,
};
use uuid::Uuid;

const PROBING: u8 = 0;
const HEALTHY: u8 = 1;
const TIMEOUT: u8 = 2;
const REJECTED: u8 = 3;
const ADAPTER: u8 = 4;

pub struct Check(Arc<AtomicU8>);
impl Check {
    pub fn start() -> Self {
        let state = Arc::new(AtomicU8::new(PROBING));
        let weak = Arc::downgrade(&state);
        thread::spawn(move || {
            for (attempt, seconds) in [3, 6, 8].into_iter().enumerate() {
                thread::sleep(Duration::from_millis(250));
                if weak.strong_count() == 0 {
                    return;
                }
                let result = query(Duration::from_secs(seconds)).unwrap_or(ADAPTER);
                let Some(state) = weak.upgrade() else { return };
                if result == HEALTHY {
                    state.store(result, Ordering::Release);
                    journal::record("ok", "TUN", "DNS подписки ответил через адаптер PonyX");
                    return;
                }
                if attempt == 2 {
                    state.store(result, Ordering::Release);
                    journal::record(
                        "warn",
                        "TUN",
                        match result {
                            ADAPTER => {
                                "Нет доступа к DNS через адаптер PonyX. Проверьте конфликты с другими VPN."
                            }
                            REJECTED => {
                                "DNS подписки не вернул адрес для example.com. Проверьте настройки DNS и маршруты."
                            }
                            _ => {
                                "Запрос DNS через TUN остался без ответа. Проверьте доступность сервера и DNS подписки."
                            }
                        },
                    );
                }
            }
        });
        Self(state)
    }
    pub fn status(&self) -> &'static str {
        match self.0.load(Ordering::Acquire) {
            HEALTHY => "ready",
            ADAPTER => "adapter",
            REJECTED => "rejected",
            TIMEOUT => "timeout",
            _ => "checking",
        }
    }
}

fn query(timeout: Duration) -> io::Result<u8> {
    let socket = UdpSocket::bind(("10.75.0.1", 0))?;
    socket.connect((DNS_PEER, 53))?;
    socket.set_read_timeout(Some(timeout))?;
    // Standard recursive A query. The only destination is the private TUN peer.
    let mut query =
        *b"\x00\x00\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x07example\x03com\x00\x00\x01\x00\x01";
    query[..2].copy_from_slice(&Uuid::new_v4().as_bytes()[..2]);
    socket.send(&query)?;
    let mut buf = [0u8; 1536];
    match socket.recv(&mut buf) {
        Ok(n) => Ok(answer(&buf[..n], &query[..2])),
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) =>
        {
            Ok(TIMEOUT)
        }
        Err(e) => Err(e),
    }
}
fn answer(buf: &[u8], id: &[u8]) -> u8 {
    if buf.len() < 12 || &buf[..2] != id || buf[2] & 0x80 == 0 {
        return TIMEOUT;
    }
    if buf[3] & 15 != 0 || buf[6..8] == [0, 0] {
        return REJECTED;
    }
    HEALTHY
}
#[test]
fn response_status() {
    let mut sample = [1, 2, 129, 128, 0, 1, 0, 1, 0, 0, 0, 0];
    assert_eq!(answer(&sample, &[1, 2]), HEALTHY);
    assert_eq!(answer(&sample, &[2, 1]), TIMEOUT);
    sample[3] = 131;
    assert_eq!(answer(&sample, &[1, 2]), REJECTED);
}
