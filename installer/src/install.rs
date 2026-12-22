//! Сама установка. Файлы, ярлыки, запись в «Приложениях Windows» и WebView2 ставит установщик Tauri (NSIS), который
//! лежит внутри этой программы: запускаем его без окна и переводим результат на понятный язык.

use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread::sleep;
use std::time::Duration;

use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::System::Registry::{RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ};

static PAYLOAD: &[u8] = include_bytes!(env!("PAYLOAD"));
pub const VERSION: &str = env!("LAUNCHER_VERSION");
const EXE: &str = "asymptote-launcher.exe";
/// Папка лаунчера: и программа, и игра. При удалении миры в ней остаются (app/src-tauri/src/uninstall.rs).
const FOLDER: &str = concat!(env!("PRODUCT"), "Launcher");
const UNINSTALL: &str = concat!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\", env!("PRODUCT"));

const SHARING_VIOLATION: i32 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Лаунчер открыт, его файл занят
    Running,
    /// В папку нельзя писать
    Folder,
    /// Не скачался WebView2
    WebView,
    /// Не хватило места на диске
    Space,
    Broken,
}

impl Fault {
    pub fn text(self) -> (&'static str, &'static str) {
        match self {
            Fault::Running => ("Asymptote сейчас открыт", "Закройте лаунчер и нажмите «Повторить»."),
            Fault::Folder => ("В эту папку нельзя записать", "Выберите другую папку."),
            Fault::WebView => ("Не скачался компонент WebView2", "Проверьте интернет и нажмите «Повторить»."),
            Fault::Space => ("На диске не хватает места", "Освободите место или смените папку."),
            Fault::Broken => ("Установка не удалась", "Повторите или скачайте установщик заново."),
        }
    }
}

pub struct Installed {
    pub dir: PathBuf,
    pub version: String,
}

fn registry(root: HKEY, key: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut size = size_of_val(&buffer) as u32;
    let result = unsafe { RegGetValueW(root, key, name, RRF_RT_REG_SZ, None, Some(buffer.as_mut_ptr().cast()), Some(&mut size)) };
    let text = String::from_utf16_lossy(&buffer[..(size as usize / 2).saturating_sub(1).min(buffer.len())]);
    (result.is_ok() && !text.is_empty()).then_some(text)
}

/// Уже установленный лаунчер. Обновляем его на прежнем месте, иначе остались бы две копии.
pub fn installed() -> Option<Installed> {
    let key = HSTRING::from(UNINSTALL);
    let key = PCWSTR(key.as_ptr());
    let path = registry(HKEY_CURRENT_USER, key, w!("UninstallString"))?;
    let dir = Path::new(path.trim_matches('"')).parent()?.to_path_buf();
    let version = registry(HKEY_CURRENT_USER, key, w!("DisplayVersion")).unwrap_or_default();
    dir.join(EXE).is_file().then_some(Installed { dir, version })
}

/// Те же места, которые проверяет установщик Tauri.
pub fn has_webview() -> bool {
    let name = w!("pv");
    registry(HKEY_LOCAL_MACHINE, w!(r"SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"), name)
        .or_else(|| registry(HKEY_CURRENT_USER, w!(r"SOFTWARE\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"), name))
        .is_some()
}

pub fn default_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    base.join(FOLDER)
}

/// В выбранной папке заводим свою, чтобы не рассыпать файлы среди чужих.
pub fn inside_chosen(dir: PathBuf) -> PathBuf {
    if dir.file_name().is_some_and(|name| name.eq_ignore_ascii_case(FOLDER)) {
        dir
    } else {
        dir.join(FOLDER)
    }
}

/// Файл запущенной программы нельзя открыть на запись. Антивирус тоже может ненадолго его занять, поэтому не верим первому отказу.
fn check_free(exe: &Path) -> Result<(), Fault> {
    for attempt in 0..5 {
        if attempt > 0 {
            sleep(Duration::from_millis(200));
        }
        match OpenOptions::new().write(true).open(exe) {
            Ok(_) => return Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(err) if err.raw_os_error() == Some(SHARING_VIOLATION) => {}
            Err(_) => return Err(Fault::Folder),
        }
    }
    Err(Fault::Running)
}

fn check_writable(dir: &Path) -> Result<(), Fault> {
    let fault = |err: io::Error| if err.kind() == io::ErrorKind::StorageFull { Fault::Space } else { Fault::Folder };
    fs::create_dir_all(dir).map_err(fault)?;
    let probe = dir.join(format!(".asymptote-{}", std::process::id()));
    fs::write(&probe, [0; 1]).map_err(fault)?;
    fs::remove_file(&probe).map_err(fault)
}

