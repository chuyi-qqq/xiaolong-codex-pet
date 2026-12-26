#[path = "desktop.rs"]
mod desktop;
#[path = "menu.rs"]
mod menu;
#[path = "motion.rs"]
mod motion;
#[path = "panel.rs"]
mod panel;
#[path = "theme.rs"]
mod theme;
use crate::{
    art::{self, Art, Pose},
    bridge::{self, Bridge, Mood},
    launch,
};
use crate::{
    captions::{heading, status},
    language::{english, tr, Language},
};
use menu::Popup;
use panel::Panel;
use serde::{Deserialize, Serialize};
use std::{
    env, fs,
    io::Write,
    mem::size_of,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::mpsc,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{LibraryLoader::GetModuleHandleW, Threading::CreateMutexW},
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

const TRAY_ACTION: u32 = WM_APP + 19;
const TRAY: u32 = WM_APP + 10;
const PLACE: u32 = WM_APP + 11;
const RESTART: u32 = WM_APP + 12;
const REVEAL: u32 = WM_APP + 14;
const SHOW_DEMO: u32 = WM_APP + 13;
const CLASS: &str = "XiaoLong.Moon.Desktop.01";
const SIZES: [u32; 5] = [128, 168, 208, 260, 316];

#[link(name = "user32")]
extern "system" {
    fn MessageBeep(kind: u32) -> i32;
}

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn message(s: &str, kind: u32) -> i32 {
    unsafe {
        MessageBoxW(
            null_mut(),
            w(s).as_ptr(),
            w(tr("小珑 · GPT 龙娘", "XiaoLong · Desktop pet")).as_ptr(),
            kind | MB_TOPMOST,
        )
    }
}
fn report(err: String) {
    message(&err, MB_ICONWARNING | MB_OK);
}
fn dir() -> Result<PathBuf, String> {
    let base = env::current_exe().map_err(|e| e.to_string())?;
    let p = base.with_file_name("data-dir.txt");
    if p.exists() {
        let text = fs::read_to_string(&p).map_err(|e| e.to_string())?;
        let root = PathBuf::from(text.trim());
        if !local_dir(&root) || !root.is_dir() {
            return Err(tr(
                "数据路径已失效。请检查 data-dir.txt。",
                "Data folder unavailable. Check data-dir.txt.",
            )
            .into());
        }
        Ok(root)
    } else {
        let data = base.with_file_name("data");
        if !local_dir(&data) {
            return Err(tr(
                "请将小珑放在本地的独立目录。",
                "Place XiaoLong in its own local folder.",
            )
            .into());
        }
        Ok(data)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Prefs {
    scale: u32,
    pos: Option<(i32, i32)>,
    mute: bool,
    locked: bool,
    skin: u8,
    edge: bool,
    lively: bool,
    local: bool,
    quit_with_codex: bool,
    show_quota: bool,
    show_task: bool,
    show_names: bool,
    #[serde(skip_serializing_if = "Prefs::sidebar_default")]
    sidebar: bool,
    private: bool,
    night: bool,
    roam: bool,
    topmost: bool,
    avoid_fullscreen: bool,
    fade_fullscreen: bool,
    #[serde(skip)]
    game: bool,
    eco: bool,
    opacity: u8,
    language: Language,
}
impl Prefs {
    fn sidebar_default(value: &bool) -> bool {
        *value
    }
    fn titles_enabled(&self) -> bool {
        !self.private && self.show_names && self.show_task
    }
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            scale: 208,
            pos: None,
            mute: true,
            locked: false,
            skin: 0,
            edge: true,
            lively: true,
            local: true,
            quit_with_codex: true,
            show_quota: true,
            show_task: true,
            show_names: true,
            sidebar: true,
            private: false,
            night: false,
            roam: true,
            topmost: true,
            avoid_fullscreen: true,
            fade_fullscreen: true,
            game: false,
            eco: false,
            opacity: 100,
            language: Language::System,
        }
    }
}
fn local_dir(root: &Path) -> bool {
    use std::path::{Component, Prefix};
    let mut parts = root.components();
    matches!(parts.next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_))) &&
        matches!(parts.next(),Some(Component::RootDir)) && root.file_name().is_some() &&
        parts.all(|c| matches!(c,Component::Normal(s) if !s.eq_ignore_ascii_case(".codex") && !s.to_string_lossy().contains(':'))) &&
        root.ancestors().all(|p| match p.try_exists(){Ok(true)=>regular(p), Ok(false)=>true, Err(_)=>false})
}
fn regular(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    path.symlink_metadata()
        .is_ok_and(|m| m.file_attributes() & 0x400 == 0)
}
fn load_prefs(root: &Path) -> Result<Prefs, String> {
    let f = root.join("xiaolong.settings.json");
    if !f.exists() {
        return Ok(Prefs::default());
    }
    if !regular(&f) || f.metadata().map_or(true, |m| m.len() > 8192) {
        return Err(tr(
            "偏好设置路径不安全，已停止读取。",
            "Unsafe settings path. Reading stopped.",
        )
        .into());
    }
    let mut p: Prefs =
        serde_json::from_slice(&fs::read(f).map_err(|e| e.to_string())?).map_err(|_| {
            tr(
                "偏好设置无效，已保留原文件。",
                "Invalid settings. The original file was kept.",
            )
        })?;
    if !SIZES.contains(&p.scale) {
        p.scale = 208
    }
    if !desktop::OPACITY.contains(&p.opacity) {
        p.opacity = 100;
    }
    p.skin = p.skin.min(2);
    Ok(p)
}
fn save(root: &Path, p: &Prefs) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };
    let widepath = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    fs::create_dir_all(root).map_err(|e| e.to_string())?;
    if !regular(root) {
        return Err(tr(
            "不能写入重定向的数据目录。",
            "Cannot write to a redirected data folder.",
        )
        .into());
    }
    let dest = root.join("xiaolong.settings.json");
    let temp = root.join(format!("xiaolong.{}.new", std::process::id()));
    let bytes = serde_json::to_vec_pretty(p).map_err(|e| e.to_string())?;
    let mut f = fs::File::create_new(&temp).map_err(|e| e.to_string())?;
    f.write_all(&bytes)
        .and_then(|_| f.sync_all())
        .map_err(|e| e.to_string())?;
    drop(f);
    if unsafe {
        MoveFileExW(
            widepath(&temp).as_ptr(),
            widepath(&dest).as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        return Err(tr("保存偏好设置失败。", "Could not save settings.").into());
    }
    Ok(())
}

