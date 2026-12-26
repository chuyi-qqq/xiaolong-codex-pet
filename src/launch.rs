//! Optional Windows desktop companion launch. No Codex hooks or CLI calls.
use crate::language::tr;
use std::env;
use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::{
    Foundation::*,
    Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED},
    Storage::Packaging::Appx::GetApplicationUserModelId,
    System::{Com::*, Registry::*, Threading::*},
    UI::{Accessibility::*, Shell::*, WindowsAndMessaging::*},
};

const CODEX_APP: &str = "OpenAI.Codex_2p2nqsd0c76g0!App";
const CANDIDATE: u32 = WM_APP + 63;
const RECHECK_LOGIN: &str = "XIAOLONG_RECHECK_LOGIN";
pub const LOGIN_RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const LOGIN_RUN_VALUE: &str = "XiaoLong.CodexWatcher";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn current_exe() -> Result<std::path::PathBuf, String> {
    env::current_exe()
        .map_err(|e| tr_format!("无法获取桌宠位置 ({e})", "Could not locate XiaoLong ({e})"))
}

/// Ask the shell to resolve the registered app across Store upgrades.
pub fn activate_codex() -> Result<(), String> {
    let target = wide(&format!(r"shell:AppsFolder\{CODEX_APP}"));
    let mut action = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC,
        lpFile: target.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    unsafe {
        let hr = CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let result = if ShellExecuteExW(&mut action) != 0 {
            Ok(())
        } else {
            let err = io::Error::last_os_error();
            Err(tr_format!(
                "无法打开 Codex 桌面版，请检查 Windows 应用注册 ({err})",
                "Could not open Codex. Check the Windows app registration ({err})"
            ))
        };
        if hr >= 0 {
            CoUninitialize();
        }
        result
    }
}

fn is_desktop(app_id: &str, exe: &str) -> bool {
    if !app_id.eq_ignore_ascii_case(CODEX_APP) {
        return false;
    }
    let exe = exe.to_ascii_lowercase();
    exe.ends_with(r"\app\chatgpt.exe") || exe.ends_with(r"\app\codex.exe")
}

pub(crate) fn desktop_process(window: HWND) -> Option<OwnedHandle> {
    unsafe {
        if window.is_null()
            || IsWindowVisible(window) == 0
            || GetAncestor(window, GA_ROOT) != window
            || !GetWindow(window, GW_OWNER).is_null()
            || (GetWindowLongW(window, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE))
                != 0
        {
            return None;
        }
        let mut pid = 0;
        if GetWindowThreadProcessId(window, &mut pid) == 0 {
            return None;
        }
        let raw = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        if raw.is_null() {
            return None;
        }
        let process = OwnedHandle::from_raw_handle(raw);
        let mut id = [0u16; 256];
        let mut length = id.len() as u32;
        if GetApplicationUserModelId(raw, &mut length, id.as_mut_ptr()) != ERROR_SUCCESS {
            return None;
        }
        let app = String::from_utf16(&id[..length.saturating_sub(1) as usize]).ok()?;
        if !app.eq_ignore_ascii_case(CODEX_APP) {
            return None;
        }
        let mut path = vec![0u16; 32768];
        let mut size = path.len() as u32;
        if QueryFullProcessImageNameW(raw, 0, path.as_mut_ptr(), &mut size) == 0
            || !is_desktop(&app, &String::from_utf16_lossy(&path[..size as usize]))
        {
            return None;
        }
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast(),
            4,
        );
        let mut current = 0;
        GetWindowThreadProcessId(window, &mut current);
        (cloaked == 0 && current == pid).then_some(process)
    }
}

fn find_desktop() -> Option<OwnedHandle> {
    unsafe extern "system" fn check(hwnd: HWND, data: LPARAM) -> i32 {
        if let Some(process) = desktop_process(hwnd) {
            // EnumWindows is synchronous. The pointer lives for this call only.
            *(data as *mut Option<OwnedHandle>) = Some(process);
            return 0;
        }
        1
    }
    let mut found: Option<OwnedHandle> = None;
    unsafe { EnumWindows(Some(check), std::ptr::addr_of_mut!(found) as LPARAM) };
    found
}

