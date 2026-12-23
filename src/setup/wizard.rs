use super::*;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::*,
    System::{Com::*, LibraryLoader::GetModuleHandleW},
    UI::{Controls::EM_SETCUEBANNER, HiDpi::*, WindowsAndMessaging::*},
};

const CLICK: u32 = WM_APP + 31;
const WIDTH: i32 = 648;
const HEIGHT: i32 = 482;
fn title() -> &'static str {
    tr(
        "小珑  ·  桌宠安装与维护",
        "XiaoLong · Setup and maintenance",
    )
}

pub fn alert(owner: HWND, msg: &str) {
    unsafe {
        MessageBoxW(
            owner,
            wide(msg).as_ptr(),
            wide(title()).as_ptr(),
            MB_OK | MB_ICONWARNING,
        );
    }
}
unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND if w >> 16 == 0 => {
            PostMessageW(hwnd, CLICK, w, 0);
            0
        }
        WM_CLOSE => {
            PostMessageW(hwnd, CLICK, IDCANCEL as usize, 0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}
struct Form {
    hwnd: HWND,
    dpi: i32,
    body: HFONT,
    title: HFONT,
    controls: Vec<HWND>,
}
impl Drop for Form {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
            DeleteObject(self.body);
            DeleteObject(self.title);
        }
    }
}
impl Form {
    fn new() -> Result<Self> {
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
            let dpi = GetDpiForSystem() as i32;
            let name = wide("XiaoLong.Setup");
            let class = WNDCLASSW {
                lpszClassName: name.as_ptr(),
                lpfnWndProc: Some(proc),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
                hInstance: GetModuleHandleW(null()),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(std::io::Error::last_os_error().into());
            }
            let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
            let mut rect = RECT {
                left: 0,
                top: 0,
                right: WIDTH * dpi / 96,
                bottom: HEIGHT * dpi / 96,
            };
            AdjustWindowRectExForDpi(&mut rect, style, 0, 0, dpi as u32);
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            let hwnd = CreateWindowExW(
                0,
                name.as_ptr(),
                wide(title()).as_ptr(),
                style,
                ((GetSystemMetrics(SM_CXSCREEN) - width) / 2).max(0),
                ((GetSystemMetrics(SM_CYSCREEN) - height) / 2).max(0),
                width,
                height,
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            );
            if hwnd.is_null() {
                return Err(std::io::Error::last_os_error().into());
            }
            let font = |size: i32, weight: u32| {
                CreateFontW(
                    -size * dpi / 96,
                    0,
                    0,
                    0,
                    weight as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    0,
                    0,
                    CLEARTYPE_QUALITY as u32,
                    0,
                    wide(tr("Microsoft YaHei UI", "Segoe UI")).as_ptr(),
                )
            };
            Ok(Self {
                hwnd,
                dpi,
                body: font(15, FW_NORMAL),
                title: font(24, FW_SEMIBOLD),
                controls: vec![],
            })
        }
    }
    fn add(&mut self, id: usize, class: &str, text: &str, style: u32, rect: [i32; 4]) -> HWND {
        let [x, y, w, h] = rect.map(|v| v * self.dpi / 96);
        let ex = if class == "EDIT" { WS_EX_CLIENTEDGE } else { 0 };
        let hwnd = unsafe {
            CreateWindowExW(
                ex,
                wide(class).as_ptr(),
                wide(text).as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                x,
                y,
                w,
                h,
                self.hwnd,
                id as HMENU,
                GetModuleHandleW(null()),
                null(),
            )
        };
        self.controls.push(hwnd);
        let font = if id == 101 { self.title } else { self.body };
        unsafe {
            SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
        }
        hwnd
    }
    fn label(&mut self, y: i32, text: &str) {
        self.add(100, "STATIC", text, 0x80, [28, y, 592, 26]);
    }
    fn page(&mut self, title: &str) {
        for child in self.controls.drain(..) {
            unsafe {
                DestroyWindow(child);
            }
        }
        self.add(101, "STATIC", title, 0, [28, 22, 592, 38]);
    }
    fn button(&mut self, id: usize, text: &str, rect: [i32; 4]) {
        self.add(
            id,
            "BUTTON",
            text,
            WS_TABSTOP | if id == 1 { BS_DEFPUSHBUTTON as u32 } else { 0 },
            rect,
        );
    }
    fn check(&mut self, id: usize, text: &str, y: i32) {
        self.add(
            id,
            "BUTTON",
            text,
            BS_AUTOCHECKBOX as u32 | WS_TABSTOP,
            [28, y, 592, 27],
        );
    }
    fn checked(&self, id: i32) -> bool {
        unsafe { SendMessageW(GetDlgItem(self.hwnd, id), BM_GETCHECK, 0, 0) == 1 }
    }
    fn edit(&mut self, id: usize, y: i32, value: &str, hint: &str) {
        let h = self.add(
            id,
            "EDIT",
            value,
            WS_TABSTOP | ES_AUTOHSCROLL as u32,
            [28, y, 495, 31],
        );
        unsafe {
            SendMessageW(h, EM_SETCUEBANNER, 0, wide(hint).as_ptr() as isize);
        }
        self.button(id + 1, tr("选择…", "Browse…"), [533, y, 87, 31]);
    }
    fn text(&self, id: i32) -> String {
        unsafe {
            let item = GetDlgItem(self.hwnd, id);
            let mut buf = vec![0u16; GetWindowTextLengthW(item) as usize + 1];
            let count = GetWindowTextW(item, buf.as_mut_ptr(), buf.len() as i32);
            String::from_utf16_lossy(&buf[..count as usize])
                .trim()
                .to_owned()
        }
    }
    fn click(&self) -> i32 {
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if msg.hwnd == self.hwnd && msg.message == CLICK {
                    return msg.wParam as i32;
                }
                if IsDialogMessageW(self.hwnd, &msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            IDCANCEL
        }
    }
    fn select(&mut self, dir: &str, data: &str) -> Result<Option<Install>> {
        let mut fields = [dir.to_owned(), data.to_owned()];
        let mut flags = [false; 3];
        'language: loop {
            self.page(tr("把小珑安顿在哪儿？", "Where should XiaoLong live?"));
            self.button(43, tr("English", "简体中文"), [183, 420, 120, 36]);
            self.label(
                65,
                tr(
                    "程序目录    请选择全新或空白文件夹",
                    "App folder    Choose a new or empty folder",
                ),
            );
            self.edit(10, 94, &fields[0], tr("程序文件夹", "App folder"));
            self.label(
                140,
                tr(
                    "存档与皮肤    留空时放在程序目录下的 data 中",
                    "Settings and skins    Leave blank to use the app's data folder",
                ),
            );
            self.edit(
                12,
                169,
                &fields[1],
                tr("默认随程序存放", "Store with XiaoLong"),
            );
            self.label(
                217,
                tr(
                    "可选功能    默认均关闭",
                    "Optional features    Off by default",
                ),
            );
            self.check(
                20,
                tr(
                    "添加到 Windows 已安装应用（在当前用户注册表写入卸载项）",
                    "List in Installed apps (adds an uninstall entry to your user registry)",
                ),
                249,
            );
            self.check(
                21,
                tr(
                    "接收 Codex 事件（下一步读取 hooks.json 预览，确认后才写入）",
                    "Receive Codex events (preview hooks.json next, write only after approval)",
                ),
                286,
            );
            self.check(
                22,
                tr(
                    "我的 Codex 使用 cmd 运行 Hook（带空格的路径默认使用 PowerShell）",
                    "Use cmd for hooks (paths with spaces default to PowerShell)",
                ),
                323,
            );
            self.label(
                370,
                tr(
                    "不写入开机启动项。仅使用便携版时，直接运行原目录的 xiaolong.exe。",
                    "Setup adds no startup entry. For portable use, run xiaolong.exe directly.",
                ),
            );
            for (id, checked) in (20..=22).zip(flags) {
                unsafe {
                    SendMessageW(GetDlgItem(self.hwnd, id), BM_SETCHECK, checked as usize, 0);
                }
            }
            self.button(30, tr("卸载已有版本", "Uninstall…"), [28, 420, 144, 36]);
            self.button(IDCANCEL as usize, tr("取消", "Cancel"), [385, 420, 92, 36]);
            self.button(1, tr("下一步", "Next"), [488, 420, 132, 36]);
            loop {
                let id = self.click();
                match id {
                    43 => {
                        fields = [self.text(10), self.text(12)];
                        flags = [20, 21, 22].map(|id| self.checked(id));
                        if language::english() {
                            Language::Zh.apply()
                        } else {
                            Language::En.apply()
                        }
                        unsafe {
                            SetWindowTextW(self.hwnd, wide(title()).as_ptr());
                        }
                        continue 'language;
                    }
                    11 | 13 | 30 => match shell::folder(self.hwnd) {
                        Ok(Some(folder)) if id == 30 => {
                            if let Err(e) = self.uninstall(Path::new(&folder)) {
                                alert(self.hwnd, &e.to_string());
                            }
                            return Ok(None);
                        }
                        Ok(Some(folder)) => unsafe {
                            SetWindowTextW(GetDlgItem(self.hwnd, id - 1), wide(folder).as_ptr());
                        },
                        Ok(None) => (),
                        Err(e) => alert(self.hwnd, &e.to_string()),
                    },
                    1 => {
                        let plan = (|| -> Result<Install> {
                            let dir = PathBuf::from(self.text(10));
                            let data = match self.text(12) {
                                s if s.is_empty() => dir.join("data"),
                                s => s.into(),
                            };
                            let mut plan = Install {
                                dir,
                                data,
                                register: self.checked(20),
                                hooks: None,
                            };
                            plan.validate(&Mode::Windows)?;
                            if self.checked(21) {
                                plan.hooks = Some(hookfile::plan_install(
                                    &hooks_path()?,
                                    &plan.dir,
                                    self.checked(22),
                                )?);
                            }
                            Ok(plan)
                        })();
                        match plan {
                            Ok(p) => return Ok(Some(p)),
                            Err(e) => alert(self.hwnd, &e.to_string()),
                        }
                    }
                    IDCANCEL => return Ok(None),
                    _ => (),
                }
            }
        }
    }
    fn confirm(
        &mut self,
        title: &str,
        details: &str,
        action: &str,
        back: bool,
        has_backups: bool,
    ) -> i32 {
        self.page(title);
        self.add(
            40,
            "EDIT",
            &details.replace('\n', "\r\n"),
            WS_VSCROLL | WS_TABSTOP | (ES_MULTILINE | ES_READONLY | ES_AUTOVSCROLL) as u32,
            [28, 72, 592, if has_backups { 249 } else { 278 }],
        );
        if has_backups {
            self.check(
                43,
                tr(
                    "将上方列出且校验一致的自动备份也移入回收站（默认保留）",
                    "Also recycle the verified backups listed above (kept by default)",
                ),
                333,
            );
        }
        self.check(
            41,
            tr(
                "我已核对路径和上述变更，同意按预览执行。",
                "I have reviewed the paths and approve the changes shown above.",
            ),
            370,
        );
        if back {
            self.button(42, tr("上一步", "Back"), [28, 420, 96, 36]);
        }
        self.button(2, tr("取消", "Cancel"), [385, 420, 92, 36]);
        self.button(1, action, [488, 420, 132, 36]);
        loop {
            match self.click() {
                1 if !self.checked(41) => alert(
                    self.hwnd,
                    tr(
                        "请核对预览并勾选确认。",
                        "Review the preview and tick the confirmation box.",
                    ),
                ),
                id @ (1 | 2 | 42) => return id,
                _ => (),
            }
        }
    }
    fn installed(&mut self, dir: &Path, hook: bool) -> Result<()> {
        self.page(tr("小珑已就位", "XiaoLong is ready"));
        self.label(75, tr("程序目录", "App folder"));
        self.add(
            50,
            "EDIT",
            &dir.display().to_string(),
            (ES_READONLY | ES_AUTOHSCROLL) as u32,
            [28, 109, 592, 32],
        );
        self.label(
            178,
            if hook {
                tr(
                    "请在 Codex 中打开 /hooks，核对并信任新条目。",
                    "Open /hooks in Codex to review and trust the new entries.",
                )
            } else {
                tr(
                    "尚未接入 Codex 事件，仍可独立使用桌宠。",
                    "Hooks are off. XiaoLong can run independently.",
                )
            },
        );
        self.label(
            216,
            tr(
                "可为 start-together.exe 创建桌面快捷方式，同时打开小珑和 Codex。",
                "Create a shortcut to start-together.exe to launch XiaoLong and Codex together.",
            ),
        );
        self.button(31, tr("启动小珑", "Start XiaoLong"), [28, 275, 176, 44]);
        self.button(
            32,
            tr("与 Codex 一起启动", "Start with Codex"),
            [217, 275, 218, 44],
        );
        self.button(33, tr("卸载此版本", "Uninstall"), [28, 420, 140, 36]);
        self.button(2, tr("完成", "Done"), [488, 420, 132, 36]);
        loop {
            match self.click() {
                id @ (31 | 32) => {
                    let mut cmd = std::process::Command::new(dir.join("xiaolong.exe"));
                    if id == 32 {
                        cmd.arg("--together");
                    }
                    cmd.current_dir(dir).spawn()?;
                    return Ok(());
                }
                33 => return self.uninstall(dir),
                IDCANCEL => return Ok(()),
                _ => (),
            }
        }
    }
    fn uninstall(&mut self, dir: &Path) -> Result<()> {
        let plan = Removal::plan(dir, &Mode::Windows)?;
        let mut details = tr_format!("请先从托盘退出小珑。\n程序目录  {}\n保留存档与自定义文件  {}\n\n", "Quit XiaoLong from the tray first.\nApp folder  {}\nSettings and custom files to keep  {}\n\n",
            dir.display(),
            plan.receipt.data.display()
        );
        if let Some(change) = &plan.change {
            details.push_str(&tr_format!(
                "− 解除本安装的 Codex 事件  {}\n",
                "− Remove this installation's Codex hooks from {}\n",
                change.path.display()
            ));
            if change.after.is_some() {
                details.push_str(&tr_format!("原件未变时精确恢复。有后续编辑时仅移除本工具条目并重新排版。\n卸载前备份  {}\n", "Restore the original if unchanged. Otherwise remove only XiaoLong entries and reformat.\nPre-uninstall backup  {}\n",change.backup.display()));
            } else {
                details.push_str(tr(
                    "原先不存在的配置文件将移入回收站。\n",
                    "The settings file created during setup will go to the Recycle Bin.\n",
                ));
            }
        }
        if plan.receipt.registered {
            details.push_str(&format!("− HKCU\\{}\n", registration::KEY));
        }
        details.push_str(tr("− 停止此路径的监听，移除完全匹配的登录启动项（如有）。\n− 仅将校验通过的程序文件、安装清单及本工具创建的空目录移入回收站。\n", "− Stop this watcher and remove the exact matching startup entry, if present.\n− Recycle only verified app files, the manifest and empty folders created by setup.\n"));
        details.push_str(
            &plan
                .receipt
                .files
                .keys()
                .cloned()
                .collect::<Vec<_>>()
                .join(tr("、", ", ")),
        );
        let has_backups = !plan.backups.is_empty();
        if has_backups {
            details.push_str(tr(
                "\n\n可选回收的配置备份",
                "\n\nSettings backups eligible for recycling",
            ));
            for (path, _) in &plan.backups {
                details.push_str(&format!("\n{}", path.display()));
            }
        }
        if self.confirm(
            tr("核对卸载内容", "Review removal"),
            &details,
            tr("确认卸载", "Uninstall"),
            false,
            has_backups,
        ) == 1
        {
            let recycle = has_backups && self.checked(43);
            plan.perform(&Mode::Windows,recycle).map_err(|e|tr_format!("未完全卸载。请退出小珑后，在原始交付包打开 pet-setup.exe，选择“卸载已有版本”重试。\n{e}", "Uninstall incomplete. Quit XiaoLong and retry via Uninstall in the original pet-setup.exe.\n{e}"))?;
            unsafe {
                MessageBoxW(
                    self.hwnd,
                    wide(tr(
                        "已按所选范围完成卸载。已有存档与自定义文件已保留。",
                        "Uninstall complete. Settings and custom files were kept.",
                    ))
                    .as_ptr(),
                    wide(title()).as_ptr(),
                    MB_OK | MB_ICONINFORMATION,
                );
            }
        }
        Ok(())
    }
}

