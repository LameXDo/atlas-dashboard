//! Adds the app to Windows for the current user: a copy in its own folder, a
//! Start menu entry so search finds it, and an entry in Settings > Apps.
#![cfg(windows)]
use crate::{vault, NAME};
use std::{
    ffi::c_void,
    io,
    os::windows::{ffi::OsStrExt, process::CommandExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::{
    core::{GUID, HRESULT},
    Win32::{
        Foundation::{GetLastError, ERROR_ALREADY_EXISTS},
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED},
            Registry::{RegDeleteTreeW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_DWORD, REG_SZ},
            Threading::CreateMutexW,
        },
        UI::WindowsAndMessaging::{
            FindWindowW, MessageBoxW, SetForegroundWindow, ShowWindow, IDYES, MB_ICONINFORMATION, MB_ICONQUESTION, MB_ICONWARNING,
            MB_OK, MB_YESNO, SW_RESTORE,
        },
    },
};

struct Places {
    /// Holds nothing but the app itself.
    dir: PathBuf,
    shortcut: PathBuf,
    key: String,
    data: PathBuf,
}

impl Places {
    fn real() -> Option<Self> {
        let id = NAME.replace(' ', "");
        #[cfg(feature = "shots")]
        if let Some(home) = std::env::var_os("ATLAS_HOME").map(PathBuf::from) {
            return Some(Self::under(&home, &format!("{id}Test")));
        }
        Some(Self {
            dir: PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Programs").join(NAME),
            shortcut: PathBuf::from(std::env::var_os("APPDATA")?).join(r"Microsoft\Windows\Start Menu\Programs").join(format!("{NAME}.lnk")),
            key: format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{id}"),
            data: vault::folder(),
        })
    }

