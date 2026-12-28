use crate::{Result, journal, platform, profiles};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    os::windows::{io::OwnedHandle, process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW};
mod dns_check;

const FAIL: &str = "Не удалось запустить Xray. Проверьте конфигурацию и файлы ядра.";
fn drain(input: impl Read + Send + 'static, ready: Option<mpsc::Sender<()>>) {
    thread::spawn(move || {
        let mut reader = BufReader::new(input);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            let Ok(size) = reader.by_ref().take(16384).read_until(b'\n', &mut buf) else {
                break;
            };
            if size == 0 {
                break;
            }
            let line = String::from_utf8_lossy(&buf);
            if let Some(tx) = &ready
                && line.contains("Xray ")
                && line.contains(" started")
            {
                let _ = tx.send(());
            }
            journal::diagnostic(&line);
        }
    });
}

struct Process {
    child: Child,
    _job: OwnedHandle,
}
impl Process {
    fn start(dir: &Path, cfg: &Value, test: bool) -> Result<Self> {
        let mut command = Command::new(dir.join("xray.exe"));
        command
            .current_dir(dir)
            .env("XRAY_LOCATION_ASSET", dir)
            .args(["run", "-format", "json", "-c", "stdin:"])
            .creation_flags((CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP).0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if test {
            command.arg("-test");
        }
        let mut child = command.spawn().map_err(|_| FAIL)?;
        let job = platform::job(&child).map_err(|_| {
            let _ = child.kill();
            let _ = child.wait();
            FAIL
        })?;
        drain(child.stderr.take().unwrap(), None);
        let mut process = Self { child, _job: job };
        let mut stdin = process.child.stdin.take().ok_or(FAIL)?;
        stdin
            .write_all(&serde_json::to_vec(cfg).map_err(|_| FAIL)?)
            .map_err(|_| FAIL)?;
        drop(stdin);
        Ok(process)
    }
    fn wait(&mut self, timeout: Duration) -> Result<bool> {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            if let Some(code) = self.child.try_wait().map_err(|_| FAIL)? {
                return Ok(code.success());
            }
            thread::sleep(Duration::from_millis(40));
        }
        Err("Истекло время ожидания Xray".into())
    }
    fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}
impl Drop for Process {
    fn drop(&mut self) {
        if self.running() {
            platform::interrupt(self.child.id());
            if self.wait(Duration::from_millis(1500)).is_err() {
                let _ = self.child.kill();
                let _ = self.child.wait();
            }
        }
    }
}

pub fn test(dir: &Path, cfg: &Value) -> Result<()> {
    let mut process = Process::start(dir, cfg, true)?;
    let stdout = process.child.stdout.take().unwrap();
    drain(stdout, None);
    if !process.wait(Duration::from_secs(12))? {
        return Err("Xray отклонил конфигурацию. Проверьте параметры профиля и базы Geo.".into());
    }
    Ok(())
}

pub struct Session {
    dns: Option<dns_check::Check>,
    process: Process,
    pub id: String,
    pub tun: bool,
    pub port: u16,
    pub since: Instant,
}
impl Session {
    pub fn dns_status(&self) -> Option<&'static str> {
        self.dns.as_ref().map(dns_check::Check::status)
    }
    pub fn running(&mut self) -> bool {
        self.process.running()
    }
    pub fn launch(
        dir: &Path,
        profile: &profiles::Profile,
        tun: bool,
        sites: &[String],
    ) -> Result<Self> {
        if tun && !platform::admin() {
            return Err("Для TUN запустите Veyl от имени администратора.".into());
        }
        let port = if tun {
            0
        } else {
            TcpListener::bind(("127.0.0.1", 0))
                .and_then(|l| l.local_addr())
                .map_err(|_| "Нет свободного порта")?
                .port()
        };
        let mut config = profiles::runtime(profile, tun, port, "veyl-in");
        crate::bypass::apply(&mut config, sites)?;
        test(dir, &config)?;
        journal::record("info", "Xray", "Конфигурация прошла проверку");
        let mut process = Process::start(dir, &config, false)?;
        let output = process.child.stdout.take().unwrap();
        let (tx, rx) = mpsc::channel();
        drain(output, Some(tx));
        if rx.recv_timeout(Duration::from_secs(15)).is_err() || !process.running() {
            return Err(if tun {
                "Не удалось запустить TUN. Проверьте права администратора и Wintun."
            } else {
                FAIL
            }
            .into());
        }
        let dns = (tun && config["inbounds"][0]["settings"]["dns"][0] == profiles::DNS_PEER)
            .then(dns_check::Check::start);
        Ok(Self {
            dns,
            process,
            id: profile.id.clone(),
            tun,
            port,
            since: Instant::now(),
        })
    }
}

#[cfg(test)]
mod local_transfer;
#[cfg(test)]
mod tun_test;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires VEYL_XRAY_DIR with official Windows Xray"]
    fn loopback() {
        let path = std::env::var("VEYL_XRAY_DIR").unwrap();
        let dir = Path::new(&path);
        let sample = "vless://9a2c5334-420d-4413-bf69-21b07f611f48@example.org:443?security=tls&type=ws&path=%2Fa#Example";
        let profile = profiles::parse(sample, None, "test".into())
            .unwrap()
            .0
            .remove(0);
        test(dir, &profiles::runtime(&profile, true, 0, "veyl-in")).unwrap();
        let reality = "vless://9a2c5334-420d-4413-bf69-21b07f611f48@example.org:443?security=reality&type=tcp&flow=xtls-rprx-vision&pbk=Retyj0mFgp0mZCxA4VqOU3R5kbWUx1jrv4CkDRXjTGI&sni=example.org&sid=aa";
        let p = profiles::parse(reality, None, "test".into())
            .unwrap()
            .0
            .remove(0);
        test(dir, &profiles::runtime(&p, false, 12224, "veyl-in")).unwrap();
        let session = Session::launch(dir, &profile, false, &[]).unwrap();
        let address = ("127.0.0.1", session.port);
        std::net::TcpStream::connect(address).unwrap();
        drop(session);
        TcpListener::bind(address).unwrap();
    }
}
