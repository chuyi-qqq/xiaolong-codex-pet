#![windows_subsystem = "windows"]

#[path = "../language.rs"]
mod language;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use windows_sys::Win32::{
    System::Threading::CREATE_NO_WINDOW,
    UI::WindowsAndMessaging::{MessageBoxW, MB_ICONWARNING, MB_OK},
};

fn companion(dir: &Path) -> Command {
    let mut app = Command::new(dir.join("xiaolong.exe"));
    app.current_dir(dir)
        .arg("--together")
        .creation_flags(CREATE_NO_WINDOW);
    app
}

fn main() {
    let started = std::env::args_os().nth(1).is_none()
        && std::env::current_exe().ok().is_some_and(|path| {
            path.parent()
                .is_some_and(|dir| companion(dir).spawn().is_ok())
        });
    if !started {
        language::Language::System.apply();
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                if language::english() {
                    windows_sys::w!("Cannot start XiaoLong. Keep xiaolong.exe and start-together.exe together and double-click the launcher.")
                } else {
                    windows_sys::w!("找不到或无法启动小珑。请确认 xiaolong.exe 与 start-together.exe 在同一文件夹，并直接双击入口。")
                },
                language::tr("小珑 · 与 Codex 一起启动", "XiaoLong · Launch with Codex")
                    .encode_utf16()
                    .chain(Some(0))
                    .collect::<Vec<_>>()
                    .as_ptr(),
                MB_OK | MB_ICONWARNING,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn launches_sibling_with_one_fixed_argument() {
        let dir = Path::new(r"E:\小珑 桌宠");
        let cmd = companion(dir);
        assert_eq!(cmd.get_program(), dir.join("xiaolong.exe"));
        assert_eq!(cmd.get_current_dir(), Some(dir));
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["--together"]);
    }
}