fn preview(plan: &Install) -> Result<String> {
    let mut out = tr_format!(
        "程序目录  {}\n存档目录  {}\n+ {} 和安装清单\n",
        "App folder  {}\nData folder  {}\n+ {} and installation manifest\n",
        plan.dir.display(),
        plan.data.display(),
        BINARIES.join(tr("、", ", "))
    );
    if plan.data != plan.dir.join("data") {
        out.push_str(tr(
            "+ data-dir.txt 指向自选目录\n",
            "+ Point data-dir.txt to the chosen folder\n",
        ));
    }
    if plan.register {
        out.push_str(&tr_format!(
            "+ 添加当前用户的标准卸载项\nHKCU\\{}\n",
            "+ Register an uninstall entry for this user\nHKCU\\{}\n",
            registration::KEY
        ));
    }
    if let Some((meta, change)) = &plan.hooks {
        out.push_str(&tr_format!(
            "\n配置文件  {}\n",
            "\nSettings file  {}\n",
            change.path.display()
        ));
        if change.before.is_some() {
            out.push_str(&tr_format!(
                "保留原有处理器，合并后重新排版。变更前备份至\n{}\n",
                "Keep existing handlers and reformat after merging. Back up first to\n{}\n",
                change.backup.display()
            ));
        } else {
            out.push_str(tr(
                "新建配置文件，原先没有该文件。\n",
                "Create a new settings file. None exists yet.\n",
            ));
        }
        out.push_str(&tr_format!("+ 各添加 1 个异步命令（async=true，外层超时 1 秒）\n{}\n+ {}\n\n仅在 Codex 内手动信任后生效。不自动审批，不改写提示词。", "+ Add one asynchronous command per event (async=true, outer timeout 1 second)\n{}\n+ {}\n\nRequires manual trust in Codex. No automatic approvals or prompt changes.",
            hookfile::EVENTS.join(tr("、", ", ")),hookfile::command(&plan.dir,meta.cmd_shell)?));
    } else {
        out.push_str(tr(
            "\n不读取或修改 Codex 配置。",
            "\nCodex settings will remain unread and unchanged.",
        ));
    }
    out.push_str(tr("\n\n若安装失败，仅将本次新增且校验通过的文件与新建空目录移入回收站。", "\n\nIf setup fails, only new, verified files and newly created empty folders will be recycled."));
    Ok(out)
}

