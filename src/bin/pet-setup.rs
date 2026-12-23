#![windows_subsystem = "windows"]

#[macro_use]
#[path = "../language.rs"]
mod language;
use language::{tr, Language};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::{SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Storage::FileSystem::{
    GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
};

#[path = "../setup/hookfile.rs"]
mod hookfile;
#[path = "../launch.rs"]
#[allow(dead_code)]
mod launch;
#[path = "../setup/registration.rs"]
mod registration;
#[path = "../setup/shell.rs"]
mod shell;
#[path = "../setup/wizard.rs"]
mod wizard;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const BINARIES: [&str; 4] = [
    "xiaolong.exe",
    "pet-hook.exe",
    "start-together.exe",
    "pet-setup.exe",
];
const MANIFEST: &str = "xiaolong-install.json";
const DATA_PATH: &str = "data-dir.txt";
const MAX_JSON: u64 = 4 * 1024 * 1024;

fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}
fn nonce() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64
}
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn setup_dir() -> Result<PathBuf> {
    Ok(std::env::current_exe()?
        .parent()
        .ok_or(tr(
            "找不到安装程序目录。",
            "Could not locate the setup folder.",
        ))?
        .into())
}
fn hooks_path() -> Result<PathBuf> {
    let dir = match std::env::var_os("CODEX_HOME").filter(|v| !v.is_empty()) {
        Some(v) => PathBuf::from(v),
        None => PathBuf::from(
            std::env::var_os("USERPROFILE")
                .ok_or(tr("找不到用户目录。", "User profile folder unavailable."))?,
        )
        .join(".codex"),
    };
    if !dir.is_dir() {
        return Err(tr(
            "未找到 Codex 用户目录，请先启动 Codex 或取消 Hook 选项。",
            "Codex home unavailable. Start Codex first or turn off hooks.",
        )
        .into());
    }
    Ok(dir.join("hooks.json"))
}

