use super::{tr, wide, Path, Result};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
    System::Registry::*,
};

pub const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\XiaoLong.CodexPet";
struct Key(HKEY);
impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}
fn check(status: u32) -> Result<()> {
    if status == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(status as i32).into())
    }
}
fn values(dir: &Path) -> [(&'static str, String); 5] {
    [
        ("DisplayName", "XiaoLong · 小珑".into()),
        ("DisplayVersion", env!("CARGO_PKG_VERSION").into()),
        ("InstallLocation", dir.display().to_string()),
        (
            "DisplayIcon",
            dir.join("xiaolong.exe").display().to_string(),
        ),
        (
            "UninstallString",
            format!("\"{}\" --uninstall", dir.join("pet-setup.exe").display()),
        ),
    ]
}

pub fn register(dir: &Path) -> Result<()> {
    let name = wide(KEY);
    let mut raw = null_mut();
    let mut disposition = 0;
    unsafe {
        check(RegCreateKeyExW(
            HKEY_CURRENT_USER,
            name.as_ptr(),
            0,
            null(),
            0,
            KEY_WRITE,
            null(),
            &mut raw,
            &mut disposition,
        ))?;
        let key = Key(raw);
        if disposition != REG_CREATED_NEW_KEY {
            return Err(tr(
                "标准卸载项已存在，请先卸载旧版或关闭注册选项。",
                "Uninstall entry exists. Remove the old version or turn off registration.",
            )
            .into());
        }
        for (label, value) in values(dir) {
            let data = wide(value);
            let status = RegSetValueExW(
                key.0,
                wide(label).as_ptr(),
                0,
                REG_SZ,
                data.as_ptr().cast(),
                (data.len() * 2) as u32,
            );
            if status != ERROR_SUCCESS {
                RegDeleteKeyW(HKEY_CURRENT_USER, name.as_ptr());
                return check(status);
            }
        }
    }
    Ok(())
}

pub fn unregister(dir: &Path) -> Result<()> {
    unsafe {
        let name = wide(KEY);
        let mut raw = null_mut();
        let status = RegOpenKeyExW(HKEY_CURRENT_USER, name.as_ptr(), 0, KEY_READ, &mut raw);
        if status == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        check(status)?;
        let key = Key(raw);
        let mut count = 0;
        let mut children = 0;
        check(RegQueryInfoKeyW(
            key.0,
            null_mut(),
            null_mut(),
            null(),
            &mut children,
            null_mut(),
            null_mut(),
            &mut count,
            null_mut(),
            null_mut(),
            null_mut(),
            null_mut(),
        ))?;
        let entries = values(dir);
        if count as usize != entries.len() || children != 0 {
            return Err(tr(
                "标准卸载注册项已被改动，已保留。",
                "Uninstall entry changed and was kept.",
            )
            .into());
        }
        for (label, value) in entries {
            let expected = wide(value);
            let mut data = vec![0u16; expected.len()];
            let mut bytes = (data.len() * 2) as u32;
            let mut ty = 0;
            let status = RegQueryValueExW(
                key.0,
                wide(label).as_ptr(),
                null(),
                &mut ty,
                data.as_mut_ptr().cast(),
                &mut bytes,
            );
            if status != ERROR_SUCCESS
                || ty != REG_SZ
                || bytes as usize != expected.len() * 2
                || data != expected
            {
                return Err(tr(
                    "标准卸载注册项与本安装不匹配，已保留。",
                    "Uninstall entry belongs to another installation and was kept.",
                )
                .into());
            }
        }
        check(RegDeleteKeyW(HKEY_CURRENT_USER, name.as_ptr()))
    }
}
