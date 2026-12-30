//! End-to-end check using two real Xray processes and an HTTP origin, all on loopback.
//! No changes to the system proxy, no Wintun, no external traffic.
use super::{Process, Session, profiles};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    thread,
    time::{Duration, Instant},
};

const WAIT: Duration = Duration::from_secs(8);
const LOCAL: &str = "127.0.0.1";
const SIZE: usize = 8 * 1024 * 1024;

pub(super) fn accept(listener: &TcpListener) -> TcpStream {
    let start = Instant::now();
    loop {
        match listener.accept() {
            Ok((socket, _)) => {
                socket.set_nonblocking(false).unwrap();
                socket.set_read_timeout(Some(WAIT)).unwrap();
                socket.set_write_timeout(Some(WAIT)).unwrap();
                return socket;
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && start.elapsed() < WAIT => {
                thread::sleep(Duration::from_millis(1))
            }
            Err(e) => panic!("Local HTTP server: {e}"),
        }
    }
}

fn transfer(port: u16, origin: TcpListener) -> (Duration, Duration) {
    let addr = origin.local_addr().unwrap();
    let server = thread::spawn(move || {
        let mut conn = accept(&origin);
        let mut request = String::new();
        BufReader::new(&conn).read_line(&mut request).unwrap();
        assert!(request.starts_with("GET /veyl "));
        write!(
            conn,
            "HTTP/1.1 200 OK\r\nContent-Length: {SIZE}\r\nConnection: close\r\n\r\n"
        )
        .unwrap();
        for n in 0..SIZE / 65536 {
            conn.write_all(&[n as u8; 65536]).unwrap();
        }
    });
    let started = Instant::now();
    let mut socket = TcpStream::connect((LOCAL, port)).unwrap();
    socket.set_read_timeout(Some(WAIT)).unwrap();
    socket.set_write_timeout(Some(WAIT)).unwrap();
    write!(
        socket,
        "GET http://{addr}/veyl HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut response = BufReader::new(socket);
    let mut line = String::new();
    response.read_line(&mut line).unwrap();
    assert!(line.contains(" 200 "), "{line}");
    let first = started.elapsed();
    loop {
        line.clear();
        assert!(response.read_line(&mut line).unwrap() > 0);
        if line == "\r\n" {
            break;
        }
    }
    let mut data = vec![0; SIZE];
    response.read_exact(&mut data).unwrap();
    let elapsed = started.elapsed();
    for (n, block) in data.chunks(65536).enumerate() {
        assert!(block.iter().all(|b| *b == n as u8))
    }
    server.join().unwrap();
    (first, elapsed)
}

#[test]
#[ignore = "requires VEYL_XRAY_DIR with official Windows Xray"]
fn vless_http() {
    let path = std::env::var("VEYL_XRAY_DIR").unwrap();
    let dir = Path::new(&path);
    let port = TcpListener::bind((LOCAL, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let id = uuid::Uuid::new_v4().to_string();
    let origin = TcpListener::bind((LOCAL, 0)).unwrap();
    origin.set_nonblocking(true).unwrap();
    let http_port = origin.local_addr().unwrap().port();
    let config = json!({
        "log":{"loglevel":"warning"},
        "inbounds":[{"listen":LOCAL,"port":port,"protocol":"vless","settings":{"clients":[{"id":id}],"decryption":"none"}}],
        "outbounds":[{"protocol":"freedom","settings":{"firewall":[
            {"action":"allow","network":"tcp","ip":[LOCAL],"port":http_port},
            {"action":"block","delay":0}
        ]}}]
    });
    let mut peer = Process::start(dir, &config, false).unwrap();
    let start = Instant::now();
    while TcpStream::connect((LOCAL, port)).is_err() {
        assert!(
            start.elapsed() < WAIT && peer.running(),
            "Local VLESS endpoint did not start"
        );
        thread::sleep(Duration::from_millis(10));
    }
    let uri =
        format!("vless://{id}@{LOCAL}:{port}?security=none&type=tcp&encryption=none#Loopback");
    let (entries, _) = profiles::parse(&uri, None, "local".into()).unwrap();
    for run in 1..=5 {
        let start = Instant::now();
        let settings = crate::portable::Settings {
            log_level: {
                use crate::portable::LogLevel::*;
                [Warning, Debug, Info, Warning, Error][run - 1]
            },
            kill_switch: run > 1,
            ..Default::default()
        };
        let session = Session::launch(
            dir,
            &entries[0],
            false,
            &Default::default(),
            &settings,
            None,
        )
        .unwrap();
        let startup = start.elapsed();
        crate::journal::clear_events(true);
        let (first, elapsed) = transfer(session.port, origin.try_clone().unwrap());
        let limit = Instant::now() + Duration::from_secs(2);
        while !serde_json::to_string(&crate::journal::read_events(true, None))
            .unwrap()
            .contains(&format!("127.0.0.1:{http_port}"))
        {
            assert!(Instant::now() < limit, "Xray access event missing");
            thread::sleep(Duration::from_millis(20));
        }
        let stop = Instant::now();
        drop(session);
        println!(
            "run={run} startup={startup:.1?} first_header={first:.1?} 8MiB={elapsed:.1?} stop={:.1?}",
            stop.elapsed()
        );
    }
}