fn guard(path: &Path) -> Result<()> {
    let mut it = path.components();
    if !matches!(it.next(),Some(Component::Prefix(pre)) if matches!(pre.kind(),Prefix::Disk(_)))
        || it.next() != Some(Component::RootDir)
        || path.file_name().is_none()
    {
        return Err(tr(
            "请选择本地盘符下的绝对路径，不能使用盘根、网络或设备路径。",
            "Choose a local folder below the drive root. Network and device paths are unsupported.",
        )
        .into());
    }
    for part in it {
        let Component::Normal(name) = part else {
            return Err(tr(
                "路径中不允许上级目录跳转。",
                "Parent folder references are not allowed.",
            )
            .into());
        };
        let name = name
            .to_str()
            .ok_or(tr("路径包含无效字符。", "Invalid path characters."))?;
        if name.contains([':', '"', '*', '?', '<', '>', '|'])
            || name.ends_with(['.', ' '])
            || name.chars().any(char::is_control)
        {
            return Err(tr("路径包含不安全的字符。", "Unsafe path characters.").into());
        }
    }
    for part in path.ancestors() {
        match fs::symlink_metadata(part) {
            Ok(m) if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 => {
                return Err(tr("为保护已有文件，安装及配置路径不允许链接、联接或重解析点。", "To protect existing files, choose paths without links, junctions or reparse points.").into())
            }
            Ok(_) => (),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

fn app_path(path: &Path) -> Result<()> {
    if path
        .components()
        .any(|c| c.as_os_str().eq_ignore_ascii_case(".codex"))
    {
        return Err(tr(
            "请为桌宠选择独立于 Codex 配置的目录。",
            "Choose a folder separate from Codex settings.",
        )
        .into());
    }
    Ok(())
}

fn open_single(path: &Path) -> Result<File> {
    guard(path)?;
    let fp = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    if unsafe { GetFileInformationByHandle(fp.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    if info.nNumberOfLinks != 1
        || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || !fp.metadata()?.is_file()
    {
        return Err(tr(
            "不能处理多重链接或非常规文件。",
            "Cannot process hard links or special files.",
        )
        .into());
    }
    Ok(fp)
}
fn read_optional(path: &Path) -> Result<Option<Vec<u8>>> {
    guard(path)?;
    if !path.try_exists()? {
        return Ok(None);
    }
    let mut file = open_single(path)?;
    if file.metadata()?.len() > MAX_JSON {
        return Err(tr(
            "配置文件超出安全大小，已停止。",
            "The settings file exceeds the safe size limit.",
        )
        .into());
    }
    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;
    Ok(Some(buf))
}
fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    guard(path)?;
    let mut file = File::create_new(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}
fn file_digest(file: &Path) -> Result<String> {
    let mut hash = Sha256::new();
    std::io::copy(&mut open_single(file)?, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

enum Mode {
    Windows,
    Sandbox(PathBuf),
}
impl Mode {
    fn check(&self, path: &Path) -> Result<()> {
        if let Self::Sandbox(scope) = self {
            if !path.starts_with(scope) || path == scope {
                return Err(tr("自测路径越出隔离目录。", "Test path outside sandbox.").into());
            }
        }
        guard(path)
    }
    fn recycle(&self, path: &Path) -> Result<()> {
        self.check(path)?;
        if path.is_dir() && fs::read_dir(path)?.next().is_some() {
            return Err(tr("已保留非空文件夹。", "Nonempty folder kept.").into());
        }
        match self {
            Self::Windows => shell::recycle(path),
            Self::Sandbox(scope) => {
                let target = scope.join("mock-recycle").join(format!(
                    "{}-{}",
                    nonce(),
                    path.file_name()
                        .ok_or(tr("缺少文件名。", "Missing file name."))?
                        .to_string_lossy()
                ));
                self.check(&target)?;
                if target.try_exists()? {
                    return Err(tr(
                        "测试回收目标已占用。",
                        "The test recycle destination is in use.",
                    )
                    .into());
                }
                fs::rename(path, target)?;
                Ok(())
            }
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    version: String,
    dir: PathBuf,
    data: PathBuf,
    registered: bool,
    hooks: Option<hookfile::HookRecord>,
    files: BTreeMap<String, String>,
    created_dir: bool,
}
struct Install {
    dir: PathBuf,
    data: PathBuf,
    register: bool,
    hooks: Option<(hookfile::HookRecord, hookfile::Change)>,
}

#[derive(Default)]
struct Created {
    files: Vec<(PathBuf, String)>,
    dirs: Vec<PathBuf>,
    registered: bool,
    started_hooks: bool,
}
impl Created {
    fn folder(&mut self, path: &Path) -> Result<()> {
        if !path.try_exists()? {
            fs::create_dir_all(
                path.parent()
                    .ok_or(tr("请选择有效的目录。", "Choose a valid folder."))?,
            )?;
            guard(path)?;
            fs::create_dir(path)?;
            self.dirs.push(path.into());
        }
        guard(path)
    }
    fn save(&mut self, path: PathBuf, data: &[u8]) -> Result<()> {
        write_new(&path, data)?;
        self.files.push((path, digest(data)));
        Ok(())
    }
    fn rollback(&self, plan: &Install, mode: &Mode) -> Result<()> {
        if self.registered {
            registration::unregister(&plan.dir)?;
        }
        if self.started_hooks {
            if let Some((_, change)) = &plan.hooks {
                if read_optional(&change.path)? != change.before {
                    return Err(tr(
                        "Hook 文件已改变，保留程序和清单以便核对恢复。",
                        "Hooks changed. The program and manifest were kept for recovery.",
                    )
                    .into());
                }
            }
        }
        for (path, hash) in self.files.iter().rev() {
            if file_digest(path)? != *hash {
                return Err(tr(
                    "安装文件已更改，已停止回滚。",
                    "An installed file changed. Rollback stopped.",
                )
                .into());
            }
            mode.recycle(path)?;
        }
        for path in self.dirs.iter().rev() {
            if fs::read_dir(path)?.next().is_none() {
                mode.recycle(path)?;
            }
        }
        Ok(())
    }
}
impl Install {
    fn validate(&self, mode: &Mode) -> Result<()> {
        mode.check(&self.dir)?;
        mode.check(&self.data)?;
        app_path(&self.dir)?;
        app_path(&self.data)?;
        if self
            .dir
            .as_os_str()
            .eq_ignore_ascii_case(self.data.as_os_str())
        {
            return Err(tr(
                "数据路径请使用独立的子文件夹。",
                "Use a separate subfolder for data.",
            )
            .into());
        }
        if self.data.starts_with(&self.dir)
            && self
                .data
                .strip_prefix(&self.dir)?
                .components()
                .next()
                .is_some_and(|part| {
                    BINARIES
                        .iter()
                        .chain([&MANIFEST, &DATA_PATH])
                        .any(|name| part.as_os_str().eq_ignore_ascii_case(name))
                })
        {
            return Err(tr(
                "数据目录与程序文件名冲突。",
                "A program file already uses the data folder name.",
            )
            .into());
        }
        if self.dir.try_exists()? && fs::read_dir(&self.dir)?.next().is_some() {
            return Err(tr(
                "安装目录已有内容。请选择新建或空白的专用文件夹，现有文件不会被覆盖。",
                "Choose a new or empty folder. Existing files will be kept.",
            )
            .into());
        }
        if self.data.try_exists()? && !self.data.is_dir() {
            return Err(tr("数据路径必须是目录。", "The data path must be a folder.").into());
        }
        if let Some((rec, change)) = &self.hooks {
            mode.check(&rec.path)?;
            if change.path != rec.path || read_optional(&rec.path)? != change.before {
                return Err(tr(
                    "预览后 Hook 配置已变化，请重试。",
                    "Hooks changed after preview. Try again.",
                )
                .into());
            }
        }
        if matches!(mode, Mode::Sandbox(_)) && self.register {
            return Err(tr(
                "自测不允许系统注册。",
                "Registration disabled in self-test.",
            )
            .into());
        }
        Ok(())
    }
    fn perform(self, source: &Path, mode: &Mode) -> Result<()> {
        self.validate(mode)?;
        let mut created = Created::default();
        if let Err(e) = self.install(source, mode, &mut created) {
            if let Err(recovery) = created.rollback(&self, mode) {
                return Err(tr_format!(
                    "安装中断。{e}\n未完全回滚，请保留备份。{recovery}",
                    "Installation stopped. {e}\nRollback incomplete. Keep your backups. {recovery}"
                )
                .into());
            }
            return Err(e);
        }
        Ok(())
    }
    fn install(&self, source: &Path, mode: &Mode, created: &mut Created) -> Result<()> {
        let mut files = BTreeMap::new();
        for name in BINARIES {
            files.insert(name.to_owned(), file_digest(&source.join(name))?);
        }
        created.folder(&self.dir)?;
        let created_dir = !created.dirs.is_empty();
        created.folder(&self.data)?;
        for name in BINARIES {
            let target = self.dir.join(name);
            mode.check(&target)?;
            let mut output = File::create_new(&target)?;
            std::io::copy(&mut open_single(&source.join(name))?, &mut output)?;
            output.sync_all()?;
            drop(output);
            if file_digest(&target)? != files[name] {
                return Err(tr(
                    "复制后的文件校验失败，尚未写入 Hook。",
                    "Copied files failed verification. Hooks remain unchanged.",
                )
                .into());
            }
            created.files.push((target, files[name].clone()));
        }
        if self.data != self.dir.join("data") {
            let raw = self
                .data
                .to_str()
                .ok_or(tr("数据路径无法编码。", "Could not encode the data path."))?
                .as_bytes();
            created.save(self.dir.join(DATA_PATH), raw)?;
            files.insert(DATA_PATH.into(), digest(raw));
        }
        let receipt = Receipt {
            version: env!("CARGO_PKG_VERSION").into(),
            dir: self.dir.clone(),
            data: self.data.clone(),
            registered: self.register,
            hooks: self.hooks.as_ref().map(|x| x.0.clone()),
            files,
            created_dir,
        };
        created.save(
            self.dir.join(MANIFEST),
            &serde_json::to_vec_pretty(&receipt)?,
        )?;
        if self.register {
            registration::register(&self.dir)?;
            created.registered = true;
        }
        if let Some((_, change)) = &self.hooks {
            created.started_hooks = true;
            change.apply(mode)?;
        }
        Ok(())
    }
}

struct Removal {
    receipt: Receipt,
    manifest: Vec<u8>,
    change: Option<hookfile::Change>,
    backups: Vec<(PathBuf, String)>,
}
impl Removal {
    fn plan(dir: &Path, mode: &Mode) -> Result<Self> {
        mode.check(dir)?;
        app_path(dir)?;
        let manifest = read_optional(&dir.join(MANIFEST))?.ok_or(tr(
            "未发现本工具的安装清单。",
            "XiaoLong installation manifest missing.",
        ))?;
        let receipt: Receipt = serde_json::from_slice(&manifest)
            .map_err(|_| tr("安装清单无法解析。", "Invalid installation manifest."))?;
        if receipt.dir != dir
            || receipt.version != env!("CARGO_PKG_VERSION")
            || receipt
                .files
                .keys()
                .any(|key| key != DATA_PATH && !BINARIES.contains(&key.as_str()))
            || BINARIES.iter().any(|key| !receipt.files.contains_key(*key))
        {
            return Err(tr(
                "安装清单与本目录或版本不一致，停止卸载。",
                "Manifest does not match this folder or version. Uninstall stopped.",
            )
            .into());
        }
        if receipt.registered && matches!(mode, Mode::Sandbox(_)) {
            return Err(tr(
                "沙盒不处理系统注册。",
                "System registration disabled in sandbox.",
            )
            .into());
        }
        let mut backups = Vec::new();
        let change = if let Some(rec) = &receipt.hooks {
            let path = match mode {
                Mode::Windows => hooks_path()?,
                Mode::Sandbox(scope) => scope.join("mock-codex-home").join("hooks.json"),
            };
            mode.check(&path)?;
            let change = hookfile::plan_uninstall(&path, dir, rec)?;
            if let Some((name, sha)) = rec.original_backup() {
                mode.check(&name)?;
                if name.try_exists()? && file_digest(&name)? == sha {
                    backups.push((name, sha));
                }
            }
            if let Some(edit) = &change {
                if let (Some(old), Some(_)) = (&edit.before, &edit.after) {
                    backups.push((edit.backup.clone(), digest(old)));
                }
            }
            change
        } else {
            None
        };
        let plan = Self {
            receipt,
            manifest,
            change,
            backups,
        };
        plan.check_files()?;
        Ok(plan)
    }
    fn check_files(&self) -> Result<()> {
        let root = &self.receipt.dir;
        if read_optional(&root.join(MANIFEST))?.as_ref() != Some(&self.manifest) {
            return Err(tr("卸载清单已改变。", "The uninstall manifest changed.").into());
        }
        for (name, hash) in &self.receipt.files {
            let path = root.join(name);
            if path.try_exists()? && file_digest(&path)? != *hash {
                return Err(tr_format!(
                    "{name} 已被修改，停止清理以保护现有文件。",
                    "{name} changed. Cleanup stopped to protect your files."
                )
                .into());
            }
        }
        Ok(())
    }
    fn perform(self, mode: &Mode, recycle_backups: bool) -> Result<()> {
        self.check_files()?;
        let dir = &self.receipt.dir;
        if matches!(mode, Mode::Windows) && std::env::current_dir()?.starts_with(dir) {
            std::env::set_current_dir(
                dir.parent()
                    .ok_or(tr("缺少上级目录。", "Missing parent folder."))?,
            )?;
        }
        if let Some(change) = self.change {
            change.apply(mode)?;
        }
        if matches!(mode, Mode::Windows) {
            launch::disable_login_for(&dir.join("xiaolong.exe"))?;
            if self.receipt.registered {
                registration::unregister(dir)?;
            }
        }
        for name in std::iter::once(DATA_PATH).chain(BINARIES) {
            let path = dir.join(name);
            if let Some(expected) = self.receipt.files.get(name) {
                if path.try_exists()? {
                    if file_digest(&path)? != *expected {
                        return Err(tr(
                            "待清理文件已发生变化，请重试。",
                            "A file changed during cleanup. Try again.",
                        )
                        .into());
                    }
                    mode.recycle(&path)?;
                }
            }
        }
        if recycle_backups {
            for (name, sha) in self.backups {
                mode.check(&name)?;
                if file_digest(&name)? != sha {
                    return Err(tr(
                        "配置备份已被改动，文件已保留。",
                        "The settings backup changed and has been kept.",
                    )
                    .into());
                }
                mode.recycle(&name)?;
            }
        }
        mode.recycle(&dir.join(MANIFEST))?;
        let data = dir.join("data");
        if data == self.receipt.data && data.is_dir() && fs::read_dir(&data)?.next().is_none() {
            mode.recycle(&data)?;
        }
        if self.receipt.created_dir && fs::read_dir(dir)?.next().is_none() {
            mode.recycle(dir)?;
        }
        Ok(())
    }
}

#[path = "../setup/self_test.rs"]
mod self_test;
fn main() {
    Language::System.apply();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|arg| arg == "--self-test") {
        if args.len() != 2 {
            std::process::exit(2)
        }
        if let Err(err) = self_test::run(Path::new(&args[1])) {
            eprintln!("{err}");
            std::process::exit(1)
        }
        return;
    }
    if args.len() > 1 || args.first().is_some_and(|arg| arg != "--uninstall") {
        std::process::exit(2)
    }
    if let Err(e) = wizard::run(!args.is_empty()) {
        wizard::alert(std::ptr::null_mut(), &e.to_string());
        std::process::exit(1)
    }
}