fn execute(uninstall: bool) -> Result<()> {
    let src = setup_dir()?;
    let mut form = Form::new()?;
    if uninstall {
        return form.uninstall(&src);
    }
    if src.join(MANIFEST).try_exists()? {
        let manifest = read_optional(&src.join(MANIFEST))?
            .ok_or(tr("缺少安装清单。", "Missing installation manifest."))?;
        let receipt: Receipt = serde_json::from_slice(&manifest)
            .map_err(|_| tr("清单无法解析。", "Invalid manifest."))?;
        if receipt.dir != src {
            return Err(tr(
                "请从原安装目录启动维护工具。",
                "Run this tool from the original installation folder.",
            )
            .into());
        }
        return form.installed(&src, receipt.hooks.is_some());
    }
    let mut dir = if Path::new(r"E:\").is_dir() {
        tr(r"E:\小珑桌宠", r"E:\XiaoLong").to_owned()
    } else {
        String::new()
    };
    let mut data = String::new();
    while let Some(plan) = form.select(&dir, &data)? {
        dir = plan.dir.display().to_string();
        data = if plan.data == plan.dir.join("data") {
            String::new()
        } else {
            plan.data.display().to_string()
        };
        match form.confirm(
            tr("核对安装变更", "Review changes"),
            &preview(&plan)?,
            tr("确认安装", "Install"),
            true,
            false,
        ) {
            1 => {
                let hook = plan.hooks.is_some();
                plan.perform(&src, &Mode::Windows)?;
                return form.installed(Path::new(&dir), hook);
            }
            42 => continue,
            _ => break,
        }
    }
    Ok(())
}

pub fn run(uninstall: bool) -> Result<()> {
    let hr = unsafe { CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) };
    if hr < 0 {
        return Err(tr(
            "无法初始化 Windows 文件选择器。",
            "Cannot initialize the Windows folder picker.",
        )
        .into());
    }
    let result = execute(uninstall);
    unsafe {
        CoUninitialize();
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn setup_preview_keeps_paths_and_explains_opt_in() {
        let dir = PathBuf::from(r"E:\小珑 Demo");
        let plan = Install {
            data: dir.join("data"),
            dir,
            register: false,
            hooks: None,
        };
        for (lang, needle) in [
            (Language::En, "unread and unchanged"),
            (Language::Zh, "不读取或修改"),
        ] {
            lang.apply();
            let details = preview(&plan).unwrap();
            assert!(details.contains(needle) && details.contains(r"E:\小珑 Demo"));
            assert!(!details.contains("HKCU") && !details.contains("async=true"));
        }
    }
}
