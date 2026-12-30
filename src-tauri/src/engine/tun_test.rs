//! Exercise the dispatcher with the same destination and inbound tag a TUN
//! would supply. No Windows adapter is created. All sockets stay on loopback.
use super::{Process, drain, profiles};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream, UdpSocket},
    path::Path,
    sync::mpsc,
    time::Duration,
};

const LOCAL: &str = "127.0.0.1";
const WAIT: Duration = Duration::from_secs(3);

fn start(dir: &Path, mut config: Value, dest: &str, port: u16) -> (Process, u16) {
    let local = TcpListener::bind((LOCAL, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let inbound = &mut config["inbounds"][0];
    inbound["protocol"] = json!("tunnel");
    inbound["listen"] = json!(LOCAL);
    inbound["port"] = json!(local);
    inbound["settings"] =
        json!({"rewriteAddress":dest,"rewritePort":port,"allowedNetwork":"tcp,udp"});
    let mut process = Process::start(dir, &config, false).unwrap();
    let (tx, rx) = mpsc::channel();
    drain(process.child.stdout.take().unwrap(), Some(tx));
    rx.recv_timeout(WAIT).expect("loopback Xray start");
    (process, local)
}

fn dns(port: u16, tcp: bool) -> bool {
    let request =
        b"\x41\x55\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x04veyl\x04test\x00\x00\x01\x00\x01";
    let mut answer = [0u8; 1024];
    let size = if tcp {
        let mut sock = TcpStream::connect((LOCAL, port)).unwrap();
        sock.set_read_timeout(Some(WAIT)).unwrap();
        sock.write_all(&(request.len() as u16).to_be_bytes())
            .unwrap();
        sock.write_all(request).unwrap();
        let mut header = [0u8; 2];
        if sock.read_exact(&mut header).is_err() {
            return false;
        }
        let n = u16::from_be_bytes(header) as usize;
        sock.read_exact(&mut answer[..n]).unwrap();
        n
    } else {
        let sock = UdpSocket::bind((LOCAL, 0)).unwrap();
        sock.set_read_timeout(Some(Duration::from_millis(1100)))
            .unwrap();
        sock.send_to(request, (LOCAL, port)).unwrap();
        sock.recv(&mut answer).unwrap_or_default()
    };
    size > 12
        && answer[..2] == request[..2]
        && answer[3] & 15 == 0
        && answer[..size].ends_with(&[192, 0, 2, 47])
}

fn destination(proxy: &TcpListener, port: u16) -> String {
    let mut browser = TcpStream::connect((LOCAL, port)).unwrap();
    browser
        .write_all(b"GET / HTTP/1.1\r\nHost: veyl.test\r\nConnection: close\r\n\r\n")
        .unwrap();
    proxy.set_nonblocking(true).unwrap();
    let mut stream = super::local_transfer::accept(proxy);
    stream.set_read_timeout(Some(WAIT)).unwrap();
    let mut auth = [0; 2];
    stream.read_exact(&mut auth).unwrap();
    assert_eq!(auth[0], 5);
    stream.read_exact(&mut vec![0; auth[1] as usize]).unwrap();
    stream.write_all(&[5, 0]).unwrap();
    let mut header = [0; 4];
    stream.read_exact(&mut header).unwrap();
    match header[3] {
        1 => {
            let mut b = [0; 4];
            stream.read_exact(&mut b).unwrap();
            std::net::Ipv4Addr::from(b).to_string()
        }
        3 => {
            let mut n = [0];
            stream.read_exact(&mut n).unwrap();
            let mut b = vec![0; n[0] as usize];
            stream.read_exact(&mut b).unwrap();
            String::from_utf8(b).unwrap()
        }
        _ => panic!("Unexpected destination type"),
    }
}

#[test]
#[ignore = "uses the official Xray binary, no real VPN or internet"]
fn tun_dispatch() {
    let path = std::env::var("VEYL_XRAY_DIR").unwrap();
    let dir = Path::new(&path);
    let proxy = TcpListener::bind((LOCAL, 0)).unwrap();
    let raw = json!({
        "inbounds":[{"protocol":"socks","sniffing":{"enabled":true,"routeOnly":false,"destOverride":["http","tls"]}}],
        "dns":{"hosts":{"veyl.test":"192.0.2.47"},"servers":["https://192.0.2.1/dns-query"],"queryStrategy":"UseIP"},
        "outbounds":[{"protocol":"socks","tag":"proxy","settings":{"address":LOCAL,"port":proxy.local_addr().unwrap().port()}},{"tag":"block","protocol":"blackhole"}],
        "routing":{"domainStrategy":"IPIfNonMatch","rules":[
            {"type":"field","network":"udp","port":"443","outboundTag":"block"},
            {"type":"field","port":"80","outboundTag":"proxy"},
            {"type":"field","network":"tcp,udp","outboundTag":"block"}
        ]}
    });
    let profile = profiles::parse(&raw.to_string(), None, "test".into())
        .unwrap()
        .0
        .remove(0);
    for legacy in [true, false] {
        let mut config = profiles::runtime(&profile, true, 0, "veyl-in");
        if legacy {
            config["routing"] = raw["routing"].clone();
            config["outbounds"] = raw["outbounds"].clone();
            config["inbounds"][0]["sniffing"]["routeOnly"] = json!(true);
            config["inbounds"][0]["settings"]["dns"] = json!(["1.1.1.1"]);
        }
        let peer = config["inbounds"][0]["settings"]["dns"][0]
            .as_str()
            .unwrap();
        let (_dns, port) = start(dir, config.clone(), peer, 53);
        let udp_ok = dns(port, false);
        assert_eq!(udp_ok, !legacy, "DNS via UDP");
        if !legacy {
            assert!(dns(port, true), "DNS via TCP")
        }
        let (_web, port) = start(dir, config, "192.0.2.47", 80);
        let observed = destination(&proxy, port);
        println!("legacy={legacy} DNS={udp_ok} upstream destination={observed}");
        assert_eq!(observed, if legacy { "192.0.2.47" } else { "veyl.test" });
    }
}

#[test]
#[ignore = "requires VEYL_XRAY_DIR, all traffic stays on loopback"]
fn direct_process_has_priority() {
    let path = std::env::var("VEYL_XRAY_DIR").unwrap();
    let dir = Path::new(&path);
    let exe = std::env::current_exe().unwrap();
    let name = exe.file_name().unwrap().to_str().unwrap();
    let profile = profiles::parse(
        r#"{"outbounds":[{"protocol":"blackhole","tag":"deny"}]}"#,
        None,
        "local".into(),
    )
    .unwrap()
    .0
    .remove(0);
    for tun in [false, true] {
        for app in ["NoSuchVeylProcess.exe", name] {
            let origin = TcpListener::bind((LOCAL, 0)).unwrap();
            origin.set_nonblocking(true).unwrap();
            let dest = origin.local_addr().unwrap();
            let bypass = crate::bypass::Rules {
                sites: vec![],
                apps: vec![app.into()],
            };
            let _tunnel;
            let _proxy;
            let port = if tun {
                let mut config = profiles::runtime(&profile, true, 0, "veyl-in");
                crate::bypass::apply(&mut config, &bypass).unwrap();
                super::test(dir, &config).unwrap();
                let (process, port) = start(dir, config, LOCAL, dest.port());
                _tunnel = process;
                port
            } else {
                _proxy = super::Session::launch(
                    dir,
                    &profile,
                    false,
                    &bypass,
                    &Default::default(),
                    None,
                )
                .unwrap();
                _proxy.port
            };
            let mut socket = TcpStream::connect((LOCAL, port)).unwrap();
            socket.set_read_timeout(Some(WAIT)).unwrap();
            write!(
                socket,
                "GET http://{dest}/ HTTP/1.1\r\nHost: {dest}\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            if app == name {
                let mut stream = super::local_transfer::accept(&origin);
                let mut prefix = [0; 4];
                stream.read_exact(&mut prefix).unwrap();
                assert_eq!(&prefix, b"GET ");
            } else {
                let _ = socket.read(&mut [0; 16]);
                assert!(origin.accept().is_err());
            }
            if tun {
                let udp = UdpSocket::bind(dest).unwrap();
                udp.set_read_timeout(Some(Duration::from_secs(1))).unwrap();
                let client = UdpSocket::bind((LOCAL, 0)).unwrap();
                client.send_to(b"veyl", (LOCAL, port)).unwrap();
                let mut buf = [0; 32];
                let received = udp.recv(&mut buf).unwrap_or_default();
                assert_eq!(
                    &buf[..received],
                    if app == name { &b"veyl"[..] } else { &[] }
                );
            }
        }
    }
}

#[test]
#[ignore = "requires VEYL_XRAY_DIR, all traffic stays on loopback"]
fn direct_site_has_priority() {
    let path = std::env::var("VEYL_XRAY_DIR").unwrap();
    let dir = Path::new(&path);
    let raw = json!({
        "outbounds":[{"protocol":"blackhole","tag":"deny"}],
        "routing":{"rules":[{"type":"field","network":"tcp,udp","outboundTag":"deny"}]}
    });
    let profile = profiles::parse(&raw.to_string(), None, "local".into())
        .unwrap()
        .0
        .remove(0);
    for tun in [true, false] {
        let origin = TcpListener::bind((LOCAL, 0)).unwrap();
        origin.set_nonblocking(true).unwrap();
        let mut config = profiles::runtime(&profile, tun, 1080, "veyl-in");
        crate::bypass::apply(
            &mut config,
            &crate::bypass::Rules {
                sites: vec![
                    "veyl.test".into(),
                    "google".into(),
                    "youtube".into(),
                    "discord".into(),
                ],
                apps: vec!["Discord.exe".into()],
            },
        )
        .unwrap();
        if tun {
            profiles::protected_dns(&mut config).unwrap();
        }
        super::test(dir, &config).unwrap();
        assert_eq!(config["inbounds"][0]["sniffing"]["routeOnly"], true);
        let (_process, port) = start(dir, config, LOCAL, origin.local_addr().unwrap().port());
        let request = |host: &str| {
            let mut socket = TcpStream::connect((LOCAL, port)).unwrap();
            socket.set_read_timeout(Some(WAIT)).unwrap();
            write!(
                socket,
                "GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n"
            )
            .unwrap();
            socket
        };
        let mut other = request("notveyl.test");
        let _ = other.read(&mut [0; 16]);
        assert!(origin.accept().is_err());
        for host in [
            "www.veyl.test",
            "www.google.com",
            "www.youtube.com",
            "discord.com",
        ] {
            let _allowed = request(host);
            let mut stream = super::local_transfer::accept(&origin);
            let mut prefix = [0; 5];
            stream.read_exact(&mut prefix).unwrap();
            assert_eq!(&prefix, b"GET /");
        }
    }
}