// A process lifetime bounds which unfinished local turns can belong to the
// current desktop run. The process alone is never evidence of a running turn.
#[derive(Default)]
pub(crate) struct DesktopLifetime {
    bound: Option<(OwnedHandle, u64)>,
}

impl DesktopLifetime {
    pub(crate) fn identity(&self) -> Option<(u32, u64)> {
        let (process, since) = self.bound.as_ref()?;
        let handle = process.as_raw_handle();
        if unsafe { WaitForSingleObject(handle, 0) } != WAIT_TIMEOUT {
            return None;
        }
        let pid = unsafe { GetProcessId(handle) };
        (pid != 0).then_some((pid, *since))
    }

    pub(crate) fn start_time(&mut self) -> Option<u64> {
        if let Some((process, since)) = &self.bound {
            if unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } == WAIT_TIMEOUT {
                return Some(*since);
            }
            self.bound = None;
        }
        let process = find_desktop()?;
        let mut created = FILETIME::default();
        let mut exit = FILETIME::default();
        let mut kernel = FILETIME::default();
        let mut user = FILETIME::default();
        if unsafe {
            GetProcessTimes(
                process.as_raw_handle(),
                &mut created,
                &mut exit,
                &mut kernel,
                &mut user,
            )
        } == 0
        {
            return None;
        }
        let ticks = u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
        let since = (ticks / 10_000_000).checked_sub(11_644_473_600)?;
        self.bound = Some((process, since));
        Some(since)
    }
}

// Only a verified process exit may dismiss a linked pet. Closing or minimizing
// a window, stopping the sign-in watcher, or failing to open a handle cannot.
pub struct Companion {
    state: Link,
    next: Instant,
}
enum Link {
    Detached,
    Seeking(Instant),
    Running(OwnedHandle),
    Restarting,
}

impl Companion {
    pub fn new(linked: bool) -> Self {
        let now = Instant::now();
        Self {
            state: if linked {
                Link::Seeking(now + Duration::from_secs(60))
            } else {
                Link::Detached
            },
            next: now,
        }
    }
    pub fn should_exit(&mut self, enabled: bool) -> bool {
        self.poll(Instant::now(), enabled, find_desktop)
    }
    fn poll(
        &mut self,
        now: Instant,
        enabled: bool,
        find: impl FnOnce() -> Option<OwnedHandle>,
    ) -> bool {
        if matches!(self.state, Link::Detached) || now < self.next {
            return false;
        }
        self.next = now + Duration::from_millis(750);
        match &self.state {
            Link::Detached => (),
            Link::Seeking(deadline) => {
                if let Some(process) = find() {
                    self.state = Link::Running(process)
                } else if now >= *deadline {
                    self.state = Link::Detached
                }
            }
            Link::Running(process) => {
                if unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } == WAIT_OBJECT_0 {
                    self.state = Link::Restarting;
                    self.next = now + Duration::from_secs(3);
                }
            }
            Link::Restarting => {
                if let Some(process) = find() {
                    self.state = Link::Running(process)
                } else {
                    self.state = Link::Detached;
                    return enabled;
                }
            }
        }
        false
    }
}

unsafe extern "system" fn queue_window(window: HWND, _: LPARAM) -> i32 {
    PostThreadMessageW(GetCurrentThreadId(), CANDIDATE, window as usize, 0);
    1
}

// Out-of-context notifications can be reentrant. Defer all inspection to the message pump.
unsafe extern "system" fn event_received(
    _: HWINEVENTHOOK,
    _: u32,
    window: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object == OBJID_WINDOW && child == 0 && !window.is_null() {
        queue_window(window, 0);
    }
}

struct WindowEvents(HWINEVENTHOOK);

impl Drop for WindowEvents {
    fn drop(&mut self) {
        unsafe { UnhookWinEvent(self.0) };
    }
}

fn spawn(exe: &Path, argument: &str) -> Result<(), String> {
    let mut child = Command::new(exe);
    if argument == "--watch" {
        child.env(RECHECK_LOGIN, "1");
    } else {
        child.env_remove(RECHECK_LOGIN);
    }
    child
        .arg(argument)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| {
            tr_format!(
                "无法启动桌宠组件 ({e})",
                "Could not start a XiaoLong component ({e})"
            )
        })
}

