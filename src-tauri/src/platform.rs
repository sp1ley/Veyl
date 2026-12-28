use crate::Result;
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::Path,
    process::Child,
};
use windows::{
    Win32::{
        Foundation::{HANDLE, HLOCAL, LocalFree},
        Networking::WinInet::*,
        Security::Cryptography::*,
        Storage::FileSystem::*,
        System::{Console::*, JobObjects::*},
        UI::Shell::IsUserAnAdmin,
    },
    core::HSTRING,
};
use winreg::{RegKey, enums::*};

pub fn admin() -> bool {
    unsafe { IsUserAnAdmin().as_bool() }
}

pub fn request_tun_restart() -> Result<()> {
    use windows::{
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        core::w,
    };
    if admin() {
        return Err("Права администратора уже есть".into());
    }
    let exe = std::env::current_exe().map_err(|_| "Не найден путь к Veyl")?;
    let dir = exe.parent().ok_or("Не найдена папка Veyl")?;
    let args = format!("--veyl-tun-after={}", std::process::id());
    // Neither the executable nor its arguments come from the webview.
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            &HSTRING::from(exe.as_os_str()),
            &HSTRING::from(args),
            &HSTRING::from(dir.as_os_str()),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        return Err(
            "Перезапуск отменён или Windows не разрешила запуск. Veyl остаётся открытым.".into(),
        );
    }
    Ok(())
}

// Wait before acquiring the single-instance lock and opening the same WebView2 data directory.
pub fn wait_for_restart() -> Result<bool> {
    use windows::Win32::{
        Foundation::{ERROR_INVALID_PARAMETER, WAIT_OBJECT_0},
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };
    let Some((pid, tun)) = std::env::args_os().nth(1).and_then(|arg| {
        let (key, value) = arg.to_str()?.split_once('=')?;
        let tun = match key {
            "--veyl-tun-after" => true,
            "--veyl-update-after" => false,
            _ => return None,
        };
        Some((value.parse::<u32>().ok()?, tun))
    }) else {
        return Ok(false);
    };
    if (tun && !admin()) || pid == 0 || pid == std::process::id() {
        return Ok(false);
    }
    let error = "Не удалось дождаться закрытия предыдущего окна Veyl.";
    unsafe {
        match OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            Ok(handle) => {
                let _guard = OwnedHandle::from_raw_handle(handle.0);
                if WaitForSingleObject(handle, 20000) != WAIT_OBJECT_0 {
                    return Err(error.into());
                }
            }
            Err(e) if e.code() == ERROR_INVALID_PARAMETER.to_hresult() => {}
            Err(_) => return Err(error.into()),
        }
    }
    Ok(tun)
}

pub fn protect(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into().map_err(|_| "Слишком большой файл")?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // DPAPI returns a LocalAlloc buffer owned by this caller.
    unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
        .map_err(|_| "Windows не удалось открыть защищённые данные профиля")?;
        let data = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(out.pbData.cast())));
        Ok(data)
    }
}