/// Установщик Tauri во временной папке; после работы убирает за собой.
struct Unpacked(PathBuf);

impl Unpacked {
    fn new() -> io::Result<Self> {
        let this = Self(std::env::temp_dir().join(format!("asymptote-setup-{}", std::process::id())));
        fs::create_dir_all(&this.0)?;
        fs::write(this.exe(), PAYLOAD)?;
        Ok(this)
    }
    fn exe(&self) -> PathBuf {
        self.0.join("setup.exe")
    }
}

impl Drop for Unpacked {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Ключи тихой установки. `/D=` у NSIS обязан быть последним и без кавычек, даже если в пути есть пробелы.
fn arguments(dir: &Path, desktop: bool) -> OsString {
    let mut line = OsString::from(if desktop { "/S /D=" } else { "/S /NS /NODESKTOP /D=" });
    line.push(dir);
    line
}

pub fn install(dir: &Path, desktop: bool) -> Result<(), Fault> {
    let existed = dir.exists();
    let result = check_writable(dir).and_then(|()| check_free(&dir.join(EXE))).and_then(|()| {
        let setup = Unpacked::new().map_err(|err| if err.kind() == io::ErrorKind::StorageFull { Fault::Space } else { Fault::Broken })?;
        let status = Command::new(setup.exe()).raw_arg(arguments(dir, desktop)).status().map_err(|_| Fault::Broken)?;
        if status.success() && dir.join(EXE).is_file() {
            Ok(())
        } else if !has_webview() {
            Err(Fault::WebView)
        } else {
            Err(Fault::Broken)
        }
    });
    if result.is_err() && !existed {
        let _ = fs::remove_dir(dir); // только если пустая
    }
    result
}

/// Обычный установщик Tauri: для программ экранного чтения, для запуска с ключами и если своё окно не открылось.
pub fn standard(args: impl Iterator<Item = OsString>) -> i32 {
    let Ok(setup) = Unpacked::new() else { return 1 };
    let mut command = Command::new(setup.exe());
    for arg in args {
        command.raw_arg(arg);
    }
    command.status().ok().and_then(|status| status.code()).unwrap_or(1)
}

pub fn launch(dir: &Path) -> bool {
    Command::new(dir.join(EXE)).current_dir(dir).spawn().is_ok()
}

pub fn desktop_shortcut_exists() -> bool {
    use windows::Win32::UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath, KF_FLAG_DEFAULT};
    let Ok(path) = (unsafe { SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) }) else { return false };
    let dir = unsafe { path.to_hstring() };
    unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(path.0.cast())) };
    Path::new(&HSTRING::to_os_string(&dir)).join(concat!(env!("PRODUCT"), ".lnk")).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("asymptote-setup-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn own_folder_inside_the_chosen_one() {
        assert_eq!(inside_chosen(r"D:\Games".into()), Path::new(r"D:\Games\AsymptoteLauncher"));
        assert_eq!(inside_chosen(r"D:\Games\asymptotelauncher".into()), Path::new(r"D:\Games\asymptotelauncher"));
        assert_eq!(inside_chosen(r"D:\".into()), Path::new(r"D:\AsymptoteLauncher"));
    }

    #[test]
    fn folder_goes_last_and_without_quotes() {
        assert_eq!(arguments(Path::new(r"D:\Мои игры\Asymptote"), true), r"/S /D=D:\Мои игры\Asymptote");
        assert_eq!(arguments(Path::new(r"C:\A"), false), r"/S /NS /NODESKTOP /D=C:\A");
    }

    #[test]
    fn running_launcher_is_not_touched() {
        let dir = temp("running");
        fs::create_dir_all(&dir).unwrap();
        let exe = dir.join(EXE);
        fs::copy(r"C:\Windows\System32\ping.exe", &exe).unwrap();
        let mut child = Command::new(&exe).args(["-n", "30", "127.0.0.1"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        assert_eq!(install(&dir, false), Err(Fault::Running));
        assert!(child.try_wait().unwrap().is_none(), "the running program must survive");
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(check_free(&exe), Ok(()));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn bad_folder_is_reported_and_nothing_is_left() {
        let dir = temp("file");
        fs::write(&dir, "x").unwrap();
        assert_eq!(install(&dir.join("Asymptote"), false), Err(Fault::Folder));
        fs::remove_file(&dir).unwrap();
        assert_eq!(check_writable(&dir), Ok(()));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::remove_dir(&dir).unwrap();
    }
}