unsafe extern "system" fn proc(hwnd: HWND, m: u32, a: usize, b: isize) -> isize {
    match m {
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        WM_DISPLAYCHANGE | WM_DPICHANGED | WM_SETTINGCHANGE => {
            PostMessageW(hwnd, PLACE, 0, 0);
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        TRAY => {
            if matches!(b as u32, WM_LBUTTONUP | WM_RBUTTONUP) {
                PostMessageW(hwnd, TRAY_ACTION, a, b);
            }
            0
        }
        WM_CAPTURECHANGED => {
            PostMessageW(hwnd, WM_APP + 16, 0, 0);
            0
        }
        WM_CLOSE => {
            PostMessageW(hwnd, WM_APP + 15, 0, 0);
            0
        }
        _ => {
            if m >= 0xc000 {
                static TASK: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
                if m == *TASK.get_or_init(|| RegisterWindowMessageW(w("TaskbarCreated").as_ptr())) {
                    PostMessageW(hwnd, RESTART, 0, 0);
                    return 0;
                }
            }
            DefWindowProcW(hwnd, m, a, b)
        }
    }
}

fn screen(p: POINT) -> RECT {
    unsafe {
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut info) != 0 {
            info.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: GetSystemMetrics(SM_CXSCREEN),
                bottom: GetSystemMetrics(SM_CYSCREEN),
            }
        }
    }
}
fn restrict(x: i32, y: i32, n: i32, edge: bool) -> POINT {
    let r = screen(POINT {
        x: x.saturating_add(n / 2),
        y: y.saturating_add(n / 2),
    });
    let over = if edge { n / 3 } else { 0 };
    POINT {
        x: x.clamp(r.left - over, (r.right - n + over).max(r.left - over)),
        y: y.clamp(r.top, (r.bottom - n).max(r.top)),
    }
}
fn cursor() -> POINT {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p) };
    p
}
fn physical(logic: u32, dpi: u32) -> u32 {
    (logic * dpi / 96).clamp(96, 520)
}
fn create_window(pos: POINT) -> Result<HWND, String> {
    unsafe {
        let class = w(CLASS);
        let hinstance = GetModuleHandleW(null());
        let wc = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: hinstance,
            lpszClassName: class.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_HAND),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            w(tr("小珑 · GPT 龙娘", "XiaoLong · Desktop pet")).as_ptr(),
            WS_POPUP,
            pos.x,
            pos.y,
            100,
            100,
            null_mut(),
            null_mut(),
            hinstance,
            null(),
        );
        if hwnd.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        Ok(hwnd)
    }
}
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    n: i32,
    height: i32,
}
impl Surface {
    fn new(n: u32) -> Result<Self, String> {
        Self::rectangular(n, n)
    }
    fn rectangular(n: u32, height: u32) -> Result<Self, String> {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return Err(tr("不能创建绘图设备", "Could not create the drawing device.").into());
            }
            let n = n as i32;
            let height = height as i32;
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: n,
                    biHeight: -height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut raw = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut raw, null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                return Err(tr(
                    "不能创建透明画布",
                    "Could not create the transparent canvas.",
                )
                .into());
            }
            let old = SelectObject(dc, bitmap);
            Ok(Self {
                dc,
                old,
                bitmap,
                bits: raw.cast(),
                height,
                n,
            })
        }
    }
    fn upload(&self, pic: &tiny_skia::Pixmap) {
        assert_eq!(pic.data().len(), (self.n * self.height * 4) as usize);
        // Keep the original RGBA frame available for interrupted motion.
        let dib = unsafe { std::slice::from_raw_parts_mut(self.bits, pic.data().len()) };
        for (dst, &[r, g, b, a]) in dib
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(pic.data().as_chunks::<4>().0)
        {
            *dst = [b, g, r, a];
        }
    }
    fn display(&self, hwnd: HWND, pos: POINT) -> bool {
        self.display_alpha(hwnd, pos, 255)
    }
    fn display_alpha(&self, hwnd: HWND, pos: POINT, alpha: u8) -> bool {
        let size = SIZE {
            cx: self.n,
            cy: self.height,
        };
        let mix = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: alpha,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                null_mut(),
                &pos,
                &size,
                self.dc,
                &POINT::default(),
                0,
                &mix,
                ULW_ALPHA,
            ) != 0
        }
    }
}
impl Drop for Surface {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

fn icon() -> HICON {
    unsafe {
        let resource = LoadImageW(
            GetModuleHandleW(null()),
            std::ptr::without_provenance(1),
            IMAGE_ICON,
            32,
            32,
            LR_DEFAULTCOLOR,
        );
        if !resource.is_null() {
            return resource;
        }
        let Ok(surface) = Surface::new(32) else {
            return null_mut();
        };
        let sprite = Art::fallback(32);
        surface.upload(&sprite.draw(Pose::Idle, 0));
        let mask = CreateBitmap(32, 32, 1, 1, [0u8; 128].as_ptr().cast());
        let icon = CreateIconIndirect(&ICONINFO {
            fIcon: 1,
            hbmMask: mask,
            hbmColor: surface.bitmap,
            ..Default::default()
        });
        DeleteObject(mask);
        icon
    }
}
fn tray(hwnd: HWND, icon: HICON, action: u32) -> bool {
    tray_text(
        hwnd,
        icon,
        action,
        tr(
            "小珑 · 左键查看用量，右键管理",
            "XiaoLong · Click for usage · Right-click for settings",
        ),
    )
}
fn tray_text(hwnd: HWND, icon: HICON, action: u32, tip: &str) -> bool {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_MESSAGE | NIF_TIP | NIF_ICON,
        uCallbackMessage: TRAY,
        hIcon: icon,
        ..Default::default()
    };
    for (p, c) in data.szTip.iter_mut().zip(tip.encode_utf16().take(127)) {
        *p = c
    }
    unsafe { Shell_NotifyIconW(action, &data) != 0 }
}
fn toggle_pass(hwnd: HWND, pass: bool) {
    unsafe {
        let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if (style & WS_EX_TRANSPARENT != 0) == pass {
            return;
        }
        let style = if pass {
            style | WS_EX_TRANSPARENT
        } else {
            style & !WS_EX_TRANSPARENT
        };
        SetWindowLongW(hwnd, GWL_EXSTYLE, style as i32);
        SetWindowPos(
            hwnd,
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
        );
    }
}

