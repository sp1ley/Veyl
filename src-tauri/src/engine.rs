use crate::{Result, journal, kill_switch, platform, portable::Settings, profiles};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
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
    pub adapter: Option<u64>,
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
            && self
                .adapter
                .is_none_or(|id| kill_switch::adapter() == Some(id))
    }
    pub fn launch(
        dir: &Path,
        profile: &profiles::Profile,
        tun: bool,
        rules: &crate::bypass::Rules,
        settings: &Settings,
        reuse: Option<u16>,
    ) -> Result<Self> {
        if tun && !platform::admin() {
            return Err("Для TUN запустите Veyl от имени администратора.".into());
        }
        let port = if tun {
            0
        } else {
            TcpListener::bind(("127.0.0.1", reuse.unwrap_or(0)))
                .and_then(|l| l.local_addr())
                .map_err(|_| "Нет свободного порта")?
                .port()
        };
        let mut config = profiles::runtime(profile, tun, port, "veyl-in");
        crate::bypass::apply(&mut config, rules)?;
        config["log"]["loglevel"] = serde_json::json!(settings.log_level);
        if tun && settings.kill_switch {
            profiles::protected_dns(&mut config)?;
        }
        test(dir, &config)?;
        journal::record("info", "Xray", "Конфигурация прошла проверку");
        if tun && kill_switch::adapter().is_some() {
            return Err("Адаптер Veyl уже используется".into());
        }
        let mut process = Process::start(dir, &config, false)?;
        let output = process.child.stdout.take().unwrap();
        drain(output, None);
        // Error-level logging suppresses the startup banner. Check the actual
        // listener or adapter and also catch a child exiting during setup.
        let deadline = Instant::now() + Duration::from_secs(15);
        let adapter = loop {
            if !process.running() || Instant::now() >= deadline {
                return Err(if tun {
                    "Не удалось запустить TUN. Проверьте права администратора и Wintun."
                } else {
                    FAIL
                }
                .into());
            }
            if tun {
                if let Some(id) = kill_switch::adapter() {
                    break Some(id);
                }
            } else if TcpStream::connect_timeout(
                &([127, 0, 0, 1], port).into(),
                Duration::from_millis(50),
            )
            .is_ok()
            {
                break None;
            }
            thread::sleep(Duration::from_millis(40));
        };
        let dns = (tun && config["inbounds"][0]["settings"]["dns"][0] == profiles::DNS_PEER)
            .then(dns_check::Check::start);
        Ok(Self {
            dns,
            adapter,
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
        let session = Session::launch(
            dir,
            &profile,
            false,
            &Default::default(),
            &Settings::default(),
            None,
        )
        .unwrap();
        let address = ("127.0.0.1", session.port);
        TcpStream::connect(address).unwrap();
        drop(session);
        TcpListener::bind(address).unwrap();
    }

    #[tokio::test]
    #[ignore = "uses bundled core and a disposable registry key, no changes to Windows proxy"]
    async fn proxy_crash_and_recovery() -> Result<()> {
        use winreg::{RegKey, enums::HKEY_CURRENT_USER};
        let root = RegKey::predef(HKEY_CURRENT_USER);
        let (key, _) = root.create_subkey(platform::TEST_PROXY.as_str()).unwrap();
        let source = std::path::PathBuf::from(std::env::var_os("VEYL_XRAY_DIR").unwrap());
        let data = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let core = data.join("xray");
        std::fs::create_dir_all(&core).unwrap();
        for name in ["xray.exe", "wintun.dll", "geoip.dat", "geosite.dat"] {
            std::fs::copy(source.join(name), core.join(name)).unwrap();
        }
        let profile = profiles::parse(
            r#"{"outbounds":[{"protocol":"blackhole"}]}"#,
            None,
            "local".into(),
        )?
        .0;
        let client = crate::Client::new(data.clone())?;
        client.write_legacy_fixture(&profile)?;
        let backup = data.join("proxy.backup");
        let original = "127.0.0.1:8080";
        key.set_value("ProxyServer", &original).unwrap();
        key.set_value("ProxyEnable", &0u32).unwrap();
        for protected in [false, true] {
            let prefs = Settings {
                kill_switch: protected,
                ..Default::default()
            };
            crate::connect_profile(&client, &profile[0].id, false, &prefs).await?;
            let port = {
                let mut live = client.lock();
                let session = live.session.as_mut().unwrap();
                platform::check_proxy(session.port)?;
                session.process.child.kill().unwrap();
                session.process.child.wait().unwrap();
                session.port
            };
            let busy = client.operation.try_lock().unwrap();
            assert!(!client.check_connection());
            drop(busy);
            assert!(client.check_connection());
            assert!(!client.check_connection());
            assert_eq!(backup.exists(), protected);
            assert_eq!(client.idle().is_err(), protected);
            if protected {
                platform::check_proxy(port)?;
                let saved = std::fs::read(&backup).unwrap();
                // An unavailable port must not cause a fallback to direct.
                let busy = TcpListener::bind(("127.0.0.1", port)).unwrap();
                assert!(
                    crate::connect_profile(&client, &profile[0].id, false, &prefs)
                        .await
                        .is_err()
                );
                platform::check_proxy(port)?;
                drop(busy);
                crate::connect_profile(&client, &profile[0].id, false, &prefs).await?;
                assert_eq!(client.lock().session.as_ref().unwrap().port, port);
                assert_eq!(std::fs::read(&backup).unwrap(), saved);
                client.stop()?;
            }
            assert!(client.idle().is_ok());
            assert!(!backup.exists());
            assert_eq!(key.get_value::<String, _>("ProxyServer").unwrap(), original);
            assert_eq!(key.get_value::<u32, _>("ProxyEnable").unwrap(), 0);
        }
        // Simulate recovery at startup, including another app changing the proxy.
        platform::enable(&data, 12345)?;
        platform::restore(&data)?;
        assert_eq!(key.get_value::<String, _>("ProxyServer").unwrap(), original);
        platform::enable(&data, 12345)?;
        key.set_value("ProxyServer", &"other:9000").unwrap();
        assert!(platform::check_proxy(12345).is_err());
        platform::restore(&data)?;
        assert_eq!(
            key.get_value::<String, _>("ProxyServer").unwrap(),
            "other:9000"
        );
        drop(key);
        root.delete_subkey(platform::TEST_PROXY.as_str()).unwrap();
        std::fs::remove_dir_all(data).unwrap();
        Ok(())
    }
}