    #[cfg(any(test, feature = "shots"))]
    fn under(home: &Path, id: &str) -> Self {
        Self {
            dir: home.join("app"),
            shortcut: home.join(format!("{NAME}.lnk")),
            key: format!(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{id}"),
            data: home.join("data"),
        }
    }

    fn exe(&self) -> PathBuf {
        self.dir.join(format!("{NAME}.exe"))
    }
}

fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

// ---------------------------------------------------------------- One window

/// False when the app is already open. Two copies would both renew the logins
/// and sign each other out.
pub fn claim() -> bool {
    let test = cfg!(feature = "shots") && std::env::var_os("ATLAS_HOME").is_some();
    let name = wide(format!(r"Local\{}{}", NAME.replace(' ', ""), if test { "Test" } else { "" }));
    // SAFETY: `name` is a valid string that outlives the call. The handle stays
    // open on purpose, until Windows closes it when the app exits.
    unsafe { !CreateMutexW(null(), 0, name.as_ptr()).is_null() && GetLastError() != ERROR_ALREADY_EXISTS }
}

pub fn show_open_window() {
    let title = wide(NAME);
    // SAFETY: `title` outlives the call, and a stale window handle is harmless.
    unsafe {
        let window = FindWindowW(null(), title.as_ptr());
        if !window.is_null() {
            ShowWindow(window, SW_RESTORE);
            SetForegroundWindow(window);
        }
    }
}

// ------------------------------------------------------------------ Installing

/// Where updates move a version that is still open. There are several because
/// the first stays in use until that version closes.
fn leftovers(exe: &Path) -> [PathBuf; 5] {
    ["old", "old2", "old3", "old4", "old5"].map(|e| exe.with_extension(e))
}

/// Deletes what an update left behind while the old version was still open.
pub fn tidy() {
    if let Some(p) = Places::real() {
        for old in leftovers(&p.exe()) {
            let _ = std::fs::remove_file(old);
        }
    }
}

pub fn installed() -> bool {
    Places::real().is_some_and(|p| p.exe().exists() && p.shortcut.exists())
}

/// True when this is the installed copy, not a download.
pub fn is_installed_copy() -> bool {
    let same = |p: Places| Some(std::env::current_exe().ok()?.canonicalize().ok()? == p.exe().canonicalize().ok()?);
    Places::real().and_then(same).unwrap_or(false)
}

pub fn install() -> io::Result<()> {
    let places = Places::real().ok_or(io::ErrorKind::NotFound)?;
    install_to(&places, &std::env::current_exe()?)
}

fn install_to(p: &Places, from: &Path) -> io::Result<()> {
    let exe = p.exe();
    std::fs::create_dir_all(&p.dir)?;
    if from.canonicalize()? != exe.canonicalize().unwrap_or_default() {
        // An open app can't be overwritten, but it can be moved out of the way.
        let free = |old: &PathBuf| std::fs::remove_file(old).is_ok() || !old.exists();
        let old = leftovers(&exe).into_iter().find(free).filter(|old| std::fs::rename(&exe, old).is_ok());
        if let Err(e) = std::fs::copy(from, &exe) {
            if let Some(old) = old {
                let _ = std::fs::rename(old, &exe);
            }
            return Err(e);
        }
        if let Some(old) = old {
            let _ = std::fs::remove_file(old);
        }
    }
    shortcut(&p.shortcut, &exe)?;
    let path = exe.display();
    let size = std::fs::metadata(&exe)?.len() / 1024;
    for (name, value) in [
        ("DisplayName", NAME.to_owned()),
        ("DisplayVersion", env!("CARGO_PKG_VERSION").to_owned()),
        ("DisplayIcon", path.to_string()),
        ("InstallLocation", p.dir.display().to_string()),
        ("UninstallString", format!("\"{path}\" --uninstall")),
        ("QuietUninstallString", format!("\"{path}\" --uninstall --quiet")),
    ] {
        let text = wide(value);
        set_value(&p.key, name, REG_SZ, text.as_ptr().cast(), text.len() * 2)?;
    }
    for (name, value) in [("NoModify", 1u32), ("NoRepair", 1), ("EstimatedSize", size as u32)] {
        set_value(&p.key, name, REG_DWORD, (&raw const value).cast(), 4)?;
    }
    Ok(())
}

fn set_value(key: &str, name: &str, kind: u32, data: *const c_void, bytes: usize) -> io::Result<()> {
    let (key, name) = (wide(key), wide(name));
    // SAFETY: both strings end in zero, and callers pass `bytes` readable bytes.
    match unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), kind, data, bytes as u32) } {
        0 => Ok(()),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

const fn guid(data1: u32) -> GUID {
    GUID { data1, data2: 0, data3: 0, data4: [0xC0, 0, 0, 0, 0, 0, 0, 0x46] }
}
const SHELL_LINK: GUID = guid(0x0002_1401);
const I_SHELL_LINK: GUID = guid(0x0002_14F9);
const I_PERSIST_FILE: GUID = guid(0x0000_010B);

/// Writes a .lnk file through the Windows shell. Its objects are pointers to a
/// table of functions, called here by their position in `shobjidl_core.h`.
fn shortcut(link: &Path, target: &Path) -> io::Result<()> {
    type Object = *mut *const *const c_void;
    type SetText = unsafe extern "system" fn(Object, *const u16) -> HRESULT;
    type Query = unsafe extern "system" fn(Object, *const GUID, *mut Object) -> HRESULT;
    type Save = unsafe extern "system" fn(Object, *const u16, i32) -> HRESULT;
    type Release = unsafe extern "system" fn(Object) -> u32;
    const QUERY: usize = 0;
    const RELEASE: usize = 2;
    const SET_DESCRIPTION: usize = 7;
    const SET_FOLDER: usize = 9;
    const SET_PATH: usize = 20;
    const SAVE: usize = 6;

    let ok = |r: HRESULT| if r < 0 { Err(io::Error::from_raw_os_error(r)) } else { Ok(()) };
    let (link, folder, target) = (wide(link), wide(target.parent().unwrap_or(target)), wide(target));
    let about = wide("Live stats for your Atlas accounts");
    // SAFETY: each function pointer is read from the table of a live object of
    // the matching interface, and every string outlives the calls using it.
    unsafe {
        let started = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) >= 0;
        let run = || -> io::Result<()> {
            let mut shell: Object = null_mut();
            ok(CoCreateInstance(&SHELL_LINK, null_mut(), CLSCTX_INPROC_SERVER, &I_SHELL_LINK, (&raw mut shell).cast()))?;
            let method = |o: Object, i: usize| *(*o).add(i);
            let set = |i: usize, s: &[u16]| ok(std::mem::transmute::<*const c_void, SetText>(method(shell, i))(shell, s.as_ptr()));
            let mut file: Object = null_mut();
            let result = set(SET_PATH, &target)
                .and_then(|_| set(SET_FOLDER, &folder))
                .and_then(|_| set(SET_DESCRIPTION, &about))
                .and_then(|_| ok(std::mem::transmute::<*const c_void, Query>(method(shell, QUERY))(shell, &I_PERSIST_FILE, &mut file)))
                .and_then(|_| {
                    let saved = ok(std::mem::transmute::<*const c_void, Save>(method(file, SAVE))(file, link.as_ptr(), 1));
                    std::mem::transmute::<*const c_void, Release>(method(file, RELEASE))(file);
                    saved
                });
            std::mem::transmute::<*const c_void, Release>(method(shell, RELEASE))(shell);
            result
        };
        let result = run();
        if started {
            CoUninitialize();
        }
        result
    }
}