// Use a stable name scoped to this session and installation, including in the uninstaller.
fn stop_name(exe: &Path) -> Vec<u16> {
    let path = exe.to_string_lossy().to_lowercase();
    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
    let id = path.bytes().fold(0xcbf29ce484222325_u64, |v, c| {
        (v ^ u64::from(c)).wrapping_mul(0x100000001b3)
    });
    wide(&format!(r"Local\XiaoLong.CodexWatcher.{id:016x}"))
}

pub fn watch() -> Result<(), String> {
    let exe = current_exe()?;
    unsafe {
        let event = CreateEventW(null(), 1, 0, stop_name(&exe).as_ptr());
        if event.is_null() {
            return Err(io::Error::last_os_error().to_string());
        }
        let existing = GetLastError() == ERROR_ALREADY_EXISTS;
        let _stop = OwnedHandle::from_raw_handle(event);
        if existing {
            return Ok(());
        }
        // The setting may have been turned back off before this child started.
        if env::var_os(RECHECK_LOGIN).is_some() && !login_watch_enabled() {
            return Ok(());
        }
        let mut msg = MSG::default();
        PeekMessageW(&mut msg, null_mut(), 0, 0, PM_NOREMOVE);
        let mut hooks = Vec::new();
        for code in [
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_UNCLOAKED,
            EVENT_SYSTEM_FOREGROUND,
        ] {
            let hook = SetWinEventHook(
                code,
                code,
                null_mut(),
                Some(event_received),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            );
            if hook.is_null() {
                return Err(io::Error::last_os_error().to_string());
            }
            hooks.push(WindowEvents(hook));
        }
        // Keep the desktop process handle, not the pet's. Closing the pet by hand
        // suppresses relaunch until the desktop process really exits.
        let mut active: Option<OwnedHandle> = None;
        EnumWindows(Some(queue_window), 0);
        loop {
            let handles = [
                event,
                active
                    .as_ref()
                    .map_or(null_mut(), AsRawHandle::as_raw_handle),
            ];
            let count = if active.is_some() { 2 } else { 1 };
            let wake = MsgWaitForMultipleObjectsEx(
                count,
                handles.as_ptr(),
                INFINITE,
                QS_ALLINPUT,
                MWMO_INPUTAVAILABLE,
            );
            match wake {
                WAIT_OBJECT_0 => return Ok(()),
                WAIT_FAILED => return Err(io::Error::last_os_error().to_string()),
                1 if active.is_some() => {
                    active = None;
                    EnumWindows(Some(queue_window), 0);
                }
                _ => {
                    while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                        if msg.message == WM_QUIT {
                            return Ok(());
                        }
                        if msg.message == CANDIDATE && msg.hwnd.is_null() {
                            if active.is_none() {
                                if let Some(process) = desktop_process(msg.wParam as HWND) {
                                    if WaitForSingleObject(event, 0) == WAIT_OBJECT_0 {
                                        return Ok(());
                                    }
                                    spawn(&exe, "--followed")?;
                                    active = Some(process);
                                }
                            }
                        } else {
                            DispatchMessageW(&msg);
                        }
                    }
                }
            }
        }
    }
}

fn signal_stop(exe: &Path) -> Result<(), String> {
    unsafe {
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, stop_name(exe).as_ptr());
        if event.is_null() {
            if GetLastError() == ERROR_FILE_NOT_FOUND {
                return Ok(());
            }
            return Err(io::Error::last_os_error().to_string());
        }
        let _owned = OwnedHandle::from_raw_handle(event);
        if SetEvent(event) == 0 {
            return Err(io::Error::last_os_error().to_string());
        }
    }
    Ok(())
}

pub fn stop_watch() {
    if let Ok(exe) = current_exe() {
        let _ = signal_stop(&exe);
    }
}