pub fn save(path: &Path, data: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, data).map_err(|_| "Не удалось сохранить данные Veyl")?;
    unsafe {
        MoveFileExW(
            &HSTRING::from(tmp.as_os_str()),
            &HSTRING::from(path.as_os_str()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(|_| "Не удалось заменить файл Veyl".into())
}

pub fn job(child: &Child) -> windows::core::Result<OwnedHandle> {
    // Dropping the last handle terminates the child even if the UI crashes.
    unsafe {
        let handle = CreateJobObjectW(None, None)?;
        let owner = OwnedHandle::from_raw_handle(handle.0);
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            size_of_val(&info) as u32,
        )?;
        AssignProcessToJobObject(handle, HANDLE(child.as_raw_handle()))?;
        Ok(owner)
    }
}

pub fn interrupt(id: u32) {
    // Xray runs in its own hidden console and process group.
    unsafe {
        if AttachConsole(id).is_ok() {
            let _ = GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, id);
            let _ = FreeConsole();
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Backup {
    enabled: Option<u32>,
    server: Option<String>,
    local: String,
}

#[cfg(test)]
pub static TEST_PROXY: std::sync::LazyLock<String> =
    std::sync::LazyLock::new(|| format!(r"Software\Veyl-Test-{}", uuid::Uuid::new_v4()));

fn internet() -> io::Result<RegKey> {
    #[cfg(not(test))]
    let path = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
    #[cfg(test)]
    let path = TEST_PROXY.as_str();
    RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(path, KEY_READ | KEY_WRITE)
}
fn optional<T: winreg::types::FromRegValue>(key: &RegKey, name: &str) -> io::Result<Option<T>> {
    match key.get_value(name) {
        Ok(x) => Ok(Some(x)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}
fn notify() -> Result<()> {
    if cfg!(test) {
        return Ok(());
    }
    unsafe {
        for option in [INTERNET_OPTION_SETTINGS_CHANGED, INTERNET_OPTION_REFRESH] {
            InternetSetOptionW(None, option, None, 0)
                .map_err(|_| "Не удалось обновить настройки WinINet")?;
        }
    }
    Ok(())
}
const ACCESS: &str = "Нет доступа к параметрам прокси Windows";
pub fn check_proxy(port: u16) -> Result<()> {
    let key = internet().map_err(|_| ACCESS)?;
    if optional::<u32>(&key, "ProxyEnable").map_err(|_| ACCESS)? != Some(1)
        || optional::<String>(&key, "ProxyServer").map_err(|_| ACCESS)?
            != Some(format!("127.0.0.1:{port}"))
        || optional::<String>(&key, "AutoConfigURL")
            .map_err(|_| ACCESS)?
            .is_some_and(|url| !url.is_empty())
    {
        return Err("Параметры прокси изменены вне Veyl. Отключитесь и подключитесь снова.".into());
    }
    Ok(())
}

pub fn enable(dir: &Path, port: u16) -> Result<()> {
    restore(dir)?;
    let key = internet().map_err(|_| ACCESS)?;
    if optional::<String>(&key, "AutoConfigURL")
        .map_err(|_| ACCESS)?
        .is_some_and(|x| !x.is_empty())
    {
        return Err(
            "В Windows включён сценарий PAC. Сначала отключите его в параметрах прокси.".into(),
        );
    }
    let b = Backup {
        enabled: optional(&key, "ProxyEnable").map_err(|_| ACCESS)?,
        server: optional(&key, "ProxyServer").map_err(|_| ACCESS)?,
        local: format!("127.0.0.1:{port}"),
    };
    save(
        &dir.join("proxy.backup"),
        &protect(&serde_json::to_vec(&b).unwrap(), true)?,
    )?;
    key.set_value("ProxyServer", &b.local).map_err(|_| ACCESS)?;
    key.set_value("ProxyEnable", &1u32).map_err(|_| ACCESS)?;
    notify()
}
pub fn restore(dir: &Path) -> Result<()> {
    let file = dir.join("proxy.backup");
    if !file.try_exists().map_err(|_| ACCESS)? {
        return Ok(());
    }
    let b: Backup = serde_json::from_slice(&protect(&fs::read(&file).map_err(|_| ACCESS)?, false)?)
        .map_err(|_| "Повреждена копия параметров прокси")?;
    let key = internet().map_err(|_| ACCESS)?;
    // Do not overwrite another application's proxy changes.
    if optional::<String>(&key, "ProxyServer").map_err(|_| ACCESS)? == Some(b.local) {
        if optional::<u32>(&key, "ProxyEnable").map_err(|_| ACCESS)? == Some(1) {
            match b.enabled {
                Some(v) => key.set_value("ProxyEnable", &v),
                None => key.delete_value("ProxyEnable"),
            }
            .map_err(|_| ACCESS)?;
        }
        match b.server {
            Some(v) => key.set_value("ProxyServer", &v),
            None => key.delete_value("ProxyServer"),
        }
        .map_err(|_| ACCESS)?;
        notify()?;
    }
    fs::remove_file(file).map_err(|_| "Не удалось удалить копию настроек прокси".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn vault_roundtrip() {
        let data = b"test-vless";
        let sealed = super::protect(data, true).unwrap();
        assert_ne!(sealed, data);
        assert_eq!(super::protect(&sealed, false).unwrap(), data)
    }
}