// ---------------------------------------------------------------- Uninstalling

fn ask(text: &str, style: u32) -> bool {
    let (text, title) = (wide(text), wide(NAME));
    // SAFETY: both strings outlive the call.
    unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), style) == IDYES }
}

/// Runs when the user chooses Uninstall in Windows. True when it worked.
pub fn uninstall(quiet: bool) -> bool {
    let Some(places) = Places::real() else { return false };
    if !claim() {
        if !quiet {
            ask("Close Atlas Dashboard first, then uninstall it again.", MB_OK | MB_ICONWARNING);
        }
        return false;
    }
    let question = "Uninstall Atlas Dashboard?\n\nThis also deletes your saved logins, settings and graph history from this PC. Your gumtune accounts are not affected.";
    if !quiet && !ask(question, MB_YESNO | MB_ICONQUESTION) {
        return false;
    }
    remove(&places);
    // A running program can't delete itself, so this waits for it to close.
    let exe = places.exe();
    let script = format!("/d /c \"ping -n 3 127.0.0.1 >nul & del \"{}\" & del \"{}*\" & rmdir \"{}\"\"", exe.display(), exe.with_extension("old").display(), places.dir.display());
    const NO_WINDOW: u32 = 0x0800_0000;
    let cleaned = std::process::Command::new("cmd").raw_arg(script).current_dir(std::env::temp_dir()).creation_flags(NO_WINDOW).spawn().is_ok();
    if !quiet {
        ask("Atlas Dashboard was uninstalled.", MB_OK | MB_ICONINFORMATION);
    }
    cleaned
}

/// Removes everything but the running app. Only deletes files this app made.
fn remove(p: &Places) {
    // Anything already gone is fine.
    let _ = std::fs::remove_file(&p.shortcut);
    for file in ["app.ron", "logins.dat", "history.json"] {
        let _ = std::fs::remove_file(p.data.join(file));
    }
    let _ = std::fs::remove_dir_all(p.data.join("icons"));
    let _ = std::fs::remove_dir(&p.data);
    let _ = p.data.parent().map(std::fs::remove_dir);
    let key = wide(&p.key);
    // SAFETY: `key` ends in zero and names only this app's own entry.
    unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installs_and_removes_cleanly() {
        let home = std::env::temp_dir().join(format!("atlas-install-{}", std::process::id()));
        let id = format!("AtlasDashboardUnitTest{}", std::process::id());
        let p = Places::under(&home, &id);
        std::fs::create_dir_all(p.data.join("icons")).unwrap();
        std::fs::write(home.join("download.exe"), b"app").unwrap();
        std::fs::write(p.data.join("logins.dat"), b"x").unwrap();
        std::fs::write(p.data.join("mine.txt"), b"not the app's").unwrap();
        let entry = || {
            let key = format!(r"HKCU\{}", p.key);
            let out = std::process::Command::new("reg").args(["query", &key]).output().unwrap();
            String::from_utf8_lossy(&out.stdout).into_owned()
        };

        install_to(&p, &home.join("download.exe")).unwrap();
        install_to(&p, &home.join("download.exe")).unwrap();
        assert_eq!(std::fs::read(p.exe()).unwrap(), b"app");
        let link = std::fs::read(&p.shortcut).unwrap();
        let target: Vec<u8> = "Atlas Dashboard.exe".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert!(link.windows(target.len()).any(|w| w == target));
        assert!(entry().contains("--uninstall --quiet") && entry().contains("Atlas Dashboard"));

        remove(&p);
        assert!(!p.shortcut.exists() && !p.data.join("logins.dat").exists() && !p.data.join("icons").exists());
        assert!(p.data.join("mine.txt").exists(), "other files are left alone");
        assert_eq!(entry(), "");
        std::fs::remove_dir_all(home).unwrap();
    }
}