fn login_command(exe: &Path) -> Result<String, String> {
    let text = exe
        .to_str()
        .ok_or(tr("无法识别桌宠路径", "Unrecognized XiaoLong path."))?;
    let text = text.strip_prefix(r"\\?\").unwrap_or(text);
    if !Path::new(text).is_absolute() || text.contains(['"', '\0']) {
        return Err(tr(
            "登录启动需要有效的完整路径",
            "Choose a valid absolute path for sign-in startup.",
        )
        .into());
    }
    let command = format!(r#""{text}" --watch"#);
    if command.encode_utf16().count() > 260 {
        return Err(tr(
            "桌宠安装路径过长，无法注册登录启动",
            "The install path is too long for sign-in startup.",
        )
        .into());
    }
    Ok(command)
}

pub fn login_watch_command() -> Result<String, String> {
    login_command(&current_exe()?)
}

struct RunKey(HKEY);

impl Drop for RunKey {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

fn registry_error(status: u32) -> String {
    tr_format!(
        "无法访问桌宠登录启动项 ({})",
        "Cannot access the XiaoLong sign-in entry ({})",
        io::Error::from_raw_os_error(status as i32)
    )
}

fn run_key(write: bool, create: bool) -> Result<Option<RunKey>, String> {
    let mut key = null_mut();
    let name = wide(LOGIN_RUN_KEY);
    let access = KEY_QUERY_VALUE | if write { KEY_SET_VALUE } else { 0 };
    let status = unsafe {
        if create {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                name.as_ptr(),
                0,
                null(),
                REG_OPTION_NON_VOLATILE,
                access,
                null(),
                &mut key,
                null_mut(),
            )
        } else {
            RegOpenKeyExW(HKEY_CURRENT_USER, name.as_ptr(), 0, access, &mut key)
        }
    };
    match status {
        ERROR_SUCCESS => Ok(Some(RunKey(key))),
        ERROR_FILE_NOT_FOUND if !create => Ok(None),
        _ => Err(registry_error(status)),
    }
}

#[derive(PartialEq, Eq, Debug)]
enum Entry {
    Absent,
    Ours,
    Other,
}

fn entry(key: &RunKey, expected: &[u16]) -> Result<Entry, String> {
    let mut buf = [0_u16; 261];
    let mut bytes = size_of::<[u16; 261]>() as u32;
    let mut kind = 0;
    let status = unsafe {
        RegQueryValueExW(
            key.0,
            wide(LOGIN_RUN_VALUE).as_ptr(),
            null(),
            &mut kind,
            buf.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    match status {
        ERROR_FILE_NOT_FOUND => Ok(Entry::Absent),
        ERROR_SUCCESS
            if kind == REG_SZ
                && bytes as usize == size_of_val(expected)
                && buf.starts_with(expected) =>
        {
            Ok(Entry::Ours)
        }
        ERROR_SUCCESS | ERROR_MORE_DATA => Ok(Entry::Other),
        _ => Err(registry_error(status)),
    }
}

pub fn login_watch_enabled() -> bool {
    let (Ok(command), Ok(Some(key))) = (login_watch_command(), run_key(false, false)) else {
        return false;
    };
    matches!(entry(&key, &wide(&command)), Ok(Entry::Ours))
}

/// Call only after confirming the displayed HKCU change with the user.
pub fn set_login_watch(enabled: bool) -> Result<(), String> {
    let exe = current_exe()?;
    if !enabled {
        return disable_login_for(&exe);
    }
    let command = wide(&login_command(&exe)?);
    let key =
        run_key(true, true)?.ok_or(tr("无法打开登录启动项", "Cannot open the sign-in entry."))?;
    let state = entry(&key, &command)?;
    if state == Entry::Other {
        return Err(tr(
            "同名登录启动项已有其他内容，已保留原值",
            "A different entry already uses this name. It was left unchanged.",
        )
        .into());
    }
    if state == Entry::Absent {
        let status = unsafe {
            RegSetValueExW(
                key.0,
                wide(LOGIN_RUN_VALUE).as_ptr(),
                0,
                REG_SZ,
                command.as_ptr().cast(),
                size_of_val(command.as_slice()) as u32,
            )
        };
        if status != ERROR_SUCCESS {
            return Err(registry_error(status));
        }
    }
    if let Err(err) = spawn(&exe, "--watch") {
        if state == Entry::Absent {
            disable_login_for(&exe)?;
        }
        return Err(err);
    }
    Ok(())
}

/// The uninstaller may run from a separate executable. Never remove another install's value.
pub fn disable_login_for(exe: &Path) -> Result<(), String> {
    let removed = remove_registration(exe);
    let stopped = signal_stop(exe);
    removed.and(stopped)
}

fn remove_registration(exe: &Path) -> Result<(), String> {
    let Some(key) = run_key(true, false)? else {
        return Ok(());
    };
    let Ok(command) = login_command(exe) else {
        return Ok(());
    };
    if entry(&key, &wide(&command))? == Entry::Ours {
        let status = unsafe { RegDeleteValueW(key.0, wide(LOGIN_RUN_VALUE).as_ptr()) };
        if status != ERROR_SUCCESS && status != ERROR_FILE_NOT_FOUND {
            return Err(registry_error(status));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signal() -> OwnedHandle {
        unsafe {
            let event = CreateEventW(null(), 1, 0, null());
            assert!(!event.is_null());
            OwnedHandle::from_raw_handle(event)
        }
    }
    #[test]
    fn linked_exit_requires_a_live_binding_and_respects_the_switch() {
        let mut pet = Companion::new(false);
        assert!(!pet.poll(Instant::now(), true, || panic!("standalone")));
        for enabled in [true, false] {
            let mut pet = Companion::new(true);
            let now = Instant::now();
            let at = |n| now + Duration::from_secs(n);
            let handle = signal();
            assert!(!pet.poll(now, enabled, || None));
            assert!(!pet.poll(at(1), enabled, || Some(handle.try_clone().unwrap())));
            assert!(!pet.poll(at(2), enabled, || panic!("no window polling while bound")));
            assert_ne!(unsafe { SetEvent(handle.as_raw_handle()) }, 0);
            assert!(!pet.poll(at(3), enabled, || None));
            assert!(!pet.poll(at(5), enabled, || None));
            assert_eq!(pet.poll(at(6), enabled, || None), enabled);
        }
    }
    #[test]
    fn restart_rebinds_and_unknown_startup_does_not_quit() {
        let mut pet = Companion::new(true);
        let now = Instant::now();
        let at = |n| now + Duration::from_secs(n);
        assert!(!pet.poll(at(65), true, || None));
        assert!(!pet.poll(at(66), true, || panic!("timed out")));
        let mut pet = Companion::new(true);
        let handle = signal();
        assert!(!pet.poll(at(1), true, || Some(handle.try_clone().unwrap())));
        assert_ne!(unsafe { SetEvent(handle.as_raw_handle()) }, 0);
        assert!(!pet.poll(at(2), true, || None));
        assert!(!pet.poll(at(5), true, || Some(signal())));
        assert!(!pet.poll(at(6), true, || panic!("already rebound")));
        assert!(matches!(pet.state, Link::Running(_)));
    }
    #[test]
    fn main_window_only() {
        assert!(is_desktop(CODEX_APP, r"C:\Package\app\ChatGPT.exe"));
        assert!(is_desktop(CODEX_APP, r"C:\Package\app\Codex.exe"));
        assert!(!is_desktop(
            CODEX_APP,
            r"C:\Package\app\resources\codex.exe"
        ));
        assert!(!is_desktop(
            "OpenAI.Codex_2p2nqsd0c76g0!Skydive",
            r"C:\Package\app\ChatGPT.exe"
        ));
        assert!(!is_desktop("", r"C:\Package\app\Codex.exe"));
    }

    #[test]
    fn quoted_unicode_run_command() {
        let exe = Path::new(r"E:\小龙 目录\xiaolong.exe");
        assert_eq!(
            login_command(exe).unwrap(),
            r#""E:\小龙 目录\xiaolong.exe" --watch"#
        );
        assert!(login_command(Path::new("relative.exe")).is_err());
        assert!(login_command(Path::new(&format!("E:\\{}.exe", "龙".repeat(250)))).is_err());
    }

    #[test]
    fn stop_signal_is_per_installation() {
        let exe = Path::new(r"E:\A\xiaolong.exe");
        assert_eq!(
            stop_name(exe),
            stop_name(Path::new(r"\\?\e:\a\XiaoLong.EXE"))
        );
        assert_ne!(stop_name(exe), stop_name(Path::new(r"E:\b\xiaolong.exe")));
    }
}