fn state(m: Mood) -> (Pose, &'static str) {
    match m {
        Mood::Idle => (Pose::Idle, tr("我在呢。", "Right here!")),
        Mood::Working => (Pose::Type, tr("敲敲敲，正在干活！", "Tap tap tap!")),
        Mood::Thinking => (Pose::Think, tr("让我想想…", "Let me think…")),
        Mood::Approval => (
            Pose::Wait,
            tr("这一步，等你点头。", "Your approval is needed in Codex."),
        ),
        Mood::Done => (Pose::Cheer, tr("这一轮收好啦！", "That's a wrap!")),
        Mood::Interrupted => (Pose::Sad, tr("先停一下。", "Taking a break.")),
        Mood::Error => (
            Pose::Sad,
            tr("这次请求遇到问题。", "This request hit a snag."),
        ),
        Mood::Unknown => (
            Pose::Think,
            tr("任务状态暂不可用。", "Task status unavailable."),
        ),
    }
}
fn ask_watch() {
    let enabled = launch::login_watch_enabled();
    let verb = if enabled {
        tr("停用并移除", "Remove")
    } else {
        tr("启用并新增", "Add")
    };
    let Ok(command) = launch::login_watch_command() else {
        report(
            tr(
                "当前程序路径无法注册启动项。",
                "Cannot register startup from this location.",
            )
            .into(),
        );
        return;
    };
    let body=tr_format!("是否{verb}小珑的登录启动项？\n\n登录 Windows 时只启动轻量监听器。检测到 Codex 桌面主窗口后，才会显示小珑。\n不修改 Codex 或 hooks.json。\n\nHKCU\\{}\n{} = {}\n\n可在此菜单随时撤销。", "{verb} XiaoLong's sign-in entry?\n\nA small watcher starts at Windows sign-in. XiaoLong appears when the main Codex desktop window opens.\nCodex and hooks.json stay unchanged.\n\nHKCU\\{}\n{} = {}\n\nYou can reverse this here at any time.",launch::LOGIN_RUN_KEY,launch::LOGIN_RUN_VALUE,command);
    if message(&body, MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES {
        if let Err(e) = launch::set_login_watch(!enabled) {
            report(e)
        }
    }
}
fn art_for(size: u32, skin: u8, root: &Path) -> Option<Art> {
    match skin {
        1 => Some(Art::fallback(size)),
        2 => Art::skin(size, &root.join("skin")),
        _ => Some(Art::new(size)),
    }
}
struct Drag {
    card_open: bool,
    at: POINT,
    origin: POINT,
    moved: bool,
    started: Instant,
}
struct Scene {
    hwnd: HWND,
    prefs: Prefs,
    dir: PathBuf,
    panel: Panel,
    badge: Panel,
    placed: POINT,
    idle_since: Instant,
    clock: Instant,
    gaze: [f32; 2],
    greeting: motion::Greeting,
    tail_hover: motion::TailHover,
    touches: usize,
    petted: Instant,
    popup: Popup,
    bridge: Bridge,
    recent: Option<(Instant, bridge::Snapshot)>,
    surface: Surface,
    pos: POINT,
    dpi: u32,
    art: Art,
    mood: Mood,
    change: Instant,
    drag: Option<Drag>,
    swing: motion::Swing,
    anim: Option<(Pose, Instant, u64)>,
    demo: Option<Instant>,
    card: Option<Instant>,
    bubble: Option<Instant>,
    last_draw: Instant,
    last_card: Instant,
    last_pose: Pose,
    actor: art::Animator,
    last_demo: Option<Pose>,
    icon: HICON,
    in_tray: bool,
    resident: desktop::Resident,
    alpha: u8,
    refresh_until: Option<Instant>,
    next_skin: Instant,
    skin_age: u128,
    pending: Option<mpsc::Receiver<Option<(Art, u32)>>>,
}
fn signature(dir: &Path) -> u128 {
    let Ok(files) = fs::read_dir(dir) else {
        return 0;
    };
    files
        .take(32)
        .flatten()
        .filter_map(|item| item.metadata().ok())
        .filter_map(|m| m.modified().ok())
        .filter_map(|s| s.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|s| s.as_nanos())
        .max()
        .unwrap_or_default()
}
// Keep the saved position independent of the animation. An interrupted jump eases home.
fn glide(anchor: POINT, last: POINT, work: RECT, n: i32, (dx, dy): (f32, f32)) -> POINT {
    let left = (anchor.x - work.left).max(0);
    let right = (work.right - anchor.x - n).max(0);
    let sign = if (dx < 0. && left < right) || (dx > 0. && right < left) {
        -1.
    } else {
        1.
    };
    let x = anchor.x + ((dx * sign * n as f32).round() as i32).clamp(-left, right);
    let y = anchor.y
        + ((dy * n as f32).round() as i32).clamp(
            -(anchor.y - work.top).max(0),
            (work.bottom - anchor.y - n).max(0),
        );
    let ease = |v: i32, to: i32| {
        if (to - v).abs() <= 3 {
            to
        } else {
            v + (to - v) * 2 / 5
        }
    };
    POINT {
        x: ease(last.x, x),
        y: ease(last.y, y),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CardAction {
    Wait,
    Usage,
    Settings,
}

#[derive(Default)]
struct CardClick(Option<(HWND, u32)>);

impl CardClick {
    fn event(&mut self, hwnd: HWND, m: u32, target: bool) -> Option<CardAction> {
        let down = match m {
            WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                self.0 = target.then_some((hwnd, m));
                return target.then_some(CardAction::Wait);
            }
            WM_LBUTTONUP => WM_LBUTTONDOWN,
            WM_RBUTTONUP => WM_RBUTTONDOWN,
            _ => return None,
        };
        let pressed = self.0.take();
        if !target {
            return None;
        }
        Some(if pressed != Some((hwnd, down)) {
            CardAction::Wait
        } else if down == WM_LBUTTONDOWN {
            CardAction::Usage
        } else {
            CardAction::Settings
        })
    }
}

impl Scene {
    fn rect(&self) -> RECT {
        let POINT { x, y } = self.placed;
        RECT {
            left: x,
            top: y,
            right: x + self.surface.n,
            bottom: y + self.surface.n,
        }
    }
    fn persist(&self) {
        if let Err(e) = save(&self.dir, &self.prefs) {
            report(e)
        }
    }
    fn tip(&mut self, text: &str) {
        if self.popup.is_open() || self.resident.hidden() || self.resident.quiet() {
            return;
        }
        self.panel.pinned = false;
        self.card = None;
        self.badge.hide();
        self.panel.show(self.rect(), self.dpi, text, &[]);
        self.bubble = Some(Instant::now() + Duration::from_millis(2000));
    }
    fn quota(&mut self) {
        self.badge.hide();
        let snap = self.bridge.snapshot();
        let title = if self.refresh_until.is_some_and(|end| Instant::now() < end) {
            tr("小珑 · 刷新本地记录…", "Refreshing local data…").into()
        } else if snap.active > 1 {
            tr_format!(
                "小珑 · {} 个活跃任务",
                "XiaoLong · {} active tasks",
                snap.active
            )
        } else if let Some(seconds) = snap.elapsed_secs {
            format!("{} · {}", status(&snap.task), panel::elapsed_label(seconds))
        } else if snap.task.is_empty() || snap.task == "暂无任务" {
            tr("小珑 · 额度与用量", "XiaoLong · Usage").into()
        } else {
            tr_format!("小珑 · {}", "XiaoLong · {}", status(&snap.task))
        };
        let u = snap.usage;
        if self.card.is_some() && !self.panel.moving() {
            self.panel.animate = !self.prefs.eco && motion::enabled();
        }
        self.panel
            .tasks(if self.prefs.private { &[] } else { &snap.tasks });
        let total = if snap.active <= 1 {
            u.turn
        } else if snap.active > 4 {
            None
        } else {
            snap.tasks
                .iter()
                .take(snap.active)
                .try_fold(0u64, |sum, t| sum.checked_add(t.tokens?))
        };
        self.panel.detail(
            self.rect(),
            self.dpi,
            &title,
            &snap.lines,
            [
                u.week,
                total,
                snap.tokens,
                u.last,
                u.input,
                u.cached,
                u.output,
                u.reasoning,
                u.output_60s,
            ],
            snap.token_source == "本次运行" && snap.tokens.is_some(),
        );
        self.last_card = Instant::now();
    }
    fn close_card(&mut self) {
        self.panel.dismiss();
        self.card = None;
        self.refresh_until = None;
    }
    fn hide(&mut self) {
        self.panel.hide();
        self.bubble = None;
        self.card = None;
        self.refresh_until = None;
    }
    fn move_to(&mut self, x: i32, y: i32) {
        self.pos = restrict(x, y, self.surface.n, self.prefs.edge);
        self.placed = self.pos;
        unsafe {
            SetWindowPos(
                self.hwnd,
                null_mut(),
                self.pos.x,
                self.pos.y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
    fn reload(&mut self) {
        let n = physical(self.prefs.scale, self.dpi);
        let root = self.dir.clone();
        let mode = self.prefs.skin;
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(art_for(n, mode, &root).map(|v| (v, n)));
        });
    }
    fn apply_skin(&mut self) {
        if self.prefs.skin == 2 && self.next_skin.elapsed() > Duration::from_secs(2) {
            self.next_skin = Instant::now();
            let age = signature(&self.dir.join("skin"));
            if self.skin_age != age {
                self.skin_age = age;
                self.reload()
            }
        }
        if let Some(Ok(changed)) = self.pending.as_ref().map(|rx| rx.try_recv()) {
            self.pending = None;
            if let Some((art, n)) = changed {
                if let Ok(s) = Surface::new(n) {
                    let diff = self.surface.n - n as i32;
                    self.art = art;
                    self.actor = art::Animator::default();
                    self.surface = s;
                    self.move_to(self.pos.x + diff / 2, self.pos.y + diff);
                    self.draw(self.last_pose, 0);
                    self.prefs.pos = Some((self.pos.x, self.pos.y));
                    self.persist();
                }
            } else {
                self.tip(tr(
                    "皮肤未通过校验，已保留原画。",
                    "Invalid skin. Keeping the current one.",
                ));
            }
        }
    }
    fn draw(&mut self, pose: Pose, ms: u64) {
        let t = self.clock.elapsed().as_secs_f32();
        let n = self.surface.n as f32;
        let mouse = cursor();
        let x = (mouse.x - self.placed.x) as f32 / n - 0.55;
        let y = (mouse.y - self.placed.y) as f32 / n - 0.36;
        let weight = if self.prefs.lively && !self.prefs.locked {
            1. - (x.hypot(y) - 0.65).clamp(0., 1.65) / 1.65
        } else {
            0.
        };
        let idle = matches!(self.mood, Mood::Idle | Mood::Done)
            && self.prefs.lively
            && !self.prefs.locked
            && self.anim.is_none()
            && self.drag.is_none()
            && self.demo.is_none()
            && self.card.is_none()
            && self.bubble.is_none()
            && !self.popup.is_open()
            && !matches!(
                pose,
                Pose::Fly | Pose::Hop | Pose::Nap | Pose::Wave | Pose::Cheer
            );
        let near_tail = idle
            && self.art.is_builtin()
            && matches!(pose, Pose::Idle | Pose::Listen | Pose::Sway)
            && self.actor.over_tail(x + 0.55, y + 0.36);
        let away = x.abs() > 0.65 || !(-0.43..0.72).contains(&y);
        if self.tail_hover.observe(t, near_tail, away) {
            self.anim = Some((Pose::TailTap, Instant::now(), art::TAIL_TAP_MS));
            self.petted = Instant::now();
        } else if self.greeting.observe(t, x, y + 0.36, idle) {
            self.anim = Some((Pose::Wave, Instant::now(), art::WAVE_MS));
            self.petted = Instant::now();
        }
        let rest = motion::resting_look(t);
        let aim = [
            (1. - weight) * rest[0] + weight * (x * 2.8).clamp(-1., 1.),
            (1. - weight) * rest[1] + weight * (y * 2.8).clamp(-1., 1.),
        ];
        let fade = 1. - (-self.last_draw.elapsed().as_secs_f32() * 17.).exp();
        for (current, to) in self.gaze.iter_mut().zip(aim) {
            *current += (to - *current) * fade
        }
        let tilt = self
            .swing
            .angle(self.drag.as_ref().is_some_and(|d| d.moved));
        self.surface
            .upload(self.actor.draw(&self.art, pose, ms, t, self.gaze, tilt));
        let r = self.rect();
        let near = !self.prefs.locked
            && mouse.x >= r.left - 10
            && mouse.x < r.right + 10
            && mouse.y >= r.top - 10
            && mouse.y < r.bottom + 10;
        let target = desktop::alpha(
            self.prefs.opacity,
            near || self.drag.is_some() || self.popup.is_open() || self.mood == Mood::Approval,
        );
        self.alpha = target.clamp(self.alpha.saturating_sub(22), self.alpha.saturating_add(40));
        self.surface
            .display_alpha(self.hwnd, self.placed, self.alpha);
        self.last_draw = Instant::now();
        self.last_pose = pose;
    }
    fn short_action(&mut self, pose: Pose, time: u64) {
        self.demo = None;
        self.anim = Some((pose, Instant::now(), time));
        self.draw(pose, 0);
    }
    fn frame(&mut self) {
        let now = Instant::now();
        // Keep drawing independent of the slower local usage feed.
        let (stamp, snap) = self
            .recent
            .take()
            .filter(|(time, _)| now.duration_since(*time) < Duration::from_millis(120))
            .unwrap_or_else(|| (now, self.bridge.snapshot()));
        if self.in_tray
            && !self
                .resident
                .tray_hint(self.hwnd, self.icon, &snap, &self.prefs)
        {
            self.reconnect_tray();
        }
        if !self.popup.is_open() && self.drag.is_none() {
            let was_quiet = self.resident.quiet();
            let hidden = self.resident.update(
                self.hwnd,
                self.popup.hwnd,
                [self.badge.handle(), self.panel.handle()],
                &self.prefs,
            );
            if was_quiet != self.resident.quiet() {
                self.sync_pass();
                self.idle_since = now;
                if self.resident.quiet() {
                    self.hide();
                    self.demo = None;
                    self.anim = None;
                    self.actor = art::Animator::default();
                }
            }
            if hidden {
                self.suspend();
                return;
            }
            if unsafe { IsWindowVisible(self.hwnd) } == 0 {
                self.reveal();
            }
        }
        let quiet = self.resident.quiet();
        if !quiet {
            self.apply_skin();
        }
        if self.card.is_some() && self.panel.hovered(cursor()) {
            let grace = now + Duration::from_secs(4);
            self.card = self.card.map(|end| end.max(grace));
        }
        if self.bubble.is_some_and(|end| now >= end) {
            self.hide()
        }
        if !self.panel.pinned && self.card.is_some_and(|end| now >= end) {
            self.close_card()
        }
        if self.card.is_some() && self.last_card.elapsed().as_millis() >= 1000 {
            self.quota()
        }
        let mood = snap.mood;

        if self.mood != mood {
            self.mood = mood;
            self.change = now;
            self.idle_since = now;
            if matches!(
                mood,
                Mood::Approval | Mood::Done | Mood::Error | Mood::Interrupted | Mood::Unknown
            ) {
                if self.card.is_none()
                    && !self.popup.is_open()
                    && (snap.tasks.is_empty() || !self.prefs.show_task || self.prefs.private)
                {
                    self.tip(if mood == Mood::Done && snap.task == "任务已完成" {
                        status(&snap.task)
                    } else {
                        state(mood).1
                    })
                }
                if !quiet && !self.prefs.mute && matches!(mood, Mood::Approval | Mood::Done) {
                    unsafe {
                        MessageBeep(MB_ICONINFORMATION);
                    }
                }
            }
            if matches!(
                mood,
                Mood::Approval
                    | Mood::Done
                    | Mood::Error
                    | Mood::Interrupted
                    | Mood::Working
                    | Mood::Thinking
            ) {
                self.anim = None;
                self.demo = None;
            }
        }
        let mut elapsed = self.change.elapsed().as_millis() as u64;
        let mut pose = state(self.mood).0;
        if self.mood == Mood::Done && elapsed >= 1550 {
            pose = Pose::Idle
        }
        if self
            .anim
            .is_some_and(|(_, at, span)| at.elapsed().as_millis() >= span as u128)
        {
            self.anim = None;
        }
        let busy = self.demo.is_some() || self.anim.is_some() || self.drag.is_some();
        let pause = self.popup.is_open() || self.card.is_some() || self.bubble.is_some();
        if quiet || busy || pause || pose != Pose::Idle {
            self.idle_since = now;
        } else if self.prefs.lively {
            (pose, elapsed) = art::idle(self.idle_since.elapsed().as_millis() as u64);
            if !self.prefs.roam && matches!(pose, Pose::Fly | Pose::Hop) {
                pose = Pose::Sway;
            }
        }
        if let Some((p, start, len)) = self.anim {
            pose = p;
            elapsed = (start.elapsed().as_millis() as u64).min(len);
        }
        if let Some(start) = self.demo {
            if let Some((p, t)) = art::demo(start.elapsed().as_millis() as u64) {
                pose = p;
                elapsed = t;
                if self.last_demo != Some(p) {
                    self.last_demo = Some(p);
                    let title = match p {
                        Pose::Idle => tr("演示 · 待机", "Demo · Idle"),
                        Pose::Think => tr("演示 · 思考", "Demo · Thinking"),
                        Pose::Type => tr("演示 · 敲键盘", "Demo · Typing"),
                        Pose::Wait => tr("演示 · 等你确认", "Demo · Waiting for approval"),
                        Pose::Cheer => tr("演示 · 这轮完成啦", "Demo · Celebrating"),
                        Pose::Drag => tr("演示 · 被拎起来啦", "Demo · Picked up"),
                        Pose::Land => tr("演示 · 落地", "Demo · Landing"),
                        Pose::Listen => tr("演示 · 侧耳听", "Demo · Listening"),
                        Pose::Groom => tr("演示 · 揉揉脸", "Demo · Rubbing her cheek"),
                        Pose::TailTap => tr("演示 · 逗尾巴", "Demo · Playing with her tail"),
                        Pose::Wave => tr("演示 · 挥挥手", "Demo · Waving"),
                        Pose::Hug => tr("演示 · 抱尾巴", "Demo · Tail hug"),
                        Pose::Nap => tr("演示 · 打个盹", "Demo · Napping"),
                        Pose::Stretch => tr("演示 · 伸懒腰", "Demo · Stretching"),
                        Pose::Fly => tr("演示 · 飞一圈", "Demo · Flying"),
                        Pose::Toss => tr("演示 · 玩星星", "Demo · Star toss"),
                        Pose::Chase => tr("演示 · 追蝴蝶", "Demo · Chasing a butterfly"),
                        Pose::Bubbles => tr("演示 · 追泡泡", "Demo · Bubbles"),
                        Pose::Constellation => tr("演示 · 画星座", "Demo · Starlight"),
                        Pose::Blossom => tr("演示 · 吹樱花", "Demo · Blowing petals"),
                        Pose::Heart => tr("演示 · 比个心", "Demo · Heart"),
                        Pose::Sway => tr("演示 · 晃晃脚", "Demo · Swinging feet"),
                        Pose::Drowse => tr("演示 · 打哈欠", "Demo · Yawning"),
                        Pose::Peek => tr("演示 · 躲猫猫", "Demo · Peekaboo"),
                        Pose::Hop => tr("演示 · 跳一跳", "Demo · Hopping"),
                        _ => tr("演示 · 摸摸头", "Demo · Head pat"),
                    };
                    if self.card.is_none() && !self.popup.is_open() {
                        self.tip(title)
                    }
                }
            } else {
                self.demo = None;
                self.last_demo = None;
            }
        }
        if let Some(press) = &self.drag {
            if press.moved {
                pose = Pose::Drag;
                elapsed = press.started.elapsed().as_millis() as u64
            }
        }
        let wait = if self.actor.transitioning() {
            10
        } else {
            match pose {
                Pose::Idle => 31,
                Pose::Drag | Pose::Pet | Pose::Land | Pose::Cheer => 12,
                Pose::Type => 25,
                Pose::Sad | Pose::Wait | Pose::Think => 42,
                _ => 24,
            }
        };
        let (opacity, badge_alpha) = self.resident.fade();
        self.badge.dim_badge(badge_alpha);
        if quiet {
            // Keep the DIB and the badge in the compositor. During play only a
            // task change requires a fresh portrait, even on a fast monitor.
            let alpha = desktop::alpha(self.prefs.opacity, false).min(opacity);
            let changed = self.last_pose != pose
                || self.placed.x != self.pos.x
                || self.placed.y != self.pos.y;
            if changed {
                self.placed = self.pos;
                self.surface
                    .upload(&self.art.draw_live(pose, 0, 0., [0.; 2]));
                self.last_pose = pose;
            }
            if changed || self.alpha != alpha {
                self.alpha = alpha;
                self.surface.display_alpha(self.hwnd, self.placed, alpha);
            }
        } else if self.last_pose != pose || self.last_draw.elapsed().as_millis() >= wait {
            if self.drag.is_none() && !self.popup.is_open() && self.card.is_none() {
                let delta = if self.prefs.roam || busy {
                    art::travel(pose, elapsed)
                } else {
                    (0., 0.)
                };
                if delta != (0., 0.) || self.placed.x != self.pos.x || self.placed.y != self.pos.y {
                    let n = self.surface.n;
                    let work = screen(POINT {
                        x: self.pos.x + n / 2,
                        y: self.pos.y + n / 2,
                    });
                    self.placed = glide(self.pos, self.placed, work, n, delta);
                }
            }
            self.draw(pose, elapsed)
        }
        if self.popup.is_open() {
            self.badge.hide();
            self.popup.update(&self.prefs, &snap);
        } else if self.card.is_none()
            && !self.panel.moving()
            && self.bubble.is_none()
            && (self.prefs.show_task || (self.prefs.show_quota && !self.prefs.private))
        {
            let task = self.prefs.show_task.then_some(snap.task.as_str());
            let lines = if self.prefs.show_quota && !self.prefs.private {
                snap.lines.as_slice()
            } else {
                &[]
            };
            self.badge
                .badge_tasks(if self.prefs.show_task && !self.prefs.private {
                    &snap.tasks
                } else {
                    &[]
                });
            self.badge.badge(self.rect(), self.dpi, task, lines);
        } else {
            self.badge.hide();
        }
        self.recent = Some((stamp, snap));
        unsafe {
            SetTimer(
                self.hwnd,
                1,
                if let Some(delay) = self.resident.delay() {
                    delay
                } else if self.actor.transitioning() {
                    if self.prefs.eco {
                        40
                    } else {
                        16
                    }
                } else {
                    desktop::cadence(pose, self.prefs.eco, self.drag.is_some())
                },
                None,
            );
        }
    }
    fn drag_event(&mut self, msg: u32) {
        let c = cursor();
        match msg {
            WM_LBUTTONDOWN => {
                let card_open = self.card.is_some();
                self.hide();
                self.popup.hide();
                self.anim = None;
                self.demo = None;
                self.swing.start(c);
                self.drag = Some(Drag {
                    card_open,
                    at: c,
                    origin: self.placed,
                    moved: false,
                    started: Instant::now(),
                });
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            WM_MOUSEMOVE => {
                if let Some(d) = self.drag.as_mut() {
                    let (dx, dy) = (c.x - d.at.x, c.y - d.at.y);
                    if d.moved || dx.abs() + dy.abs() > 5 {
                        d.moved = true;
                        self.swing.follow(c, self.surface.n);
                        let (x, y) = (d.origin.x + dx, d.origin.y + dy);
                        self.move_to(x, y);
                    }
                } else if self.mood == Mood::Idle
                    && self.prefs.lively
                    && self.petted.elapsed().as_secs() > 12
                    && self.anim.is_none()
                    && self.demo.is_none()
                    && self.card.is_none()
                    && !self.popup.is_open()
                    && c.y >= self.placed.y + self.surface.n / 10
                    && c.y < self.placed.y + self.surface.n / 3
                {
                    self.petted = Instant::now();
                    self.short_action(Pose::Pet, 1200)
                }
            }
            WM_LBUTTONUP => {
                unsafe {
                    ReleaseCapture();
                }
                if let Some(d) = self.drag.take() {
                    if d.moved {
                        let r = screen(c);
                        let n = self.surface.n;
                        if self.prefs.edge {
                            if self.pos.x <= r.left + 6 {
                                self.move_to(r.left - n / 3, self.pos.y)
                            } else if self.pos.x + n >= r.right - 6 {
                                self.move_to(r.right - 2 * n / 3, self.pos.y)
                            }
                        }
                        self.prefs.pos = Some((self.pos.x, self.pos.y));
                        self.persist();
                        self.short_action(Pose::Land, 560);
                    } else {
                        let rel = (c.y - self.placed.y) as f32 / self.surface.n as f32;
                        self.touches = self.touches.wrapping_add(1);
                        self.petted = Instant::now();
                        if rel < 0.39 {
                            match self.touches % 4 {
                                2 => self.short_action(Pose::Heart, art::HEART_MS),
                                3 => self.short_action(Pose::Peek, art::PEEK_MS),
                                _ => self.short_action(Pose::Pet, 1350),
                            }
                        } else if rel < 0.53 {
                            if self.touches & 1 == 0 {
                                self.short_action(Pose::Hug, art::HUG_MS)
                            } else {
                                self.short_action(Pose::Wave, art::WAVE_MS)
                            }
                        } else if !d.card_open {
                            self.command(1)
                        }
                    }
                }
            }
            _ => (),
        }
    }
    fn command(&mut self, id: u32) {
        self.recent = None;
        if id != 1 && id != 2 {
            self.hide()
        }
        match id {
            1 | 2 if self.resident.quiet() => {}
            1 | 2 if self.prefs.private => {
                self.tip(tr("隐私模式已开启", "Privacy mode is on"));
            }
            1 | 2 => {
                if id == 1 && self.card.is_some() {
                    self.close_card();
                    return;
                }
                if id == 2 {
                    self.bridge.refresh();
                    self.refresh_until = Some(Instant::now() + Duration::from_millis(900));
                }
                self.card = Some(Instant::now() + Duration::from_secs(12));
                self.bubble = None;
                self.quota();
            }
            3 => {
                self.last_demo = None;
                self.anim = None;
                self.demo = Some(Instant::now());
            }
            4 => {
                self.prefs.mute = !self.prefs.mute;
                self.persist()
            }
            5 => {
                if !self.in_tray && !self.prefs.locked {
                    report(
                        tr(
                            "托盘尚不可用，请稍后再锁定。",
                            "The tray is unavailable. Try again later.",
                        )
                        .into(),
                    );
                    return;
                }
                self.prefs.locked = !self.prefs.locked;
                self.sync_pass();
                self.persist();
                self.tip(if self.prefs.locked {
                    tr(
                        "已穿透 · 右击托盘图标可解锁",
                        "Click-through on · Right-click the tray to unlock",
                    )
                } else {
                    tr("我回来啦！", "I'm back!")
                });
            }
            6 => {
                self.prefs.edge = !self.prefs.edge;
                self.move_to(self.pos.x, self.pos.y);
                self.persist()
            }
            7 => {
                let r = screen(POINT::default());
                let n = self.surface.n;
                self.move_to(r.right - n - 26, r.bottom - n - 16);
                self.prefs.pos = None;
                self.persist()
            }
            8 => {
                if let Err(e) = launch::activate_codex() {
                    report(e)
                }
            }
            9 => ask_watch(),
            73 => {
                self.prefs.quit_with_codex = !self.prefs.quit_with_codex;
                self.persist();
            }
            10..=14 => {
                self.prefs.scale = SIZES[id as usize - 10];
                self.reload()
            }
            20..=22 => {
                if id == 22 && !self.dir.join("skin/idle.png").is_file() {
                    self.tip(tr(
                        "请先放入透明的 idle.png",
                        "Add a transparent idle.png first.",
                    ));
                    return;
                }
                self.prefs.skin = (id - 20) as u8;
                self.skin_age = signature(&self.dir.join("skin"));
                self.reload();
            }
            23 => {
                let path = self.dir.join("skin");
                if let Err(e) = fs::create_dir_all(&path) {
                    report(e.to_string());
                    return;
                }
                if regular(&path) {
                    unsafe {
                        ShellExecuteW(
                            self.hwnd,
                            w("open").as_ptr(),
                            w(&path.to_string_lossy()).as_ptr(),
                            null(),
                            null(),
                            SW_SHOWNORMAL,
                        );
                    }
                }
            }
            58 => {
                self.prefs.private = !self.prefs.private;
                self.panel.pinned = false;
                self.panel.tasks(&[]);
                self.badge.hide();
                self.badge.tasks(&[]);
                self.bridge
                    .set_titles(self.prefs.titles_enabled(), self.prefs.sidebar);
                self.resident.reset_hint();
                let snap = self.bridge.snapshot();
                if self.in_tray
                    && !self
                        .resident
                        .tray_hint(self.hwnd, self.icon, &snap, &self.prefs)
                {
                    self.reconnect_tray();
                }
                self.popup.refresh_content(snap);
                self.persist();
            }
            27..=29 | 53 | 74 => {
                let toggle = match id {
                    27 => &mut self.prefs.show_quota,
                    28 => &mut self.prefs.show_task,
                    53 => &mut self.prefs.show_names,
                    74 => &mut self.prefs.sidebar,
                    _ => &mut self.prefs.roam,
                };
                *toggle = !*toggle;
                self.bridge
                    .set_titles(self.prefs.titles_enabled(), self.prefs.sidebar);
                self.resident.reset_hint();
                self.persist();
            }
            25 => {
                self.prefs.lively = !self.prefs.lively;
                self.change = Instant::now();
                self.demo = None;
                self.anim = None;
                self.persist();
                self.tip(if self.prefs.lively {
                    tr("我自己玩一会儿。", "Time to play!")
                } else {
                    tr("安静陪着你。", "I'll keep you company.")
                });
            }
            26 => {
                self.prefs.local = !self.prefs.local;
                self.bridge.set_local_source(self.prefs.local);
                self.popup.refresh_content(self.bridge.snapshot());
                self.persist();
                self.tip(if self.prefs.local {
                    tr("已开启近期用量快照", "Local usage enabled")
                } else {
                    tr("已关闭近期用量快照", "Local usage disabled")
                });
            }
            64 => self.short_action(Pose::Listen, art::LISTEN_MS),
            65 => self.short_action(Pose::Groom, art::GROOM_MS),
            66 => self.short_action(Pose::TailTap, art::TAIL_TAP_MS),
            56 => self.short_action(Pose::Bubbles, art::BUBBLES_MS),
            57 => self.short_action(Pose::Constellation, art::CONSTELLATION_MS),
            49 => self.short_action(Pose::Blossom, art::BLOSSOM_MS),
            48 => self.short_action(Pose::Chase, art::CHASE_MS),
            41 => self.short_action(Pose::Fly, art::FLY_MS),
            42 => self.short_action(Pose::Toss, art::TOSS_MS),
            43 => self.short_action(Pose::Heart, art::HEART_MS),
            44 => self.short_action(Pose::Sway, art::SWAY_MS),
            45 => self.short_action(Pose::Drowse, art::DROWSE_MS),
            46 => self.short_action(Pose::Peek, art::PEEK_MS),
            47 => self.short_action(Pose::Hop, art::HOP_MS),
            37 => self.short_action(Pose::Wave, art::WAVE_MS),
            38 => self.short_action(Pose::Hug, art::HUG_MS),
            39 => self.short_action(Pose::Stretch, art::STRETCH_MS),
            40 => self.short_action(Pose::Nap, art::NAP_MS),
            30..=36 => {
                let pose = [
                    Pose::Think,
                    Pose::Type,
                    Pose::Wait,
                    Pose::Cheer,
                    Pose::Sad,
                    Pose::Drag,
                    Pose::Pet,
                ][id as usize - 30];
                self.short_action(pose, if id == 33 { 1500 } else { 3200 })
            }
            50 => {
                self.prefs.topmost = !self.prefs.topmost;
                desktop::set_topmost(self.hwnd, self.prefs.topmost);
                self.persist();
            }
            51 => {
                if !self.prefs.avoid_fullscreen {
                    self.prefs.avoid_fullscreen = true;
                    self.prefs.fade_fullscreen = true;
                } else if self.prefs.fade_fullscreen {
                    self.prefs.fade_fullscreen = false;
                } else {
                    self.prefs.avoid_fullscreen = false;
                }
                self.resident.defer();
                self.persist();
            }
            59 => {
                self.prefs.game = !self.prefs.game && self.in_tray;
                self.resident.defer();
            }
            52 => {
                self.prefs.eco = !self.prefs.eco;
                self.persist();
            }
            55 => {
                self.prefs.night = !self.prefs.night;
                theme::set(self.prefs.night);
                self.badge.hide();
                self.hide();
                self.persist();
            }
            54 => {
                if !self.in_tray {
                    self.reconnect_tray()
                }
                if self.in_tray {
                    self.resident.put_away();
                    self.suspend();
                } else {
                    self.tip(tr(
                        "托盘暂不可用，已保留桌宠",
                        "Tray unavailable. I'll stay here.",
                    ));
                }
            }
            70..=72 => {
                let lang = [Language::System, Language::Zh, Language::En][(id - 70) as usize];
                if self.prefs.language != lang {
                    self.prefs.language = lang;
                    lang.apply();
                    self.badge.hide();
                    self.popup.refresh_content(self.bridge.snapshot());
                    unsafe {
                        SetWindowTextW(
                            self.hwnd,
                            w(tr("小珑 · GPT 龙娘", "XiaoLong · Desktop pet")).as_ptr(),
                        );
                    }
                    self.persist();
                }
            }
            60..=63 => {
                self.prefs.opacity = desktop::OPACITY[(id - 60) as usize];
                self.persist();
            }
            99 => unsafe { PostQuitMessage(0) },
            _ => (),
        }
    }
    fn suspend(&mut self) {
        unsafe {
            if IsWindowVisible(self.hwnd) != 0 {
                self.hide();
                self.popup.hide();
                self.badge.hide();
                self.anim = None;
                self.demo = None;
                ShowWindow(self.hwnd, SW_HIDE);
            }
            SetTimer(self.hwnd, 1, 750, None);
        }
    }
    fn reveal(&mut self) {
        self.resident.restore();
        self.move_to(self.pos.x, self.pos.y);
        self.idle_since = Instant::now();
        desktop::set_topmost(self.hwnd, self.prefs.topmost);
        unsafe {
            ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            SetTimer(self.hwnd, 1, 40, None);
        }
    }
    fn reconnect_tray(&mut self) {
        self.in_tray =
            tray(self.hwnd, self.icon, NIM_ADD) || tray(self.hwnd, self.icon, NIM_MODIFY);
        self.resident.reset_hint();
        if !self.in_tray {
            self.prefs.locked = false;
            self.prefs.game = false;
            self.resident.defer();
            self.sync_pass();
            if self.resident.hidden() {
                self.reveal()
            }
        }
    }
    fn settings(&mut self, from_tray: bool) {
        self.hide();
        self.badge.hide();
        self.popup.open(
            &self.prefs,
            self.rect(),
            self.dpi,
            self.bridge.snapshot(),
            from_tray,
        );
    }
    fn sync_pass(&mut self) {
        let pass = self.prefs.locked || self.resident.quiet();
        toggle_pass(self.hwnd, pass);
        self.badge.set_passthrough(pass);
        self.panel.set_passthrough(pass);
    }
    fn pump(&mut self, mut companion: launch::Companion) -> Result<(), String> {
        unsafe {
            self.in_tray = tray(self.hwnd, self.icon, NIM_ADD);
            self.prefs.locked &= self.in_tray;
            self.sync_pass();
            desktop::set_topmost(self.hwnd, self.prefs.topmost);
            self.draw(Pose::Idle, 0);
            if !self.surface.display(self.hwnd, self.pos) {
                return Err(tr(
                    "无法显示透明窗口。",
                    "Cannot display the transparent window.",
                )
                .into());
            }
            ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            if self.demo.is_none() {
                self.tip(if self.prefs.private {
                    tr(
                        "隐私模式已开启 · 右击设置",
                        "Privacy is on · Right-click for settings",
                    )
                } else {
                    tr(
                        "左击状态栏看用量 · 右击设置",
                        "Click the badge for usage · Right-click for settings",
                    )
                })
            }
            SetTimer(self.hwnd, 1, 40, None);
            let mut msg = MSG::default();
            let mut click = CardClick::default();
            let mut down = panel::Button::Blank;
            let mut animating = false;
            loop {
                let moving = self.panel.moving() || self.popup.moving();
                if moving != animating {
                    if moving {
                        SetTimer(self.hwnd, 2, 16, None);
                    } else {
                        KillTimer(self.hwnd, 2);
                    }
                    animating = moving;
                }
                if GetMessageW(&mut msg, null_mut(), 0, 0) <= 0 {
                    break;
                }
                let m = msg.message;
                if msg.hwnd == self.hwnd && m == WM_TIMER && msg.wParam == 2 {
                    if self.panel.moving() {
                        self.panel.tick()
                    }
                    if self.popup.moving() {
                        self.popup.tick()
                    }
                    continue;
                }
                let target =
                    self.badge.is_card_target(msg.hwnd) || self.panel.is_card_target(msg.hwnd);
                if let Some(action) = click.event(msg.hwnd, m, target) {
                    match action {
                        CardAction::Wait => {
                            if m == WM_LBUTTONDOWN {
                                down = if self.panel.is_card_target(msg.hwnd) {
                                    self.panel.button(msg.lParam)
                                } else {
                                    panel::Button::Toggle
                                };
                            }
                        }
                        CardAction::Usage => {
                            let up = if self.panel.is_card_target(msg.hwnd) {
                                self.panel.button(msg.lParam)
                            } else {
                                panel::Button::Toggle
                            };
                            if down == up {
                                match up {
                                    panel::Button::Toggle | panel::Button::Close => self.command(1),
                                    panel::Button::Pin => {
                                        self.panel.pinned = !self.panel.pinned;
                                        self.card = Some(Instant::now() + Duration::from_secs(12));
                                        self.quota();
                                    }
                                    panel::Button::Refresh => self.command(2),
                                    panel::Button::Blank => (),
                                }
                            }
                        }
                        CardAction::Settings => self.settings(false),
                    }
                    continue;
                }
                if msg.hwnd == self.popup.hwnd
                    && matches!(
                        m,
                        WM_MOUSEMOVE
                            | WM_LBUTTONDOWN
                            | WM_LBUTTONUP
                            | WM_RBUTTONUP
                            | WM_KEYDOWN
                            | menu::CLOSE
                    )
                {
                    if let Some(action) = self.popup.event(&msg, &self.prefs) {
                        self.command(action);
                        self.popup.redraw(&self.prefs);
                    }
                    continue;
                }
                if msg.hwnd == self.hwnd {
                    match m {
                        WM_TIMER => {
                            if companion.should_exit(self.prefs.quit_with_codex) {
                                break;
                            }
                            self.frame();
                            continue;
                        }
                        TRAY | TRAY_ACTION if msg.lParam as u32 == WM_LBUTTONUP => {
                            self.popup.hide();
                            if self.resident.hidden() {
                                self.reveal();
                            } else if self.resident.quiet() {
                                self.prefs.game = false;
                                self.resident.defer();
                            } else {
                                self.command(1);
                            }
                            continue;
                        }
                        WM_RBUTTONUP | TRAY | TRAY_ACTION => {
                            if m == WM_RBUTTONUP || msg.lParam as u32 == WM_RBUTTONUP {
                                if self.resident.hidden() {
                                    self.reveal();
                                }
                                self.settings(m != WM_RBUTTONUP);
                            }
                            continue;
                        }
                        WM_LBUTTONUP | WM_LBUTTONDOWN | WM_MOUSEMOVE => {
                            self.drag_event(m);
                            continue;
                        }
                        PLACE => {
                            let dpi = GetDpiForWindow(self.hwnd).max(96);
                            if dpi != self.dpi {
                                self.dpi = dpi;
                                self.reload()
                            }
                            self.move_to(self.pos.x, self.pos.y);
                            continue;
                        }
                        RESTART => {
                            self.reconnect_tray();
                            continue;
                        }
                        REVEAL => {
                            self.reveal();
                            continue;
                        }
                        SHOW_DEMO => {
                            self.reveal();
                            self.command(3);
                            continue;
                        }
                        _ if m == WM_APP + 15 => break,
                        _ if m == WM_APP + 16 => {
                            if GetCapture() != self.hwnd {
                                self.drag = None;
                            }
                            continue;
                        }
                        _ => (),
                    }
                }
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        Ok(())
    }
}

fn show(root: PathBuf, demo: bool, linked: bool) -> Result<(), String> {
    unsafe {
        let mut prefs = load_prefs(&root)?;
        prefs.language.apply();
        theme::set(prefs.night);
        let home = screen(POINT::default());
        let provisional = physical(prefs.scale, GetDpiForSystem()) as i32;
        let (x, y) = prefs.pos.unwrap_or((
            home.right - provisional - 28,
            home.bottom - provisional - 14,
        ));
        let hwnd = create_window(restrict(x, y, provisional, prefs.edge))?;
        let dpi = GetDpiForWindow(hwnd).max(96);
        let n = physical(prefs.scale, dpi);
        let pos = restrict(x, y, n as i32, prefs.edge);
        let art = art_for(n, prefs.skin, &root).unwrap_or_else(|| {
            prefs.skin = 0;
            Art::new(n)
        });
        let surface = Surface::new(n)?;
        let bridge = Bridge::start(root.clone(), prefs.local);
        bridge.set_titles(prefs.titles_enabled(), prefs.sidebar);
        let hicon = icon();
        let now = Instant::now();
        let result = {
            let mut state = Scene {
                hwnd,
                dir: root,
                prefs,
                surface,
                art,
                icon: hicon,
                bridge,
                recent: None,
                dpi,
                pos,
                panel: Panel::new(hwnd),
                badge: Panel::new(hwnd),
                placed: pos,
                idle_since: now,
                clock: now,
                gaze: [0.; 2],
                greeting: motion::Greeting::default(),
                tail_hover: motion::TailHover::default(),
                touches: 0,
                petted: now,
                popup: Popup::new(hwnd),
                mood: Mood::Idle,
                demo: demo.then_some(now),
                last_demo: None,
                last_draw: now,
                last_card: now,
                last_pose: Pose::Idle,
                actor: art::Animator::default(),
                card: None,
                bubble: None,
                drag: None,
                swing: motion::Swing::default(),
                anim: None,
                in_tray: false,
                resident: desktop::Resident::default(),
                alpha: 255,
                refresh_until: None,
                change: now,
                next_skin: now,
                skin_age: 0,
                pending: None,
            };
            state.pump(launch::Companion::new(linked))
        };
        KillTimer(hwnd, 1);
        tray(hwnd, hicon, NIM_DELETE);
        DestroyIcon(hicon);
        DestroyWindow(hwnd);
        result
    }
}

fn card_hit(note: &mut Panel, owner: HWND) -> bool {
    unsafe {
        let h = note.handle();
        let mut r = RECT::default();
        if !note.is_card_target(h)
            || GetWindow(h, GW_OWNER) != owner
            || GetWindowRect(h, &mut r) == 0
        {
            return false;
        }
        let points = [1, 3].map(|i| POINT {
            x: r.left + i * (r.right - r.left) / 4,
            y: (r.top + r.bottom) / 2,
        });
        let hit = points.iter().all(|p| WindowFromPoint(*p) == h);
        note.set_passthrough(true);
        let pass = points.iter().all(|p| WindowFromPoint(*p) != h);
        note.set_passthrough(false);
        hit && pass && points.iter().all(|p| WindowFromPoint(*p) == h)
    }
}
fn check_render(root: PathBuf) -> Result<(), String> {
    let s = root.to_string_lossy();
    if !local_dir(&root)
        || !s.starts_with("E:\\")
        || !root.components().any(|c| c.as_os_str() == "_drafts")
        || root.exists()
    {
        return Err("测试只能使用 E 盘 _drafts 下的新目录".into());
    }
    fs::create_dir(&root).map_err(|e| e.to_string())?;
    bridge::self_test(root.clone())?;
    let source = Art::new(208);
    let surf = Surface::new(208)?;
    let pt = POINT { x: 40, y: 48 };
    let hwnd = create_window(pt)?;
    let rect = RECT {
        left: pt.x,
        top: pt.y,
        right: pt.x + 208,
        bottom: pt.y + 208,
    };
    let mut frames = 0;
    let mut actor = art::Animator::default();
    for i in (0..art::DEMO.iter().map(|(_, ms)| *ms).sum::<u64>()).step_by(40) {
        if let Some((pose, t)) = art::demo(i) {
            let now = i as f32 * 0.001;
            let image = actor.draw(&source, pose, t, now, motion::resting_look(now), 0.);
            if image.pixel(0, 0).unwrap().alpha() != 0
                || image.pixel(104, 104).unwrap().alpha() < 100
            {
                return Err("动作主体或边缘异常".into());
            }
            surf.upload(image);
            if !surf.display(hwnd, pt) {
                return Err("UpdateLayeredWindow 失败".into());
            }
            frames += 1;
        }
    }
    unsafe {
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        let mut note = Panel::new(hwnd);
        note.show(
            rect,
            96,
            tr("小珑 · 额度与用量", "XiaoLong · Usage"),
            &[
                "本地估算 · 测试".into(),
                "暂无用量数据".into(),
                "等待 Codex 事件".into(),
            ],
        );
        let hit = WindowFromPoint(POINT {
            x: pt.x + 104,
            y: pt.y + 104,
        }) == hwnd;
        let outside = WindowFromPoint(POINT {
            x: pt.x + 2,
            y: pt.y + 2,
        }) != hwnd;
        toggle_pass(hwnd, true);
        let pass = WindowFromPoint(POINT {
            x: pt.x + 104,
            y: pt.y + 104,
        }) != hwnd;
        let weekly = [
            "Codex 快照 · 刚刚".to_string(),
            "7 天 余 47% · 74:30:00".into(),
        ];
        note.badge(rect, 96, Some("任务进行中"), &weekly);
        toggle_pass(hwnd, false);
        let stacking = desktop::check_stacking(
            hwnd,
            note.handle(),
            POINT {
                x: pt.x + 104,
                y: pt.y + 104,
            },
        );
        let badge_hit = card_hit(&mut note, hwnd);
        note.badge_tasks(&[bridge::TaskRow {
            name: "面板排版".into(),
            state: "已完成",
            elapsed_secs: Some(95),
            tokens: Some(82),
        }]);
        note.badge(rect, 96, Some("任务已完成"), &weekly);
        note.dim_badge(143);
        let game_hit = card_hit(&mut note, hwnd);
        note.dim_badge(255);
        let game_restored = card_hit(&mut note, hwnd);
        note.tasks(&[]);
        note.detail(rect, 96, "任务进行中", &weekly, [Some(111); 9], false);
        let detail_hit = card_hit(&mut note, hwnd);
        note.tasks(&[
            bridge::TaskRow {
                name: "动作与菜单".into(),
                state: "等确认",
                elapsed_secs: Some(110),
                tokens: Some(101),
            },
            bridge::TaskRow {
                name: "兼容性检查".into(),
                state: "进行中",
                elapsed_secs: None,
                tokens: None,
            },
        ]);
        note.badge(rect, 144, Some("等待确认"), &weekly);
        let multi_hit = card_hit(&mut note, hwnd);
        note.detail(rect, 144, "小珑 · 2 个活跃任务", &weekly, [None; 9], false);
        let roster_hit = card_hit(&mut note, hwnd);
        drop(note);
        DestroyWindow(hwnd);
        let v = serde_json::json!({
            "hook_process": true, "stacking": stacking, "frames": frames,
            "hit": hit, "clear": outside, "pass": pass,
            "game_hit_and_lock": game_hit, "game_restore": game_restored,
            "badge_hit_and_lock": badge_hit, "detail_hit_and_lock": detail_hit,
            "multi_hit_and_lock": multi_hit, "roster_hit_and_lock": roster_hit
        });
        let mut out = fs::File::create_new(root.join("checks.json")).map_err(|e| e.to_string())?;
        out.write_all(v.to_string().as_bytes())
            .map_err(|e| e.to_string())?;
        if !hit
            || !outside
            || !stacking
            || !pass
            || !game_hit
            || !game_restored
            || !badge_hit
            || !detail_hit
            || !multi_hit
            || !roster_hit
        {
            return Err("窗口命中测试未通过".into());
        }
    }
    Ok(())
}
fn start() -> Result<(), String> {
    let mut args = env::args_os().skip(1);
    let arg = args.next().unwrap_or_default();
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let mut linked = arg == "--followed";
    match arg.to_str().unwrap_or_default() {
        "--watch" => return launch::watch(),
        "--stop-watch" => {
            launch::stop_watch();
            return Ok(());
        }
        "--self-test" => {
            let root = PathBuf::from(args.next().unwrap_or_default());
            if check_render(root).is_err() {
                std::process::exit(1)
            }
            return Ok(());
        }
        "--together" => match launch::activate_codex() {
            Ok(()) => linked = true,
            Err(e) => report(e),
        },
        "" | "--followed" | "--demo" => {}
        _ => return Err(tr("未知启动参数", "Unknown startup option.").into()),
    }
    let demo = arg == "--demo";
    unsafe {
        let guard = CreateMutexW(null(), 0, w(r"Local\Xiaolong.Desktop.2026.V1").as_ptr());
        if guard.is_null() {
            return Err(tr(
                "桌宠单实例检查失败。",
                "Could not check for another instance.",
            )
            .into());
        }
        if GetLastError() == ERROR_ALREADY_EXISTS {
            if arg != "--followed" {
                let window = FindWindowW(w(CLASS).as_ptr(), null());
                if !window.is_null() {
                    PostMessageW(window, if demo { SHOW_DEMO } else { REVEAL }, 0, 0);
                }
            }
            CloseHandle(guard);
            return Ok(());
        }
        let result = show(dir()?, demo, linked);
        CloseHandle(guard);
        result
    }
}
pub fn run() {
    Language::System.apply();
    if let Err(e) = start() {
        report(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_anchors() {
        assert!(!local_dir(Path::new(r"E:\_drafts\..\fake")));
        assert!(!local_dir(Path::new(r"E:\.codex\_drafts\other")));
        assert!(!local_dir(Path::new(r"\\host\share\_drafts")));
    }
    #[test]
    fn head_and_detail_clicks_are_distinct_from_drag_and_press_outside() {
        let mut click = CardClick::default();
        let head = std::ptr::dangling_mut();
        let detail = null_mut();
        for target in [head, detail] {
            for _ in 0..20 {
                assert_eq!(
                    click.event(target, WM_LBUTTONDOWN, true),
                    Some(CardAction::Wait)
                );
                assert_eq!(click.event(target, WM_MOUSEMOVE, true), None);
                assert_eq!(
                    click.event(target, WM_LBUTTONUP, true),
                    Some(CardAction::Usage)
                );
                assert_eq!(
                    click.event(target, WM_RBUTTONDOWN, true),
                    Some(CardAction::Wait)
                );
                assert_eq!(
                    click.event(target, WM_RBUTTONUP, true),
                    Some(CardAction::Settings)
                );
            }
        }
        click.event(head, WM_LBUTTONDOWN, true);
        assert_eq!(
            click.event(detail, WM_LBUTTONUP, true),
            Some(CardAction::Wait)
        );
        click.event(head, WM_LBUTTONDOWN, false);
        assert_eq!(
            click.event(head, WM_LBUTTONUP, true),
            Some(CardAction::Wait)
        );
        click.event(head, WM_RBUTTONDOWN, true);
        assert_eq!(
            click.event(head, WM_LBUTTONUP, true),
            Some(CardAction::Wait)
        );
        assert_eq!(click.event(head, WM_RBUTTONUP, false), None);
    }
    #[test]
    fn previous_settings() {
        let prefs: Prefs =
            serde_json::from_str(r#"{"scale":168,"local":false,"pos":[-200,150]}"#).unwrap();
        assert!(prefs.roam && prefs.show_quota && prefs.show_task);
        assert!(!prefs.local && !prefs.private && prefs.quit_with_codex);
        assert!(prefs.titles_enabled() && prefs.sidebar);
        let off = Prefs {
            sidebar: false,
            ..Prefs::default()
        };
        assert!(
            !serde_json::from_slice::<Prefs>(&serde_json::to_vec(&off).unwrap())
                .unwrap()
                .sidebar
        );
        let private = Prefs {
            quit_with_codex: false,
            private: true,
            ..Prefs::default()
        };
        assert!(!private.titles_enabled());
        let saved: Prefs = serde_json::from_slice(&serde_json::to_vec(&private).unwrap()).unwrap();
        assert!(saved.private && saved.show_names && saved.show_quota && !saved.quit_with_codex);
        assert_eq!(prefs.language, Language::System);
        for lang in [Language::En, Language::Zh, Language::System] {
            let p = Prefs {
                language: lang,
                ..prefs
            };
            let data = serde_json::to_vec(&p).unwrap();
            let saved: Prefs = serde_json::from_slice(&data).unwrap();
            assert_eq!(
                (saved.language, saved.pos, saved.local),
                (lang, Some((-200, 150)), false)
            );
        }
    }
    #[test]
    fn flight_stays_on_screen_and_returns_after_interrupt() {
        let work = RECT {
            left: -1920,
            top: 20,
            right: 0,
            bottom: 1000,
        };
        for anchor in [POINT { x: -1910, y: 20 }, POINT { x: -280, y: 726 }] {
            let mut point = anchor;
            for t in (0..1800).step_by(40) {
                point = glide(anchor, point, work, 250, art::travel(Pose::Fly, t));
                assert!(
                    point.x >= work.left
                        && point.x + 250 <= work.right
                        && point.y >= work.top
                        && point.y + 250 <= work.bottom
                );
            }
            assert!((point.x - anchor.x).abs() > 150);
            for _ in 0..16 {
                point = glide(anchor, point, work, 250, (0., 0.));
            }
            assert_eq!((anchor.x, anchor.y), (point.x, point.y));
        }
    }
    #[test]
    fn scale_limits() {
        assert_eq!(physical(208, 144), 312);
        assert_eq!(physical(316, 240), 520)
    }
    #[test]
    fn moods() {
        assert_eq!(state(Mood::Approval).0, Pose::Wait);
        assert_eq!(state(Mood::Working).0, Pose::Type)
    }
}
