use super::{motion, theme};
use crate::bridge::TaskRow;
use crate::{
    captions::{heading, status as status_text},
    language::{english, tr},
};
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::OnceLock;
use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, Path, PathBuilder, Pixmap, Point,
    SpreadMode, Stroke, Transform,
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT, SIZE},
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::*,
};

pub struct Panel {
    owner: HWND,
    hwnd: HWND,
    shown: Option<Visible>,
    passthrough: bool,
    badge_alpha: u8,
    pub pinned: bool,
    pub animate: bool,
    motion: motion::Motion,
    image: Option<Layer>,
    tasks: Vec<TaskRow>,
}

type Usage = [Option<u64>; 9];

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Show,
    Badge,
    Detail {
        usage: Usage,
        runtime: bool,
        pinned: bool,
    },
}

struct Visible {
    mode: Mode,
    dpi: u32,
    title: String,
    lines: Vec<String>,
    size: SIZE,
    position: POINT,
    work_width: i32,
}

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    match msg {
        WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

impl Panel {
    pub fn new(owner: HWND) -> Self {
        Self {
            owner,
            hwnd: null_mut(),
            shown: None,
            passthrough: false,
            badge_alpha: 255,
            pinned: false,
            animate: false,
            motion: motion::Motion::default(),
            image: None,
            tasks: Vec::new(),
        }
    }

    fn open(&mut self) -> bool {
        static REGISTERED: OnceLock<bool> = OnceLock::new();
        unsafe {
            if !self.hwnd.is_null()
                && IsWindow(self.hwnd) != 0
                && GetWindow(self.hwnd, GW_OWNER) == self.owner
            {
                return true;
            }
            self.shown = None;
            self.hwnd = null_mut();
            if IsWindow(self.owner) == 0 {
                return false;
            }
            let name = windows_sys::w!("XiaoLong.FloatingPanel");
            let instance = GetModuleHandleW(null());
            if !*REGISTERED.get_or_init(|| {
                RegisterClassW(&WNDCLASSW {
                    hInstance: instance,
                    lpszClassName: name,
                    lpfnWndProc: Some(panel_proc),
                    hCursor: LoadCursorW(null_mut(), IDC_HAND),
                    ..Default::default()
                }) != 0
            }) {
                return false;
            }
            self.hwnd = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
                name,
                null(),
                WS_POPUP,
                0,
                0,
                0,
                0,
                self.owner,
                null_mut(),
                instance,
                null(),
            );
            !self.hwnd.is_null()
        }
    }

    pub fn moving(&self) -> bool {
        self.motion.moving()
    }
    pub fn dismiss(&mut self) {
        if self.animate && self.image.is_some() && self.apply_input(Mode::Show) {
            self.pinned = false;
            self.motion.begin(motion::Effect::Close);
        } else {
            self.hide()
        }
    }
    pub fn tick(&mut self) {
        let Some(v) = &self.shown else {
            self.motion.reset();
            return;
        };
        let (pos, alpha) = self.motion.frame(v.position, v.dpi as f32 / 96.);
        if alpha == 0
            || self
                .image
                .as_ref()
                .is_none_or(|l| !l.present(self.hwnd, pos, alpha))
        {
            self.hide();
        }
    }
    pub fn hide(&mut self) {
        self.tasks.clear();
        self.motion.reset();
        self.image = None;
        self.pinned = false;
        self.shown = None;
        let hwnd = std::mem::replace(&mut self.hwnd, null_mut());
        unsafe {
            if !hwnd.is_null() && IsWindow(hwnd) != 0 && GetWindow(hwnd, GW_OWNER) == self.owner {
                DestroyWindow(hwnd);
            }
        }
    }

    pub(super) fn handle(&self) -> HWND {
        self.hwnd
    }
    pub fn is_card_target(&self, hwnd: HWND) -> bool {
        hwnd == self.hwnd
            && !hwnd.is_null()
            && !self.motion.closing()
            && !self.passthrough
            && self.shown.as_ref().is_some_and(|s| s.mode != Mode::Show)
    }

    pub fn hovered(&self, pt: POINT) -> bool {
        self.is_card_target(self.hwnd) && unsafe { WindowFromPoint(pt) == self.hwnd }
    }
    pub fn button(&self, lp: isize) -> Button {
        if let Some(v) = &self.shown {
            if matches!(v.mode, Mode::Detail { .. }) {
                let x = (lp as i16) as i32;
                let y = ((lp >> 16) as i16) as i32;
                return button_at(x, y, v.size.cy, v.dpi);
            }
        }
        Button::Toggle
    }
    pub fn dim_badge(&mut self, alpha: u8) {
        if self.badge_alpha == alpha {
            return;
        }
        self.badge_alpha = alpha;
        if let (Some(state), Some(image)) = (&self.shown, &self.image) {
            if state.mode == Mode::Badge && !image.present(self.hwnd, state.position, alpha) {
                self.hide();
            }
        }
    }

    pub fn set_passthrough(&mut self, on: bool) {
        if self.passthrough == on {
            return;
        }
        self.passthrough = on;
        if let Some(state) = &self.shown {
            if !self.apply_input(state.mode) {
                self.hide();
            }
        }
    }

    fn apply_input(&self, mode: Mode) -> bool {
        let pass = self.passthrough || mode == Mode::Show;
        unsafe {
            if GetWindow(self.hwnd, GW_OWNER) != self.owner {
                return false;
            }
            let style = GetWindowLongW(self.hwnd, GWL_EXSTYLE) as u32;
            if (style & WS_EX_TRANSPARENT != 0) == pass {
                return true;
            }
            let next = style ^ WS_EX_TRANSPARENT;
            SetWindowLongW(self.hwnd, GWL_EXSTYLE, next as i32) != 0
                && SetWindowPos(
                    self.hwnd,
                    null_mut(),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
                ) != 0
        }
    }

    // Time and token counters belong to the expanded card, not the badge.
    pub fn badge_tasks(&mut self, tasks: &[TaskRow]) {
        if self.tasks.len() != tasks.len()
            || self
                .tasks
                .iter()
                .zip(tasks)
                .any(|(a, b)| a.name != b.name || a.state != b.state)
        {
            self.tasks(tasks);
        }
    }

    pub fn tasks(&mut self, tasks: &[TaskRow]) {
        if self.tasks != tasks {
            self.tasks = tasks.to_vec();
            if let Some(state) = &mut self.shown {
                state.work_width = -1
            }
        }
    }
    pub fn show(&mut self, rect: RECT, dpi: u32, title: &str, lines: &[String]) {
        self.tasks(&[]);
        self.display(rect, dpi, title, lines, Mode::Show)
    }

    /// Week and turn observed locally, session, last request, input, cached, output, reasoning and last minute output.
    pub fn detail(
        &mut self,
        pet: RECT,
        dpi: u32,
        title: &str,
        lines: &[String],
        usage: [Option<u64>; 9],
        runtime: bool,
    ) {
        self.display(
            pet,
            dpi,
            title,
            lines,
            Mode::Detail {
                usage,
                runtime,
                pinned: self.pinned,
            },
        )
    }

    pub fn badge(&mut self, pet: RECT, dpi: u32, task: Option<&str>, lines: &[String]) {
        let task = task.unwrap_or("").trim();
        if task.is_empty() && lines.is_empty() {
            self.hide();
            return;
        }
        self.display(pet, dpi, task, lines, Mode::Badge)
    }

    fn display(&mut self, rect: RECT, dpi: u32, title: &str, lines: &[String], mode: Mode) {
        if self.motion.closing() {
            let tasks = std::mem::take(&mut self.tasks);
            self.hide();
            self.tasks = tasks;
        }
        if !self.open() {
            return;
        }
        let lines = &lines[..lines.len().min(4)];
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if unsafe { GetMonitorInfoW(MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST), &mut info) }
            == 0
        {
            self.hide();
            return;
        }
        let work = info.rcWork;
        let work_width = work.right - work.left;
        let dpi = match mode {
            Mode::Detail { .. } => fit_size(
                dpi,
                work,
                352,
                View::read(lines).detail_top() + USAGE_HEIGHT + roster_height(&self.tasks),
            ),
            _ => fit_dpi(dpi, work, !lines.is_empty() && mode == Mode::Show),
        };
        if let Some(state) = &mut self.shown {
            if state.mode == mode
                && state.dpi == dpi
                && state.title == title
                && (state.lines == lines
                    || (mode == Mode::Badge && same_badge(&state.lines, lines)))
                && state.work_width == work_width
            {
                let pos = locate(rect, work, state.size);
                if state.position.x != pos.x
                    || state.position.y != pos.y
                    || unsafe { IsWindowVisible(self.hwnd) } == 0
                {
                    unsafe {
                        if SetWindowPos(
                            self.hwnd,
                            null_mut(),
                            pos.x,
                            pos.y,
                            0,
                            0,
                            SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER | SWP_SHOWWINDOW,
                        ) == 0
                        {
                            self.hide();
                            return;
                        }
                    }
                    state.position = pos;
                }
                return;
            }
        }
        let image = match mode {
            Mode::Badge if !self.tasks.is_empty() => {
                render_roster(dpi, work_width, &self.tasks, lines)
            }
            Mode::Badge => render_badge(dpi, work_width, title, lines),
            Mode::Show => render(dpi, work_width, title, lines),
            Mode::Detail {
                usage,
                runtime,
                pinned,
            } => card_content(
                dpi,
                work_width,
                title,
                lines,
                Some(usage),
                (runtime, pinned),
                &self.tasks,
            ),
        };
        let Some(layer) = image else {
            self.hide();
            return;
        };
        if !self.apply_input(mode) {
            self.hide();
            return;
        }
        let size = layer.size;
        let position = locate(rect, work, size);
        let detail = matches!(mode, Mode::Detail { .. });
        if self.animate && detail && self.image.is_none() {
            self.motion.begin(motion::Effect::Open)
        }
        if !detail || !self.animate {
            self.motion.reset()
        }
        let (pos, a) = self.motion.frame(position, dpi as f32 / 96.);
        let a = if mode == Mode::Badge {
            self.badge_alpha
        } else {
            a
        };
        if !layer.present(self.hwnd, pos, a) {
            self.hide();
            return;
        }
        self.image = (mode != Mode::Show).then_some(layer);
        unsafe {
            if SetWindowPos(
                self.hwnd,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE | SWP_NOMOVE,
            ) == 0
            {
                self.hide();
                return;
            }
        }
        self.shown = Some(Visible {
            mode,
            dpi,
            title: title.into(),
            lines: lines.to_vec(),
            size,
            position,
            work_width,
        });
    }
}

// The compact view has no ticking countdown or snapshot timestamp.
fn same_badge(previous: &[String], next: &[String]) -> bool {
    previous.len() == next.len()
        && previous
            .iter()
            .zip(next)
            .all(|(a, b)| a.split('·').next() == b.split('·').next())
}

impl Drop for Panel {
    fn drop(&mut self) {
        self.hide()
    }
}

fn fit_dpi(dpi: u32, work: RECT, card: bool) -> u32 {
    let (width, height) = if card { (352, 258) } else { (132, 68) };
    fit_size(dpi, work, width, height)
}

fn fit_size(dpi: u32, work: RECT, width: i32, height: i32) -> u32 {
    let requested = if dpi == 0 { 96 } else { dpi.clamp(72, 480) };
    let max_x = (work.right - work.left) * 96 / width;
    let max_y = (work.bottom - work.top) * 96 / height;
    requested.min(max_x.min(max_y).max(1) as u32)
}

fn locate(pet: RECT, work: RECT, size: SIZE) -> POINT {
    let cx = pet.left + (pet.right - pet.left - size.cx) / 2;
    let cy = pet.top + (pet.bottom - pet.top - size.cy) / 2;
    let (x, y) = if pet.top - size.cy >= work.top {
        (cx, pet.top - size.cy)
    } else if pet.bottom + size.cy <= work.bottom {
        (cx, pet.bottom)
    } else if pet.right + size.cx <= work.right || work.right - pet.right > pet.left - work.left {
        (pet.right, cy)
    } else {
        (pet.left - size.cx, cy)
    };
    POINT {
        x: x.clamp(work.left, (work.right - size.cx).max(work.left)),
        y: y.clamp(work.top, (work.bottom - size.cy).max(work.top)),
    }
}

struct Layer {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    data: *mut u8,
    size: SIZE,
}
impl Layer {
    fn present(&self, hwnd: HWND, pos: POINT, a: u8) -> bool {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: a,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        unsafe {
            UpdateLayeredWindow(
                hwnd,
                null_mut(),
                &pos,
                &self.size,
                self.dc,
                &POINT::default(),
                0,
                &blend,
                ULW_ALPHA,
            ) != 0
        }
    }
    fn new(size: SIZE) -> Option<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: size.cx,
                biHeight: -size.cy,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let mut data = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut data, null_mut(), 0);
            if bitmap.is_null() || data.is_null() {
                if !bitmap.is_null() {
                    DeleteObject(bitmap);
                }
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap);
            if old.is_null() || old as isize == -1 {
                DeleteObject(bitmap);
                DeleteDC(dc);
                return None;
            }
            let mut layer = Self {
                dc,
                bitmap,
                old,
                data: data.cast(),
                size,
            };
            layer.bytes().fill(0);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0xffffff);
            Some(layer)
        }
    }
    fn bytes(&mut self) -> &mut [u8] {
        unsafe {
            std::slice::from_raw_parts_mut(self.data, (self.size.cx * self.size.cy * 4) as usize)
        }
    }
}
impl Drop for Layer {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

type Ink = [u8; 3];
const INK: Ink = [42, 35, 69];
const DETAIL: Ink = [85, 76, 111];
const LILAC: Ink = [100, 68, 161];
const ROSE: Ink = [163, 54, 101];

#[derive(Debug, PartialEq)]
struct Meter<'a> {
    window: &'a str,
    percent: u8,
    status: String,
}
impl Meter<'_> {
    fn label(&self) -> &str {
        match self.window {
            "7 天" | "7天" | "周" => tr("周额度", "Weekly"),
            "5 小时" | "5小时" => tr("5 小时", "5h"),
            other => other,
        }
    }
    fn accent(&self) -> Ink {
        if matches!(self.window, "7 天" | "7天" | "周") {
            ROSE
        } else {
            LILAC
        }
    }
}

fn reset(s: &str) -> Option<String> {
    let mut p = s.split(':');
    let h = p.next()?.parse::<u16>().ok()?;
    let m = p.next()?.parse::<u8>().ok()?;
    let sec = p.next()?.parse::<u8>().ok()?;
    if m > 59 || sec > 59 || p.next().is_some() {
        return None;
    }
    if english() {
        let days = if h < 24 {
            String::new()
        } else {
            format!("{}d ", h / 24)
        };
        return Some(format!("Resets in {days}{:02}:{m:02}:{sec:02}", h % 24));
    }
    let days = match h / 24 {
        0 => String::new(),
        7 => "1周 ".into(),
        days => format!("{days}天 "),
    };
    Some(format!("{days}{:02}:{m:02}:{sec:02} 后重置", h % 24))
}

fn meter(line: &str) -> Option<Meter<'_>> {
    let (label, tail) = line.split_once('余')?;
    let window = label.trim();
    if window.is_empty() {
        return None;
    }
    let (n, remaining) = tail.split_once('%')?;
    let percent = n.trim().parse::<u8>().ok().filter(|n| *n <= 100)?;
    let status = remaining
        .split_once('·')
        .and_then(|(_, time)| reset(time.trim()))
        .unwrap_or_else(|| tr("重置时间未知", "Reset time unknown").into());
    Some(Meter {
        window,
        percent,
        status,
    })
}

enum View<'a> {
    Tip,
    Limits(Vec<Meter<'a>>),
    Tokens(&'a str),
    Waiting(&'a str),
}
impl<'a> View<'a> {
    fn read(lines: &'a [String]) -> Self {
        let Some(first) = lines.first() else {
            return Self::Tip;
        };
        if first.starts_with("订阅额度") || first.starts_with("Codex 快照") {
            let meters = lines
                .iter()
                .skip(1)
                .filter_map(|s| meter(s))
                .take(2)
                .collect::<Vec<_>>();
            return if meters.is_empty() {
                Self::Waiting(tr("暂无用量记录", "No usage yet"))
            } else {
                Self::Limits(meters)
            };
        }
        let second = lines.get(1).map(String::as_str).unwrap_or("");
        if let Some(n) = second.strip_suffix(" Token") {
            if n.bytes().any(|x| x.is_ascii_digit())
                && n.bytes().all(|x| x.is_ascii_digit() || x == b',')
            {
                return Self::Tokens(second);
            }
        }
        Self::Waiting(if second.is_empty() {
            tr("等待用量记录", "Waiting for usage")
        } else {
            second
        })
    }
    fn height(&self) -> i32 {
        match self {
            Self::Tip => 68,
            Self::Limits(v) if v.len() == 1 => 192,
            Self::Limits(_) => 216,
            _ => 190,
        }
    }
    fn detail_top(&self) -> i32 {
        if matches!(self, Self::Limits(_)) {
            self.height() - 12
        } else {
            80
        }
    }
}

struct Label {
    value: Vec<u16>,
    font: HFONT,
    rect: RECT,
    color: Ink,
    right: bool,
}
impl Label {
    fn create(
        text: &str,
        scale: f32,
        metrics: [i32; 4],
        size: i32,
        bold: bool,
        color: Ink,
    ) -> Self {
        let [left, center, right, half] = metrics.map(|n| (n as f32 * scale).round() as i32);
        let font = unsafe {
            CreateFontW(
                -(size as f32 * scale).round() as i32,
                0,
                0,
                0,
                if bold { FW_SEMIBOLD } else { FW_NORMAL } as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                ANTIALIASED_QUALITY as u32,
                0,
                if english() {
                    windows_sys::w!("Segoe UI")
                } else {
                    windows_sys::w!("Microsoft YaHei UI")
                },
            )
        };
        Self {
            value: text.encode_utf16().take(256).collect(),
            font,
            rect: RECT {
                left,
                top: center - half,
                right,
                bottom: center + half,
            },
            color,
            right: false,
        }
    }
    fn align_right(mut self) -> Self {
        self.right = true;
        self
    }
    fn width(&self) -> i32 {
        let mut bounds = SIZE::default();
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return 0;
            }
            let old = SelectObject(dc, self.font);
            GetTextExtentPoint32W(
                dc,
                self.value.as_ptr(),
                self.value.len() as i32,
                &mut bounds,
            );
            SelectObject(dc, old);
            DeleteDC(dc);
        }
        bounds.cx
    }
    fn paint(&self, layer: &mut Layer) {
        let mut rect = self.rect;
        unsafe {
            let old = SelectObject(layer.dc, self.font);
            DrawTextW(
                layer.dc,
                self.value.as_ptr(),
                self.value.len() as i32,
                &mut rect,
                DT_SINGLELINE
                    | DT_VCENTER
                    | DT_END_ELLIPSIS
                    | DT_NOPREFIX
                    | if self.right { DT_RIGHT } else { DT_LEFT },
            );
            SelectObject(layer.dc, old);
        }
    }
}
impl Drop for Label {
    fn drop(&mut self) {
        unsafe {
            DeleteObject(self.font);
        }
    }
}

fn local_summary(lines: &[String]) -> Option<(&str, &str)> {
    let (source, count) = lines.last()?.split_once('·')?;
    let count = count.trim();
    let digits = count.strip_suffix(" Token")?;
    if source.trim().is_empty()
        || !digits.bytes().any(|c| c.is_ascii_digit())
        || !digits.bytes().all(|c| c.is_ascii_digit() || c == b',')
    {
        return None;
    }
    Some((source.trim(), count))
}

fn render(dpi: u32, work_width: i32, title: &str, lines: &[String]) -> Option<Layer> {
    render_card(dpi, work_width, title, lines, None, false, false)
}

const USAGE_HEIGHT: i32 = 347;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Button {
    Toggle,
    Pin,
    Refresh,
    Close,
    Blank,
}

fn button_at(x: i32, y: i32, height: i32, dpi: u32) -> Button {
    let s = dpi.max(1) as f32 / 96.;
    let from_bottom = (height - y) as f32 / s;
    if from_bottom > 60. {
        return Button::Toggle;
    }
    if !(16.0..=57.0).contains(&from_bottom) {
        return Button::Blank;
    }
    match (x as f32 / s).floor() as i32 {
        32..=147 => Button::Pin,
        151..=231 => Button::Refresh,
        235..=320 => Button::Close,
        _ => Button::Blank,
    }
}

fn render_card(
    dpi: u32,
    work_width: i32,
    title: &str,
    lines: &[String],
    usage: Option<Usage>,
    runtime: bool,
    pinned: bool,
) -> Option<Layer> {
    card_content(dpi, work_width, title, lines, usage, (runtime, pinned), &[])
}

fn card_content(
    dpi: u32,
    work_width: i32,
    title: &str,
    lines: &[String],
    usage: Option<Usage>,
    (runtime, pinned): (bool, bool),
    tasks: &[TaskRow],
) -> Option<Layer> {
    let offset = roster_height(tasks);
    let scale = dpi as f32 / 96.;
    let px = |x: i32| (x as f32 * scale).round() as i32;
    let samples = if dpi <= 144 {
        3
    } else if dpi <= 240 {
        2
    } else {
        1
    };
    let make = |text: &str, metrics: [i32; 4], size, bold, color| {
        Label::create(text, scale * samples as f32, metrics, size, bold, color)
    };
    let view = View::read(lines);
    let summary =
        local_summary(lines).filter(|_| usage.is_none() && matches!(view, View::Limits(_)));
    let extra = if summary.is_some() { 42 } else { 0 };
    let height = px(if usage.is_some() {
        view.detail_top() + USAGE_HEIGHT + offset
    } else {
        view.height() + extra
    });
    let mut labels = Vec::with_capacity(if usage.is_some() { 32 } else { 8 });
    let width = if matches!(view, View::Tip) && usage.is_none() {
        let mut tip = make(title, [55, 34, 484, 14], 16, true, INK);
        let w = ((tip.width() + samples - 1) / samples + px(88))
            .clamp(px(132), px(510))
            .min(work_width);
        tip.rect.right = (w - px(25)) * samples;
        labels.push(tip);
        w
    } else {
        labels.push(make(
            title,
            [70, 40, 286, 13],
            if english() { 16 } else { 17 },
            true,
            INK,
        ));
        let source = match usage {
            Some(totals) if !matches!(view, View::Limits(_)) => {
                if totals.iter().any(Option::is_some) {
                    tr(
                        "未获取额度 · 仅显示本地用量",
                        "Quota unavailable · local usage only",
                    )
                } else {
                    tr("暂无额度与用量记录", "No quota or usage yet")
                }
            }
            _ => lines.first().map(String::as_str).unwrap_or(""),
        };
        labels.push(make(&heading(source), [70, 62, 302, 10], 13, false, DETAIL));
        match &view {
            View::Limits(meters) if meters.len() == 1 => {
                let m = &meters[0];
                labels.push(make(m.label(), [35, 107, 171, 15], 18, true, INK));
                labels.push(
                    make(
                        &tr_format!("剩余 {}%", "{}% left", m.percent),
                        [171, 106, 317, 17],
                        23,
                        true,
                        m.accent(),
                    )
                    .align_right(),
                );
                labels.push(make(&m.status, [57, 157, 317, 12], 14, false, DETAIL));
            }
            View::Limits(meters) => {
                for (i, m) in meters.iter().enumerate() {
                    let y = 105 + i as i32 * 55;
                    labels.push(make(m.label(), [35, y, 96, 13], 15, true, INK));
                    labels.push(make(
                        &tr_format!("余 {}%", "{}% left", m.percent),
                        [98, y, 173, 13],
                        15,
                        true,
                        m.accent(),
                    ));
                    labels.push(
                        make(
                            &m.status,
                            [173, y, 317, 13],
                            if english() { 12 } else { 13 },
                            false,
                            DETAIL,
                        )
                        .align_right(),
                    );
                }
            }
            _ if usage.is_some() => {}
            View::Tokens(status) | View::Waiting(status) => {
                let known = matches!(view, View::Tokens(_));
                let size = match (known, status.chars().count()) {
                    (true, 0..=17) => 22,
                    (true, 18..=22) => 18,
                    (true, 23..=27) => 15,
                    (true, _) => 13,
                    (false, _) => 16,
                };
                labels.push(make(
                    status,
                    [81, 111, 310, 17],
                    size,
                    true,
                    if known { LILAC } else { INK },
                ));
                let hint = lines
                    .get(2)
                    .map(String::as_str)
                    .filter(|s| !s.is_empty())
                    .unwrap_or(tr(
                        "等待 Codex 更新本机记录",
                        "Waiting for local data from Codex",
                    ));
                labels.push(make(hint, [54, 154, 320, 12], 14, false, DETAIL));
            }
            View::Tip => unreachable!(),
        }
        if let Some((source, count)) = summary {
            let y = view.height() + 8;
            let (origin, end, fontsize) = if english() {
                ("Local estimate".to_owned(), 157, 12)
            } else {
                match count.len() {
                    0..=18 => (format!("本地估算 · {source}"), 179, 14),
                    19..=23 => (format!("本地估算 · {source}"), 179, 12),
                    _ => (tr("本地估算", "Local estimate").to_owned(), 122, 11),
                }
            };
            labels.push(make(&origin, [60, y, end, 12], 13, false, DETAIL));
            labels.push(make(count, [end, y, 317, 13], fontsize, true, LILAC).align_right());
        }
        px(352)
    };
    if width > work_width || width < px(105) {
        return None;
    }
    if let Some(usage) = usage {
        if !tasks.is_empty() {
            let top = view.detail_top();
            labels.push(make(
                tr("任务会话", "Sessions"),
                [37, top + 15, 150, 11],
                12,
                true,
                DETAIL,
            ));
            labels.push(make(
                tr("用时", "Elapsed"),
                [158, top + 15, 211, 11],
                11,
                false,
                DETAIL,
            ));
            labels.push(make(
                tr("状态", "Status"),
                [214, top + 15, 255, 11],
                12,
                false,
                DETAIL,
            ));
            labels.push(
                make(
                    tr("Token", "Tokens"),
                    [259, top + 15, 315, 11],
                    12,
                    false,
                    DETAIL,
                )
                .align_right(),
            );
            for (i, r) in tasks.iter().enumerate() {
                let y = top + 41 + i as i32 * 26;
                labels.push(make(&r.name, [40, y, 148, 11], 12, true, INK));
                let elapsed = r
                    .elapsed_secs
                    .map(elapsed_label)
                    .unwrap_or_else(|| "—".into());
                labels.push(make(&elapsed, [155, y, 207, 11], 11, false, DETAIL));
                labels.push(make(
                    status_text(r.state),
                    [208, y, 256, 11],
                    11,
                    false,
                    row_style(r.state).1,
                ));
                labels.push(
                    make(&number(r.tokens, 8), [256, y, 315, 11], 11, true, INK).align_right(),
                );
            }
        }
        usage_labels(
            &mut labels,
            scale * samples as f32,
            view.detail_top() + offset,
            usage,
            runtime,
            tasks
                .iter()
                .filter(|r| {
                    matches!(
                        r.state,
                        "进行中" | "运行中" | "思考中" | "等确认" | "跟踪中"
                    )
                })
                .nth(1)
                .is_some(),
        );
        let y = view.detail_top() + offset + 310;
        labels.push(make(
            if pinned {
                tr("取消固定", "Unpin")
            } else {
                tr("固定卡片", "Pin card")
            },
            [67, y, 144, 12],
            13,
            true,
            if pinned { [255, 255, 255] } else { LILAC },
        ));
        labels.push(make(
            tr("刷新", "Refresh"),
            [185, y, 235, 12],
            if english() { 12 } else { 13 },
            true,
            LILAC,
        ));
        labels.push(make(
            tr("收起", "Close"),
            [273, y, 315, 12],
            13,
            true,
            DETAIL,
        ));
    }
    let background = chrome(
        width as u32,
        height as u32,
        scale,
        &view,
        usage,
        pinned,
        tasks,
    )?;
    compose(background, labels, samples)
}

fn number(value: Option<u64>, capacity: usize) -> String {
    let Some(value) = value else {
        return "—".into();
    };
    let digits = value.to_string();
    let mut grouped = String::with_capacity(26);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',')
        }
        grouped.push(c);
    }
    if grouped.len() <= capacity {
        return grouped;
    }
    if english() {
        return compact_english(value);
    }
    let (divisor, unit) = match value {
        0..100_000_000 => (1e4, "万"),
        100_000_000..1_000_000_000_000 => (1e8, "亿"),
        1_000_000_000_000..10_000_000_000_000_000 => (1e12, "万亿"),
        _ => (1e16, "京"),
    };
    format!("≈{:.1}{unit}", value as f64 / divisor)
}

fn hit_ratio(input: Option<u64>, cached: Option<u64>) -> String {
    match (input, cached) {
        (Some(total), Some(hits)) if total > 0 && hits <= total => {
            let units = (hits as u128 * 10_000 + total as u128 / 2) / total as u128;
            format!("{}.{:02}%", units / 100, units % 100)
        }
        _ => "—".into(),
    }
}

fn token_rate(amount: Option<u64>) -> String {
    match amount {
        None => "—".into(),
        Some(1..=2) => tr("<0.1 Token/s", "<0.1 tokens/s").into(),
        Some(n) => tr_format!("{:.1} Token/s", "{:.1} tokens/s", n as f64 / 60.0),
    }
}

fn usage_labels(
    labels: &mut Vec<Label>,
    scale: f32,
    top: i32,
    usage: Usage,
    runtime: bool,
    multi: bool,
) {
    let make = |s: &str, left, y, right, size, bold, color| {
        Label::create(s, scale, [left, top + y, right, 12], size, bold, color)
    };
    let [week, turn, session, last, input, cached, output, reasoning, recent] = usage;
    let empty = usage.iter().all(Option::is_none);
    labels.push(make(
        tr("Token 用量", "Token usage"),
        58,
        20,
        202,
        16,
        true,
        INK,
    ));
    labels.push(
        make(
            tr("本地估算", "Local estimate"),
            230,
            20,
            317,
            12,
            false,
            DETAIL,
        )
        .align_right(),
    );
    for (x, label, value, ink) in [
        (35, tr("本周", "This week"), week, LILAC),
        (
            181,
            if multi {
                tr("活跃合计", "All active")
            } else {
                tr("当前任务", "This task")
            },
            turn,
            ROSE,
        ),
    ] {
        labels.push(make(label, x + 10, 56, x + 78, 13, true, ink));
        let hint = match (x, multi, value) {
            (181, true, None) => tr("记录不全", "Partial"),
            (_, _, None) => tr("暂无", "No data"),
            (35, _, _) => tr("部分记录", "Partial"),
            _ => tr("已观测", "Tracked"),
        };
        labels.push(make(hint, x + 73, 56, x + 125, 11, false, ink).align_right());
        let n = number(value, 15);
        let size = match n.chars().count() {
            0..=10 => 18,
            11..=12 => 16,
            _ => 13,
        };
        labels.push(make(&n, x + 10, 81, x + 131, size, true, INK));
    }
    let origin = if runtime {
        tr("本次运行累计", "This run")
    } else {
        tr("最近会话累计", "Latest session")
    };
    for (label, y, value) in [
        (origin, 119, session),
        (tr("最近一次请求", "Last request"), 153, last),
    ] {
        let n = number(value, 26);
        let size = match n.len() {
            0..=16 => 16,
            17..=22 => 13,
            _ => 11,
        };
        labels.push(make(label, 35, y, 142, 14, true, INK));
        labels.push(make(&n, 142, y, 317, size, true, INK).align_right());
    }
    for (x, label, total, part, sub, ink) in [
        (
            35,
            tr("输入", "Input"),
            input,
            tr("缓存命中率", "Cache hit"),
            hit_ratio(input, cached),
            LILAC,
        ),
        (
            181,
            tr("输出", "Output"),
            output,
            tr("推理", "Reasoning"),
            number(reasoning, 10),
            ROSE,
        ),
    ] {
        labels.push(make(
            label,
            x + 12,
            193,
            x + if english() { 62 } else { 48 },
            if english() { 13 } else { 14 },
            true,
            ink,
        ));
        labels.push(
            make(
                &number(total, 10),
                x + if english() { 62 } else { 48 },
                193,
                x + 136,
                if english() { 12 } else { 14 },
                true,
                ink,
            )
            .align_right(),
        );
        labels.push(make(
            part,
            x + 12,
            217,
            x + 75,
            if english() { 11 } else { 12 },
            false,
            DETAIL,
        ));
        labels.push(make(&sub, x + 75, 217, x + 136, 12, false, DETAIL).align_right());
    }
    labels.push(make(
        tr("近 60 秒平均输出", "Avg. output · 60s"),
        58,
        246,
        197,
        13,
        true,
        INK,
    ));
    labels.push(make(&token_rate(recent), 196, 246, 317, 14, true, LILAC).align_right());
    let hint = if empty {
        tr(
            "完成一次 Codex 请求后，再来查看用量",
            "Usage appears after a Codex request",
        )
    } else {
        tr(
            "仅统计主任务输出，含推理与等待时间",
            "Main tasks only. Includes reasoning and waits.",
        )
    };
    labels.push(make(hint, 54, 275, 321, 12, false, DETAIL));
}

fn compose(background: Pixmap, labels: Vec<Label>, samples: i32) -> Option<Layer> {
    let (width, height) = (background.width() as i32, background.height() as i32);
    let mut layer = Layer::new(SIZE {
        cx: width,
        cy: height,
    })?;
    let mut mask = Layer::new(SIZE {
        cx: width * samples,
        cy: height * samples,
    })?;
    for label in &labels {
        label.paint(&mut mask)
    }
    // Supersampling a grayscale GDI mask avoids ClearType color fringes in a layered window.
    unsafe {
        GdiFlush();
    }
    let stride = (width * samples * 4) as usize;
    let mask = mask.bytes();
    let n = samples as usize;
    let dst = layer.bytes();
    for (d, s) in dst
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(background.data().as_chunks::<4>().0)
    {
        *d = [s[2], s[1], s[0], s[3]];
    }
    for label in labels {
        let r = label.rect;
        let [red, green, blue] = theme::ink(label.color);
        for y in (r.top / samples).max(0)..((r.bottom + samples - 1) / samples).min(height) {
            for x in (r.left / samples).max(0)..((r.right + samples - 1) / samples).min(width) {
                let mut sum = 0;
                for row in 0..n {
                    let start = (y as usize * n + row) * stride + x as usize * n * 4 + 1;
                    for col in 0..n {
                        sum += mask[start + col * 4] as u32;
                    }
                }
                if sum == 0 {
                    continue;
                }
                let alpha = sum / (n * n) as u32;
                let i = ((y * width + x) * 4) as usize;
                for (out, fg) in dst[i..i + 4].iter_mut().zip([blue, green, red, 255]) {
                    *out = ((fg as u32 * alpha + *out as u32 * (255 - alpha) + 127) / 255) as u8;
                }
            }
        }
    }
    Some(layer)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mark {
    Done,
    Busy,
    Review,
    Issue,
    Rest,
    Local,
    Missing,
    Quota { value: u8, weekly: bool },
}

impl Mark {
    fn task(task: &str) -> Self {
        if matches!(task, "已完成" | "任务已完成" | "完成") {
            Self::Done
        } else if matches!(task, "状态待确认" | "待核实") {
            Self::Missing
        } else if task.contains("确认") || task.contains("审批") || task.contains("授权") {
            Self::Review
        } else if ["异常", "失败", "出错", "中断", "取消"]
            .iter()
            .any(|word| task.contains(word))
        {
            Self::Issue
        } else if [
            "暂无",
            "休息",
            "空闲",
            "待机",
            "未知",
            "未连接",
            "不可用",
            "已结束",
            "已回复",
        ]
        .iter()
        .any(|word| task.contains(word))
        {
            Self::Rest
        } else {
            Self::Busy
        }
    }
    fn ink(self) -> Ink {
        match self {
            Self::Done => [18, 102, 82],
            Self::Review => [143, 78, 13],
            Self::Issue | Self::Quota { weekly: true, .. } => ROSE,
            Self::Local | Self::Quota { weekly: false, .. } => LILAC,
            Self::Missing | Self::Rest => DETAIL,
            Self::Busy => INK,
        }
    }
}

fn compact_english(value: u64) -> String {
    let mut n = value as f64;
    for suffix in ["", "K", "M", "B", "T", "Q", "Qi"] {
        if n < 999.95 {
            return if suffix.is_empty() {
                value.to_string()
            } else {
                format!("{n:.1}{suffix}")
            };
        }
        n /= 1000.;
    }
    value.to_string()
}

fn token_caption(text: &str) -> String {
    let compact = text.trim_end_matches(" Token").replace(',', "");
    let Ok(value) = compact.parse::<u64>() else {
        return tr("本地估算", "Local estimate").into();
    };
    if english() {
        return format!("Est. {} tokens", compact_english(value));
    }
    let amount = match value {
        0..=9999 => value.to_string(),
        10000..=99999999 => format!("{:.1}万", value as f64 / 10000.),
        _ => format!("{:.1}亿", value as f64 / 100000000.),
    };
    format!("本地估算 {amount} Token")
}

fn badge_parts(task: &str, lines: &[String]) -> Vec<(Mark, String)> {
    let mut items = Vec::with_capacity(3);
    if !task.is_empty() {
        items.push((Mark::task(task), status_text(task).to_owned()));
    }
    match View::read(lines) {
        View::Tip => (),
        View::Limits(windows) => {
            for m in windows {
                let mark = Mark::Quota {
                    value: m.percent,
                    weekly: m.accent() == ROSE,
                };
                items.push((
                    mark,
                    format!(
                        "{} {}%",
                        if english() && m.accent() == ROSE {
                            "Week".to_owned()
                        } else {
                            m.label().trim_end_matches("额度").replace(' ', "")
                        },
                        m.percent
                    ),
                ));
            }
        }
        View::Tokens(text) => items.push((Mark::Local, token_caption(text))),
        View::Waiting(_) => items.push((Mark::Missing, tr("暂无用量", "No usage").into())),
    }
    items
}

pub(super) fn elapsed_label(seconds: u64) -> String {
    let clock = format!("{:02}:{:02}", (seconds / 60) % 60, seconds % 60);
    if seconds >= 3600 {
        format!("{}:{clock}", seconds / 3600)
    } else {
        clock
    }
}

fn roster_height(tasks: &[TaskRow]) -> i32 {
    if tasks.is_empty() {
        0
    } else {
        35 + 26 * tasks.len() as i32
    }
}
fn row_style(state: &str) -> (u32, Ink) {
    match Mark::task(state) {
        Mark::Review => (0xffead1, Mark::Review.ink()),
        Mark::Done => (0xd9f7ee, Mark::Done.ink()),
        Mark::Rest | Mark::Missing => (0xeeeaf5, DETAIL),
        Mark::Issue => (0xffe4ea, ROSE),
        _ if state == "思考中" => (0xfbe5ef, ROSE),
        _ => (0xeee8ff, LILAC),
    }
}
fn render_roster(dpi: u32, work_width: i32, tasks: &[TaskRow], lines: &[String]) -> Option<Layer> {
    if let [row] = tasks {
        let mut parts = badge_parts(row.state, lines);
        parts[0].1.push_str(" · ");
        parts[0].1.push_str(&row.name);
        return pill(dpi, work_width, &parts);
    }
    let limits = badge_parts("", lines);
    let width = 244;
    let rows = tasks.len() as i32;
    let height = 24 + rows * 28 + if limits.is_empty() { 0 } else { 30 };
    let scale = (dpi as f32 / 96.).min(work_width as f32 / width as f32);
    let samples = if dpi <= 144 { 3 } else { 2 };
    let mut labels = Vec::new();
    let mut canvas = Canvas {
        pix: Pixmap::new(
            (width as f32 * scale).floor() as u32,
            (height as f32 * scale).ceil() as u32,
        )?,
        transform: Transform::from_scale(scale, scale),
    };
    let w = width as f32;
    let h = height as f32;
    let label =
        |s: &str, box_, sz, bold, c| Label::create(s, scale * samples as f32, box_, sz, bold, c);
    for i in 0..5 {
        let d = 2. + i as f32;
        canvas.fill(
            &rounded(d, d + 2., w - 2. * d, h - 2. * d, 18. - d)?,
            &solid(0x432767, 6 + i * 4),
        );
    }
    let body = rounded(7., 7., w - 14., h - 14., 14.)?;
    canvas.fill(
        &body,
        &gradient(
            [7., 7.],
            [w - 10., h - 10.],
            &[(0., 0xf6f1ff), (0.53, 0xfffffe), (1., 0xffeff7)],
        )?,
    );
    canvas.stroke(
        &body,
        &gradient(
            [7., 7.],
            [w - 10., h - 10.],
            &[(0., 0xc0a4ec), (1., 0xf3b8cf)],
        )?,
        1.,
    );
    for (i, row) in tasks.iter().enumerate() {
        let y = 26 + i as i32 * 28;
        let status = Mark::task(row.state);
        let (tint, ink) = row_style(row.state);
        if i > 0 {
            canvas.fill(
                &rounded(37., y as f32 - 14., 128., 0.7, 0.35)?,
                &solid(0xe6dff2, 216),
            )
        }
        canvas.mark_at(24., y as f32, status)?;
        labels.push(label(&row.name, [39, y, 172, 11], 13, true, INK));
        canvas.fill(
            &rounded(178., y as f32 - 9.5, 49., 19., 9.5)?,
            &solid(tint, 255),
        );
        labels.push(label(
            status_text(row.state),
            [183, y, 225, 10],
            if english() { 10 } else { 11 },
            true,
            ink,
        ));
    }
    if !limits.is_empty() {
        let y = height - 27;
        canvas.fill(
            &rounded(20., y as f32 - 15., 204., 1., 0.5)?,
            &solid(0xe4dbee, 208),
        );
        let single = limits.len() == 1;
        if single {
            labels.push(label("Codex", [21, y, 76, 10], 12, false, DETAIL))
        }
        for (i, (mark, caption)) in limits.iter().enumerate() {
            let x = if single {
                if matches!(mark, Mark::Quota { .. }) {
                    if english() {
                        140
                    } else {
                        153
                    }
                } else {
                    87
                }
            } else {
                28 + i as i32 * 111
            };
            canvas.mark_at(x as f32, y as f32, *mark)?;
            if single {
                labels
                    .push(label(caption, [x + 12, y, 222, 10], 13, true, mark.ink()).align_right())
            } else {
                labels.push(label(
                    caption,
                    [x + 13, y, x + 97, 10],
                    12,
                    true,
                    mark.ink(),
                ))
            }
        }
    }
    compose(canvas.pix, labels, samples)
}

fn render_badge(dpi: u32, work_width: i32, task: &str, lines: &[String]) -> Option<Layer> {
    pill(dpi, work_width, &badge_parts(task, lines))
}
fn pill(dpi: u32, work_width: i32, items: &[(Mark, String)]) -> Option<Layer> {
    if items.is_empty() {
        return None;
    }
    let scale = dpi as f32 / 96.;
    let samples = if dpi <= 144 {
        3
    } else if dpi <= 240 {
        2
    } else {
        1
    };
    let font_scale = scale * samples as f32;
    let mut labels = Vec::with_capacity(items.len());
    let mut marks = Vec::with_capacity(items.len());
    let mut left = 26;
    for &(mark, ref caption) in items {
        let mut label = Label::create(
            caption,
            font_scale,
            [left + 14, 24, left + 220, 11],
            13,
            true,
            mark.ink(),
        );
        let measured = (label.width() as f32 / font_scale).ceil() as i32;
        let width = measured.clamp(16, 200);
        label.rect.right = label.rect.left + ((width + 2) as f32 * font_scale).ceil() as i32;
        labels.push(label);
        marks.push((left as f32, mark));
        left += 14 + width + 30;
    }
    let w = (left - 10) as f32;
    let width = (w * scale).ceil() as i32;
    if width > work_width {
        let reduced = (work_width as f32 * 96. / w).floor() as u32;
        return if reduced >= 48 && reduced < dpi {
            pill(reduced, work_width, items)
        } else {
            None
        };
    }
    let mut canvas = Canvas {
        pix: Pixmap::new(width as u32, (48. * scale).ceil() as u32)?,
        transform: Transform::from_scale(scale, scale),
    };
    for i in 0..5 {
        let inset = 2. + i as f32;
        canvas.fill(
            &rounded(
                inset,
                inset + 2.,
                w - 2. * inset,
                48. - 2. * inset,
                24. - inset,
            )?,
            &solid(0x37255d, 4 + 5 * i),
        );
    }
    let body = rounded(7., 7., w - 14., 34., 17.)?;
    canvas.fill(
        &body,
        &gradient(
            [8., 7.],
            [w - 8., 41.],
            &[(0., 0xf5f0ff), (0.42, 0xfffffe), (1., 0xffedf5)],
        )?,
    );
    canvas.stroke(
        &body,
        &gradient(
            [8., 7.],
            [w - 8., 41.],
            &[(0., 0xc9b3e8), (0.65, 0xe6d9ee), (1., 0xeeb4cf)],
        )?,
        1.,
    );
    canvas.stroke(
        &rounded(8., 8., w - 16., 32., 16.)?,
        &solid(0xffffff, 224),
        1.,
    );
    for (i, (x, mark)) in marks.into_iter().enumerate() {
        if i > 0 {
            canvas.fill(
                &rounded(x - 19., 16.5, 1., 15., 0.5)?,
                &solid(0xded6ed, 255),
            );
        }
        canvas.mark_at(x, 24., mark)?;
    }
    compose(canvas.pix, labels, samples)
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.).min(h / 2.);
    let (u, v) = (x + w, y + h);
    let t = r * 0.448;
    let mut p = PathBuilder::new();
    p.move_to(x + r, y);
    p.line_to(u - r, y);
    p.cubic_to(u - t, y, u, y + t, u, y + r);
    p.line_to(u, v - r);
    p.cubic_to(u, v - t, u - t, v, u - r, v);
    p.line_to(x + r, v);
    p.cubic_to(x + t, v, x, v - t, x, v - r);
    p.line_to(x, y + r);
    p.cubic_to(x, y + t, x + t, y, x + r, y);
    p.close();
    p.finish()
}

fn solid(rgb: u32, a: u8) -> Paint<'static> {
    let rgb = if rgb == 0xffffff && a < 255 {
        theme::pick(rgb, 0x625574)
    } else {
        theme::surface(rgb)
    };
    let mut p = Paint::default();
    p.set_color_rgba8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, a);
    p
}

fn gradient(from: [f32; 2], to: [f32; 2], stops: &[(f32, u32)]) -> Option<Paint<'static>> {
    let steps = stops
        .iter()
        .map(|&(f, c)| {
            let c = theme::surface(c);
            GradientStop::new(
                f,
                Color::from_rgba8((c >> 16) as u8, (c >> 8) as u8, c as u8, 255),
            )
        })
        .collect();
    Some(Paint {
        shader: LinearGradient::new(
            Point::from_xy(from[0], from[1]),
            Point::from_xy(to[0], to[1]),
            steps,
            SpreadMode::Pad,
            Transform::identity(),
        )?,
        ..Default::default()
    })
}

struct Canvas {
    pix: Pixmap,
    transform: Transform,
}
impl Canvas {
    fn mark_at(&mut self, x: f32, y: f32, mark: Mark) -> Option<()> {
        let white = solid(0xffffff, 255);
        let disc = |c1, c2| gradient([x - 6., y - 7.], [x + 5., y + 8.], &[(0., c1), (1., c2)]);
        match mark {
            Mark::Quota { value, weekly } => {
                let (dark, light, track) = if weekly {
                    (0xcb427f, 0xf492ae, 0xf4dce9)
                } else {
                    (0x7752c6, 0xb293ec, 0xe7dff5)
                };
                self.stroke(
                    &PathBuilder::from_circle(x, y, 7.65)?,
                    &solid(track, 255),
                    2.75,
                );
                if value > 0 {
                    let mut arc = PathBuilder::new();
                    arc.move_to(x, y - 7.65);
                    for step in 1..=value {
                        let (s, c) = (step as f32 * std::f32::consts::TAU / 100.).sin_cos();
                        arc.line_to(x + 7.65 * s, y - 7.65 * c);
                    }
                    self.stroke(&arc.finish()?, &disc(dark, light)?, 2.75);
                }
                self.star(x, y, 4.2, dark)?;
            }
            Mark::Done => {
                self.dot(x, y, 8.6, &disc(0x4fbfa2, 0x238567)?)?;
                let mut p = PathBuilder::new();
                p.move_to(x - 4., y + 0.1);
                p.line_to(x - 1.2, y + 3.1);
                p.line_to(x + 4.3, y - 3.);
                self.stroke(&p.finish()?, &white, 2.);
                self.star(x + 7.6, y - 7.2, 2.7, 0xe7a24e)?;
            }
            Mark::Review | Mark::Issue => {
                let paint = if mark == Mark::Review {
                    disc(0xfcba53, 0xd57824)?
                } else {
                    disc(0xf481ad, 0xc3456e)?
                };
                self.dot(x, y, 8.6, &paint)?;
                self.fill(&rounded(x - 1., y - 5., 2., 6.3, 1.)?, &white);
                self.dot(x, y + 4., 1.23, &white)?;
            }
            Mark::Busy => {
                self.star(x - 1., y, 9.3, 0x8857c7)?;
                self.star(x + 6.5, y - 5.6, 3.2, 0xe57ca4)?;
                self.dot(x + 6., y + 5., 1.4, &solid(0xe8a74a, 255))?;
            }
            Mark::Rest => {
                let mut p = PathBuilder::new();
                p.move_to(x, y - 8.);
                p.cubic_to(x - 12., y - 5., x - 8., y + 11., x + 4., y + 7.);
                p.quad_to(x + 7., y + 6., x + 8., y + 2.);
                p.cubic_to(x + 1., y + 6., x - 5., y, x, y - 8.);
                self.fill(&p.finish()?, &disc(0x9168cc, 0xe58aae)?);
                self.star(x + 4.5, y - 4., 4., 0xa075d4)?;
            }
            Mark::Local => {
                for (i, h) in [8., 15., 11.].into_iter().enumerate() {
                    self.fill(
                        &rounded(x - 7. + i as f32 * 5.5, y + 7. - h, 3.4, h, 1.7)?,
                        &disc(0x8558c5, 0xe37eb2)?,
                    );
                }
            }
            Mark::Missing => {
                self.stroke(
                    &PathBuilder::from_circle(x, y, 7.8)?,
                    &solid(0x9975c2, 255),
                    1.6,
                );
                for dx in [-3.6, 0., 3.6] {
                    self.dot(x + dx, y, 1., &solid(0x8764ae, 255))?;
                }
            }
        }
        Some(())
    }
    fn fill(&mut self, p: &Path, paint: &Paint) {
        self.pix
            .fill_path(p, paint, FillRule::Winding, self.transform, None);
    }
    fn stroke(&mut self, p: &Path, paint: &Paint, width: f32) {
        self.pix.stroke_path(
            p,
            paint,
            &Stroke {
                width,
                line_cap: tiny_skia::LineCap::Round,
                ..Default::default()
            },
            self.transform,
            None,
        );
    }
    fn dot(&mut self, x: f32, y: f32, r: f32, paint: &Paint) -> Option<()> {
        self.fill(&PathBuilder::from_circle(x, y, r)?, paint);
        Some(())
    }
    fn star(&mut self, x: f32, y: f32, r: f32, color: u32) -> Option<()> {
        let mut p = PathBuilder::new();
        p.move_to(x, y - r);
        p.quad_to(x + 0.55, y - 0.6, x + r * 0.83, y);
        p.quad_to(x + 0.55, y + 0.6, x, y + r);
        p.quad_to(x - 0.55, y + 0.6, x - r * 0.83, y);
        p.quad_to(x - 0.55, y - 0.6, x, y - r);
        p.close();
        self.fill(&p.finish()?, &solid(color, 255));
        Some(())
    }
    fn moon(&mut self, x: f32, y: f32) -> Option<()> {
        let mut p = PathBuilder::new();
        p.move_to(x, y - 10.);
        p.cubic_to(x - 14., y - 7., x - 10., y + 13., x + 4., y + 9.);
        p.quad_to(x + 9., y + 7.5, x + 10., y + 3.);
        p.cubic_to(x + 2., y + 7., x - 7., y - 1., x, y - 10.);
        p.close();
        self.fill(
            &p.finish()?,
            &gradient(
                [x - 7., y - 9.],
                [x + 5., y + 9.],
                &[(0., 0x9868d4), (1., 0xe779a4)],
            )?,
        );
        self.star(x + 5.5, y - 4.5, 5., 0x9e71d6)?;
        self.star(x + 11., y, 2., 0xe2a05e)?;
        Some(())
    }
    fn blossom(&mut self, x: f32, y: f32, r: f32, angle: f32) -> Option<()> {
        let fill = gradient(
            [x - r, y - r],
            [x + r, y + r],
            &[(0., 0xfff3fc), (0.45, 0xffcde4), (1., 0xea8bac)],
        )?;
        for i in 0..5 {
            let (s, c) = (angle + i as f32 * std::f32::consts::TAU / 5.).sin_cos();
            let at = |a: f32, b: f32| (x + r * (a * c - b * s), y + r * (a * s + b * c));
            let mut petal = PathBuilder::new();
            petal.move_to(x, y);
            let mut curve = |a, b, d, e, f, g| {
                let (a, b) = at(a, b);
                let (d, e) = at(d, e);
                let (f, g) = at(f, g);
                petal.cubic_to(a, b, d, e, f, g);
            };
            curve(0.18, -0.24, 0.7, -0.53, 0.98, -0.16);
            curve(1.04, -0.04, 0.9, -0.02, 0.86, 0.);
            curve(0.9, 0.02, 1.04, 0.04, 0.98, 0.16);
            curve(0.7, 0.53, 0.18, 0.24, 0., 0.);
            let petal = petal.finish()?;
            self.fill(&petal, &fill);
            self.stroke(&petal, &solid(0xe28db4, 165), 0.65);
            let (sx, sy) = at(0.3, 0.);
            self.dot(sx, sy, 0.85, &solid(0xfef9eb, 240))?;
        }
        self.dot(x, y, r * 0.17, &solid(0xe4a15d, 255))
    }
    fn sprig(&mut self) -> Option<()> {
        let mut stem = PathBuilder::new();
        stem.move_to(335., 30.);
        stem.cubic_to(322., 32., 312., 45., 286., 49.);
        stem.move_to(322., 35.);
        stem.quad_to(312., 34., 305., 29.);
        stem.move_to(310., 41.);
        stem.quad_to(313., 49., 309., 56.);
        self.stroke(&stem.finish()?, &solid(0xc390b1, 175), 1.25);
        self.blossom(319., 35., 13., 0.3)?;
        self.blossom(300., 45., 8.8, -0.35)?;
        self.blossom(309., 55., 5.5, 0.2)?;
        self.star(285., 36., 3., 0xc19cda)?;
        self.star(325., 53., 3.7, 0xe1ac70)?;
        self.dot(291., 55., 1.4, &solid(0xd194bd, 205))
    }
    fn gauges(&mut self, meters: &[Meter<'_>]) -> Option<()> {
        let single = meters.len() == 1;
        if single {
            let color = solid(0x8463bb, 255);
            self.stroke(&PathBuilder::from_circle(42., 157., 6.5)?, &color, 1.45);
            let mut hands = PathBuilder::new();
            hands.move_to(42., 153.);
            hands.line_to(42., 157.);
            hands.line_to(45., 158.5);
            self.stroke(&hands.finish()?, &color, 1.35);
        }
        for (i, m) in meters.iter().enumerate() {
            let (y, h) = if single {
                (128., 10.)
            } else {
                (124. + 55. * i as f32, 8.)
            };
            self.fill(&rounded(35., y, 282., h, h / 2.)?, &solid(0xe9e5f2, 255));
            if m.percent > 0 {
                let width = 282. * m.percent as f32 / 100.;
                let colors = if m.accent() == LILAC {
                    [(0., 0x8b66cc), (1., 0xb296ed)]
                } else {
                    [(0., 0xd7619d), (1., 0xfa9fbb)]
                };
                self.fill(
                    &rounded(35., y, width, h, h / 2.)?,
                    &gradient([35., y], [35. + width, y], &colors)?,
                );
            }
        }
        Some(())
    }
    fn card_buttons(&mut self, y: f32, pinned: bool) -> Option<()> {
        for (x, w, col) in [
            (35., 110., if pinned { 0x7953bc } else { 0xeee7ff }),
            (153., 77., 0xf2edfc),
            (238., 79., 0xf1edf6),
        ] {
            let r = rounded(x, y - 16., w, 32., 11.)?;
            self.fill(&r, &solid(col, 255));
        }
        let ink = if pinned { 0xffffff } else { 0x7450b6 };
        let line = |points: &[[f32; 2]]| {
            let mut b = PathBuilder::new();
            b.move_to(points[0][0], y + points[0][1]);
            for p in &points[1..] {
                b.line_to(p[0], y + p[1])
            }
            b.finish()
        };
        self.stroke(
            &line(&[
                [51., -6.],
                [59., -6.],
                [58., -4.],
                [58., -1.],
                [60., 2.],
                [50., 2.],
                [52., -1.],
                [52., -4.],
                [51., -6.],
            ])?,
            &solid(ink, 255),
            1.25,
        );
        self.stroke(&line(&[[55., 2.], [55., 7.]])?, &solid(ink, 255), 1.45);
        self.stroke(
            &PathBuilder::from_circle(174., y, 5.3)?,
            &solid(0x7450b6, 255),
            1.45,
        );
        self.fill(&rounded(177., y - 2., 4., 5., 1.)?, &solid(0xf2edfc, 255));
        self.stroke(
            &line(&[[175., -2.], [179., -2.], [179., -6.]])?,
            &solid(0x7450b6, 255),
            1.5,
        );
        self.stroke(
            &line(&[[253., -2.], [258., 3.], [263., -2.]])?,
            &solid(0x685f84, 255),
            1.55,
        );
        Some(())
    }
    fn usage(&mut self, top: f32, usage: Usage) -> Option<()> {
        let rule = solid(0xe3dcee, 255);
        for y in [0., 136.] {
            self.fill(&rounded(35., top + y, 282., 1., 0.5)?, &rule);
        }
        for (i, h) in [8., 15., 11.].into_iter().enumerate() {
            self.fill(
                &rounded(35. + i as f32 * 5.6, top + 27. - h, 3.7, h, 1.8)?,
                &gradient(
                    [35., top + 12.],
                    [49., top + 27.],
                    &[(0., 0x8050c8), (1., 0xe077b0)],
                )?,
            );
        }
        for (x, a, b, line, mark) in [
            (35., 0xeee8ff, 0xf6f3ff, 0xd9ccf3, 0x9366da),
            (181., 0xffe9f0, 0xfff5f6, 0xf3d0dd, 0xd76597),
        ] {
            let tile = rounded(x, top + 38., 136., 61., 12.)?;
            self.fill(
                &tile,
                &gradient([x, top + 39.], [x + 118., top + 98.], &[(0., a), (1., b)])?,
            );
            self.stroke(&tile, &solid(line, 225), 0.9);
            self.dot(x + 4., top + 193., 3.5, &solid(mark, 255))?;
            let mut elbow = PathBuilder::new();
            elbow.move_to(x + 4., top + 206.);
            elbow.line_to(x + 4., top + 214.);
            elbow.quad_to(x + 4., top + 217., x + 7., top + 217.);
            elbow.line_to(x + 9., top + 217.);
            self.stroke(&elbow.finish()?, &solid(mark, 165), 1.35);
        }
        // Cached input and reasoning are subsets. Only the two disjoint totals
        // determine the bar, and an unknown denominator leaves it neutral.
        let y = top + 169.;
        self.fill(&rounded(35., y, 282., 6., 3.)?, &solid(0xeae5f1, 255));
        if let [_, _, _, _, Some(input), _, Some(output), _, _] = usage {
            let total = input as f64 + output as f64;
            if total > 0. {
                let split = (282. * input as f64 / total) as f32;
                for (x, w, a, b) in [
                    (35., split, 0x9165d4, 0xb595ec),
                    (35. + split, 282. - split, 0xe374a6, 0xf6a9c5),
                ] {
                    if w > 0.01 {
                        self.fill(
                            &rounded(x, y, w, 6., 3.)?,
                            &gradient([x, y], [x + w, y], &[(0., a), (1., b)])?,
                        );
                    }
                }
            }
        }
        self.fill(&rounded(35., top + 231., 282., 1., 0.5)?, &rule);
        let mut pulse = PathBuilder::new();
        pulse.move_to(35., top + 247.);
        for (x, y) in [
            (39., 247.),
            (41., 241.),
            (45., 252.),
            (48., 246.),
            (51., 246.),
        ] {
            pulse.line_to(x, top + y)
        }
        self.stroke(&pulse.finish()?, &solid(0x8356c5, 255), 1.8);
        let top = top + 33.;
        let pen = solid(0x8463bb, 255);
        self.stroke(&PathBuilder::from_circle(41., top + 242., 5.8)?, &pen, 1.3);
        self.dot(41., top + 239.5, 0.85, &pen)?;
        self.fill(&rounded(40.2, top + 241.3, 1.6, 4., 0.8)?, &pen);
        Some(())
    }
    fn local(&mut self, tokens: bool) -> Option<()> {
        let box_path = rounded(31., 83., 290., 55., 13.)?;
        self.fill(
            &box_path,
            &gradient([31., 83.], [321., 138.], &[(0., 0xf0eaff), (1., 0xfff1f6)])?,
        );
        self.stroke(&box_path, &solid(0xd5caee, 182), 0.85);
        let pen = solid(0x8463bb, 255);
        if tokens {
            for d in [6., 0.] {
                let mut p = PathBuilder::new();
                p.move_to(46., 105. + d);
                p.line_to(46., 111. + d);
                p.cubic_to(46., 118. + d, 67., 118. + d, 67., 111. + d);
                p.line_to(67., 105. + d);
                self.stroke(&p.finish()?, &pen, 1.6);
            }
            let mut rim = PathBuilder::new();
            rim.move_to(46., 105.);
            rim.cubic_to(46., 98., 67., 98., 67., 105.);
            rim.cubic_to(67., 112., 46., 112., 46., 105.);
            let rim = rim.finish()?;
            self.fill(&rim, &solid(0xfffafe, 255));
            self.stroke(&rim, &pen, 1.6);
            self.star(56., 105., 3.4, 0xd86598)?;
        } else {
            self.stroke(&PathBuilder::from_circle(56., 111., 10.)?, &pen, 1.8);
            let mut p = PathBuilder::new();
            p.move_to(56., 105.);
            p.line_to(56., 111.);
            p.line_to(60., 113.);
            self.stroke(&p.finish()?, &pen, 1.75);
            self.star(66., 102., 4.5, 0xd86598)?;
        }
        self.stroke(&PathBuilder::from_circle(40., 154., 6.)?, &pen, 1.3);
        self.dot(40., 151.5, 0.9, &pen)?;
        self.fill(&rounded(39.2, 153.3, 1.6, 4.3, 0.8)?, &pen);
        Some(())
    }
}

fn chrome(
    width: u32,
    height: u32,
    scale: f32,
    view: &View,
    usage: Option<Usage>,
    pinned: bool,
    tasks: &[TaskRow],
) -> Option<Pixmap> {
    let mut canvas = Canvas {
        pix: Pixmap::new(width, height)?,
        transform: Transform::from_scale(scale, scale),
    };
    let (w, h) = (width as f32 / scale, height as f32 / scale);
    let tip = matches!(view, View::Tip) && usage.is_none();
    let radius = if tip { 22. } else { 20. };
    for i in 0..9 {
        let spread = (9 - i) as f32;
        let inset = 12. - spread;
        canvas.fill(
            &rounded(
                inset,
                inset + 3.,
                w - inset * 2.,
                h - inset * 2.,
                radius + spread,
            )?,
            &solid(0x342453, 2 + i * 2),
        );
    }
    let panel = rounded(12., 12., w - 24., h - 24., radius)?;
    canvas.fill(
        &panel,
        &gradient(
            [12., 12.],
            [w - 12., h - 12.],
            &[
                (0., 0xf8f5ff),
                (0.36, 0xfffffe),
                (0.68, 0xfffafd),
                (1., 0xffedf5),
            ],
        )?,
    );
    canvas.stroke(
        &panel,
        &gradient(
            [12., 12.],
            [w - 12., h - 12.],
            &[(0., 0xd2c3eb), (0.7, 0xe0d4ed), (1., 0xeebed3)],
        )?,
        1.,
    );
    canvas.stroke(
        &rounded(13.2, 13.2, w - 26.4, h - 26.4, radius - 1.2)?,
        &solid(0xffffff, 230),
        1.,
    );
    if tip {
        canvas.moon(34., 34.)?;
    } else {
        canvas.dot(45., 50., 18., &solid(0xeee6ff, 245))?;
        canvas.stroke(
            &PathBuilder::from_circle(45., 50., 18.)?,
            &solid(0xe0d1f8, 255),
            0.9,
        );
        canvas.moon(44., 50.)?;
        canvas.sprig()?;
        match view {
            View::Limits(meters) => {
                canvas.fill(&rounded(35., 80., 282., 1., 0.5)?, &solid(0xe4dcec, 255));
                canvas.gauges(meters)?;
                if usage.is_none() && h > view.height() as f32 + 20. {
                    let y = view.height() as f32 + 8.;
                    canvas.fill(
                        &rounded(35., y - 20., 282., 1., 0.5)?,
                        &solid(0xe4dcec, 255),
                    );
                    for (i, bar) in [7., 14., 10.].into_iter().enumerate() {
                        canvas.fill(
                            &rounded(35. + i as f32 * 5.5, y + 7. - bar, 3.4, bar, 1.7)?,
                            &gradient(
                                [35., y - 7.],
                                [49., y + 7.],
                                &[(0., 0x8558c5), (1., 0xe37eb2)],
                            )?,
                        );
                    }
                }
            }
            _ if usage.is_some() => {}
            _ => canvas.local(matches!(view, View::Tokens(_)))?,
        }
        if let Some(totals) = usage {
            let top = view.detail_top() as f32;
            for (i, row) in tasks.iter().enumerate() {
                let y = top + 41. + i as f32 * 26.;
                let tint = if Mark::task(row.state) != Mark::Busy {
                    row_style(row.state).0
                } else if i % 2 == 0 {
                    0xf0ebff
                } else {
                    0xfbf6ff
                };
                canvas.fill(&rounded(34., y - 11.7, 284., 23.4, 7.)?, &solid(tint, 220));
            }
            let base = top + roster_height(tasks) as f32;
            canvas.usage(base, totals)?;
            canvas.card_buttons(base + 310., pinned)?;
        }
    }
    Some(canvas.pix)
}

pub(super) fn text(p: &mut Pixmap, label: &str, x: f32, y: f32, px: f32, bold: bool, color: Ink) {
    if label.is_empty()
        || !px.is_finite()
        || px <= 0.
        || px > 200.
        || !x.is_finite()
        || !y.is_finite()
    {
        return;
    }
    let x = x.round() as i32;
    let y = y.round() as i32;
    let (w, h) = (p.width() as i32, p.height() as i32);
    if x >= w || y >= h || x < -w || y < -h {
        return;
    }
    let n = if px <= 24. { 3 } else { 2 };
    let half = (px * 0.8).ceil() as i32;
    let top = y + (px * 0.5).round() as i32 - half;
    let mut label = Label::create(
        label,
        1.,
        [0, half * n, 0, half * n],
        (px * n as f32).round() as i32,
        bold,
        color,
    );
    let width = ((label.width() + n - 1) / n + 4).min(w - x);
    let height = half * 2;
    label.rect.right = width * n;
    let Some(mut mask) = Layer::new(SIZE {
        cx: width * n,
        cy: height * n,
    }) else {
        return;
    };
    label.paint(&mut mask);
    unsafe {
        GdiFlush();
    }
    let src = mask.bytes();
    let stride = (width * n * 4) as usize;
    let color = theme::ink(color);
    let dst = p.data_mut();
    let samples = n as usize;
    for yy in (-top).max(0)..height.min(h - top) {
        for xx in (-x).max(0)..width {
            let mut sum = 0;
            for row in 0..samples {
                let start = (yy as usize * samples + row) * stride + xx as usize * samples * 4 + 1;
                for col in 0..samples {
                    sum += src[start + col * 4] as u32;
                }
            }
            if sum == 0 {
                continue;
            }
            let a = sum / (samples * samples) as u32;
            let i = (((top + yy) * w + x + xx) * 4) as usize;
            for (d, fg) in dst[i..i + 4]
                .iter_mut()
                .zip([color[0], color[1], color[2], 255])
            {
                *d = ((fg as u32 * a + *d as u32 * (255 - a) + 127) / 255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_denominator_and_rate_boundaries() {
        assert_eq!(hit_ratio(Some(10_000), Some(8_765)), "87.65%");
        assert_eq!(hit_ratio(Some(0), Some(0)), "—");
        assert_eq!(hit_ratio(Some(3), Some(4)), "—");
        assert_eq!(hit_ratio(Some(3), None), "—");
        assert_eq!(hit_ratio(Some(8), Some(0)), "0.00%");
        assert_eq!(hit_ratio(Some(u64::MAX), Some(u64::MAX)), "100.00%");
        assert_eq!(token_rate(None), "—");
        assert_eq!(token_rate(Some(0)), "0.0 Token/s");
        assert_eq!(token_rate(Some(2400)), "40.0 Token/s");
    }
    #[test]
    fn language_switch_preserves_badge_meaning_and_fits_usage_labels() {
        use crate::language::Language;
        let weekly: [String; 2] = [
            "Codex 快照 · 12 分钟前".into(),
            "7 天 余 51% · 74:59:10".into(),
        ];
        Language::En.apply();
        assert_eq!(heading(&weekly[0]), "Codex snapshot · 12 min ago");
        assert_eq!(
            badge_parts("等待确认", &weekly),
            [
                (Mark::Review, "Needs approval".into()),
                (
                    Mark::Quota {
                        value: 51,
                        weekly: true
                    },
                    "Week 51%".into()
                )
            ]
        );
        assert_eq!(reset("74:59:10").unwrap(), "Resets in 3d 02:59:10");
        assert_eq!(token_caption("12,300,000 Token"), "Est. 12.3M tokens");
        assert_eq!(token_rate(Some(1200)), "20.0 tokens/s");
        let mut both = weekly.to_vec();
        both.insert(1, "5 小时 余 100% · 5:00:00".into());
        assert_eq!(badge_parts("", &both)[0].1, "5h 100%");
        for dpi in [96, 120, 144, 192] {
            assert!(render_card(
                dpi,
                1920,
                "XiaoLong · Working",
                &both,
                Some([Some(1); 9]),
                false,
                false
            )
            .is_some());
        }
        for multi in [false, true] {
            for usage in [[None; 9], [Some(123_456); 9]] {
                let mut labels = Vec::new();
                usage_labels(&mut labels, 3., 180, usage, false, multi);
                for label in labels {
                    let text = String::from_utf16_lossy(&label.value);
                    assert!(
                        text.chars()
                            .all(|c| !('\u{4e00}'..='\u{9fff}').contains(&c)),
                        "{text}"
                    );
                    assert!(
                        label.width() <= label.rect.right - label.rect.left,
                        "clipped {text}"
                    );
                }
            }
        }
        Language::Zh.apply();
        assert_eq!(
            badge_parts("等待确认", &weekly)[0],
            (Mark::Review, "等待确认".into())
        );
    }
    #[test]
    fn task_clocks_do_not_wrap_at_one_hour() {
        assert_eq!(elapsed_label(8), "00:08");
        assert_eq!(elapsed_label(3599), "59:59");
        assert_eq!(elapsed_label(3601), "1:00:01");
    }

    #[test]
    fn task_panel_previews() {
        if std::env::var_os("XL_EN").is_some() {
            crate::language::Language::En.apply();
        }
        theme::set(std::env::var_os("XL_NIGHT").is_some());
        let lines = ["Codex 快照 · 刚刚".into(), "7 天 余 75% · 48:30:00".into()];
        let tasks = vec![
            TaskRow {
                name: tr("绘制月球地图", "Map the Moon").into(),
                state: "等确认",
                elapsed_secs: Some(180),
                tokens: Some(12_000),
            },
            TaskRow {
                name: tr("设计星空配色", "Pick star colors").into(),
                state: "进行中",
                elapsed_secs: Some(600),
                tokens: Some(6_000),
            },
            TaskRow {
                name: tr("整理星座图鉴", "Sort star charts").into(),
                state: "思考中",
                elapsed_secs: None,
                tokens: None,
            },
        ];
        for dpi in [96, 144, 192] {
            for width in [235, 1920] {
                let mut badge = render_roster(dpi, width, &tasks, &lines).unwrap();
                assert!(badge.size.cx <= width);
                assert!(badge
                    .bytes()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .all(|px| px[0] <= px[3] && px[1] <= px[3] && px[2] <= px[3]));
            }
        }
        let mut values = [1_234_567, 0, 3_000_000, 1_200, 1_000, 800, 200, 50, 1_500].map(Some);
        values[1] = None;
        let mut recent = tasks.clone();
        recent[0].state = "已完成";
        recent.rotate_left(1);
        for (name, mut layer) in [
            (
                "single",
                render_roster(144, 1920, &tasks[1..2], &lines).unwrap(),
            ),
            (
                "finished",
                render_roster(144, 1920, &recent[2..], &lines).unwrap(),
            ),
            (
                "partial",
                render_roster(144, 1920, &recent, &lines).unwrap(),
            ),
            ("badge", render_roster(144, 1920, &tasks, &lines).unwrap()),
            (
                "two",
                render_roster(144, 1920, &tasks[..2], &lines).unwrap(),
            ),
            (
                "details",
                card_content(
                    144,
                    1920,
                    tr("小珑 · 3 个活跃任务", "XiaoLong · 3 active tasks"),
                    &lines,
                    Some(values),
                    (false, false),
                    &tasks,
                )
                .unwrap(),
            ),
        ] {
            if std::env::var_os("XL_PREVIEW_MENU").is_some() {
                let mut pix = Pixmap::new(layer.size.cx as u32, layer.size.cy as u32).unwrap();
                pix.data_mut().copy_from_slice(layer.bytes());
                for px in pix.data_mut().as_chunks_mut::<4>().0 {
                    px.swap(0, 2)
                }
                pix.save_png(format!(
                    "_drafts/temp/multi-{}-{name}.png",
                    std::process::id()
                ))
                .unwrap();
            }
        }
    }
    #[test]
    fn preview_detail_actions() {
        let lines = ["Codex 快照 · 刚刚".into(), "7 天 余 75% · 48:30:00".into()];
        let values = [
            1_234_567, 12_000, 3_000_000, 1_200, 1_000, 800, 200, 50, 1_500,
        ]
        .map(Some);
        for pin in [false, true] {
            let mut layer = render_card(
                144,
                1920,
                "小珑 · 任务进行中",
                &lines,
                Some(values),
                false,
                pin,
            )
            .unwrap();
            let mut pix = Pixmap::new(layer.size.cx as u32, layer.size.cy as u32).unwrap();
            pix.data_mut().copy_from_slice(layer.bytes());
            for bgra in pix.data_mut().as_chunks_mut::<4>().0 {
                bgra.swap(0, 2)
            }
            if std::env::var_os("XL_PREVIEW_MENU").is_some() {
                pix.save_png(format!(
                    "_drafts/temp/detail-{}-{pin}.png",
                    std::process::id()
                ))
                .unwrap();
            }
        }
    }
    #[test]
    fn detail_maps_observed_totals_and_subsets_without_counting_twice() {
        let usage = [
            Some(1_234_567),
            None,
            Some(234_567),
            Some(11_001),
            Some(10_001),
            Some(9_999),
            Some(1_000),
            Some(0),
            Some(1200),
        ];
        let mut labels = Vec::new();
        usage_labels(&mut labels, 3., 180, usage, false, false);
        let text = labels
            .iter()
            .map(|l| String::from_utf16(&l.value).unwrap())
            .collect::<Vec<_>>();
        assert_eq!(text[3], "部分记录");
        assert_eq!(text[6], "暂无");
        assert_eq!(text[4], "1,234,567");
        assert_eq!(text[7], "—");
        for pair in [
            ["最近会话累计", "234,567"],
            ["最近一次请求", "11,001"],
            ["输入", "10,001"],
            ["缓存命中率", "99.98%"],
            ["近 60 秒平均输出", "20.0 Token/s"],
            ["输出", "1,000"],
            ["推理", "0"],
        ] {
            assert!(text.windows(2).any(|values| values == pair));
        }
        assert_eq!(number(Some(u64::MAX), 26), "18,446,744,073,709,551,615");
        assert!(number(Some(u64::MAX), 10).starts_with('≈'));
    }
    #[test]
    fn weekly_caption_and_detail_fit_small_work_areas() {
        let weekly = meter("7 天 余 48% · 168:00:00").unwrap();
        assert_eq!(weekly.label(), "周额度");
        assert_eq!(weekly.status, "1周 00:00:00 后重置");
        let mut lines = vec!["Codex 快照 · 刚刚".into(), "7天 余 48% · 2:09:10".into()];
        assert_eq!(badge_parts("", &lines)[0].1, "周 48%");
        let work = RECT {
            left: -540,
            right: -110,
            top: -15,
            bottom: 398,
        };
        let pet = RECT {
            left: -539,
            right: -359,
            top: 89,
            bottom: 269,
        };
        let title = "小珑 · 额度与用量";
        for windows in 1..=2 {
            let height = View::read(&lines).detail_top() + USAGE_HEIGHT;
            let dpi = fit_size(192, work, 352, height);
            let mut layer = render_card(
                dpi,
                430,
                title,
                &lines,
                Some([Some(u64::MAX); 9]),
                false,
                false,
            )
            .unwrap();
            let pos = locate(pet, work, layer.size);
            assert!(pos.x >= work.left && pos.x + layer.size.cx <= work.right);
            assert!(pos.y >= work.top && pos.y + layer.size.cy <= work.bottom);
            assert!(layer
                .bytes()
                .as_chunks::<4>()
                .0
                .iter()
                .all(|s| s[..3].iter().all(|v| *v <= s[3])));
            assert_eq!(badge_parts("", &lines).len(), windows);
            lines.insert(1, "5 小时 余 0% · 1:12:13".into());
        }
    }
    #[test]
    fn missing_limit_detail_does_not_repeat_old_token_row() {
        let title = "小珑 · 额度与用量";
        let mut local = vec!["本地估算 · 最近会话".into(), "1,000 Token".into()];
        let mut usage = [None; 9];
        usage[2] = Some(1000);
        let mut first = render_card(96, 1920, title, &local, Some(usage), false, false).unwrap();
        local[1] = "2,000 Token".into();
        let mut second = render_card(96, 1920, title, &local, Some(usage), false, false).unwrap();
        assert_eq!(first.bytes(), second.bytes());
        let mut runtime = render_card(96, 1920, title, &local, Some(usage), true, false).unwrap();
        assert_ne!(runtime.bytes(), first.bytes());
        let mut empty = render_card(96, 1920, title, &[], Some([None; 9]), false, false).unwrap();
        assert_eq!(empty.size.cy, 80 + USAGE_HEIGHT);
        assert_ne!(first.bytes(), empty.bytes());
    }
    #[test]
    fn token_footer_adds_one_row_but_no_extra_meter() {
        let mut lines = vec![
            "Codex 快照 · 刚刚".into(),
            "7 天 余 51% · 74:59:10".into(),
            "最近会话 · 1,234,567 Token".into(),
        ];
        assert_eq!(local_summary(&lines), Some(("最近会话", "1,234,567 Token")));
        let single = render(96, 1920, "小珑 · 额度与用量", &lines).unwrap();
        assert_eq!(single.size.cy, 234);
        assert_eq!(badge_parts("", &lines).len(), 1);
        lines.insert(1, "5 小时 余 0% · 1:05:20".into());
        let dual = render(144, 1920, "小珑 · 额度与用量", &lines).unwrap();
        assert_eq!(dual.size.cy, 387);
        assert_eq!(badge_parts("", &lines).len(), 2);
        lines.pop();
        assert_eq!(local_summary(&lines), None);
    }
    #[test]
    fn badges_render_only_requested_values() {
        let mut weekly = vec!["Codex 快照 · 刚刚".into(), "7 天 余 51% · 74:59:10".into()];
        assert!(badge_parts("", &[]).is_empty());
        assert!(render_badge(96, 1920, "", &[]).is_none());
        assert_eq!(
            badge_parts("任务已完成", &[]),
            [(Mark::Done, "任务已完成".into())]
        );
        assert_eq!(
            badge_parts("", &weekly),
            [(
                Mark::Quota {
                    value: 51,
                    weekly: true
                },
                "周 51%".into()
            )]
        );
        let a = render_badge(96, 1920, "任务已完成", &weekly).unwrap();
        let b = render_badge(144, 1920, "等待确认", &weekly).unwrap();
        assert_eq!((a.size.cy, b.size.cy), (48, 72));
        let mut next = weekly.clone();
        next[0] = "Codex 快照 · 1 分钟前".into();
        next[1] = "7 天 余 51% · 74:58:10".into();
        assert!(same_badge(&weekly, &next));
        next[1] = "7 天 余 50% · 74:58:10".into();
        assert!(!same_badge(&weekly, &next));
        weekly.insert(1, "5 小时 余 0% · 1:05:20".into());
        let parts = badge_parts("正在处理", &weekly);
        assert_eq!(parts.len(), 3);
        assert_eq!(
            parts[1],
            (
                Mark::Quota {
                    value: 0,
                    weekly: false
                },
                "5小时 0%".into()
            )
        );
        assert_eq!(parts[2].1, "周 51%");
        let mut c = render_badge(96, 1920, "正在处理", &weekly).unwrap();
        assert!(c.size.cx > a.size.cx);
        assert!(c
            .bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[..3].iter().all(|v| *v <= p[3])));
    }
    #[test]
    fn detail_controls_follow_dpi_and_reserve_gaps() {
        for scale in [96, 120, 144, 192, 240] {
            let h = 530 * scale / 96;
            for (x, action) in [
                (55, Button::Pin),
                (190, Button::Refresh),
                (275, Button::Close),
                (149, Button::Blank),
            ] {
                assert_eq!(
                    button_at(x * scale / 96, h - 37 * scale / 96, h, scale as u32),
                    action
                );
            }
            assert_eq!(button_at(60, 95, h, scale as u32), Button::Toggle);
        }
    }
    #[test]
    fn badge_never_converts_local_usage_to_credit() {
        let mut lines = vec!["本地估算 · 最近会话".into(), "123,456 Token".into()];
        assert_eq!(
            badge_parts("", &lines),
            [(Mark::Local, "本地估算 12.3万 Token".into())]
        );
        lines[1] = "尚未收到用量记录".into();
        assert_eq!(
            badge_parts("", &lines),
            [(Mark::Missing, "暂无用量".into())]
        );
        assert_eq!(Mark::task("等待确认"), Mark::Review);
        assert_eq!(Mark::task("暂无任务"), Mark::Rest);
        assert_eq!(Mark::task("状态待确认"), Mark::Missing);
        assert_eq!(Mark::task("本轮已结束"), Mark::Rest);
        assert_eq!(Mark::task("已回复"), Mark::Rest);
    }
    #[test]
    fn owned_layer_is_only_present_when_needed() {
        unsafe {
            let owner = CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                null(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!owner.is_null());
            let mut layer = Panel::new(owner);
            assert!(layer.hwnd.is_null());
            assert!(layer.open());
            let hwnd = layer.hwnd;
            let style = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
            let required = WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED;
            assert_eq!(style & required, required);
            assert_eq!(
                GetClassLongPtrW(hwnd, GCLP_HCURSOR),
                LoadCursorW(null_mut(), IDC_HAND) as usize
            );
            assert_eq!(
                SendMessageW(hwnd, WM_MOUSEACTIVATE, 0, 0),
                MA_NOACTIVATE as isize
            );
            for mode in [
                Mode::Badge,
                Mode::Detail {
                    usage: [None; 9],
                    runtime: false,
                    pinned: false,
                },
                Mode::Show,
            ] {
                assert!(layer.apply_input(mode));
                layer.shown = Some(Visible {
                    mode,
                    dpi: 96,
                    title: String::new(),
                    lines: vec![],
                    size: SIZE::default(),
                    position: POINT::default(),
                    work_width: 1280,
                });
                assert_eq!(layer.is_card_target(hwnd), mode != Mode::Show);
                assert!(!layer.is_card_target(owner));
                layer.set_passthrough(true);
                assert!(!layer.is_card_target(hwnd));
                assert_ne!(
                    GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT,
                    0
                );
                layer.set_passthrough(false);
                assert_eq!(layer.is_card_target(hwnd), mode != Mode::Show);
                assert_eq!(
                    GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TRANSPARENT != 0,
                    mode == Mode::Show
                );
            }
            layer.hide();
            assert!(!layer.is_card_target(hwnd));
            assert_eq!(IsWindow(hwnd), 0);
            assert!(layer.open());
            let hwnd = layer.hwnd;
            drop(layer);
            assert_eq!(IsWindow(hwnd), 0);
            DestroyWindow(owner);
        }
    }
    #[test]
    fn quota_source_partial_windows_and_invalid_updates() {
        let mut lines = vec!["Codex 快照 · 刚刚".into(), "7 天 余 75% · 48:30:00".into()];
        let View::Limits(meters) = View::read(&lines) else {
            panic!()
        };
        assert_eq!(
            meters,
            [Meter {
                window: "7 天",
                percent: 75,
                status: "2天 00:30:00 后重置".into()
            }]
        );
        assert_eq!(meters[0].accent(), ROSE);
        assert_eq!(View::read(&lines).height(), 192);
        lines[0] = "订阅额度 · 1 分钟前".into();
        lines[1] = "5 小时 余 0% · 0:59:58".into();
        let View::Limits(only_short) = View::read(&lines) else {
            panic!()
        };
        assert_eq!(only_short.len(), 1);
        assert_eq!(only_short[0].window, "5 小时");
        assert_eq!(only_short[0].percent, 0);
        assert_eq!(only_short[0].accent(), LILAC);
        lines[1] = "5 小时 余 120% · 时间未知".into();
        assert!(matches!(View::read(&lines), View::Waiting(_)));
        lines.push("7 天 余 100% · 时间未知".into());
        assert_eq!(View::read(&lines).height(), 192);
        lines[1] = "5 小时 余 83% · 1:11:11".into();
        assert_eq!(View::read(&lines).height(), 216);
        assert_eq!(reset("12:61:00"), None);
        assert_eq!(reset("0:30:00:0"), None);
        lines[0] = "本地估算 · 最近会话".into();
        lines[1] = "10,000,000 Token".into();
        assert!(matches!(View::read(&lines), View::Tokens(_)));
        lines[1] = "暂无近期用量记录".into();
        assert!(matches!(View::read(&lines), View::Waiting(_)));
    }
    #[test]
    fn menus_render_opaque_and_clipped_text_without_color_fringe() {
        let mut p = Pixmap::new(140, 38).unwrap();
        text(&mut p, "本地用量", -5., -3., 21., true, INK);
        text(&mut p, "刷新额度", 110., 25., 19., false, LILAC);
        assert!(p.pixels().iter().any(|v| v.alpha() > 0));
        assert!(p
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|v| v[..3].iter().all(|&x| x <= v[3])));
    }
    #[test]
    fn scales_down_when_the_monitor_is_too_small() {
        let narrow = RECT {
            left: 0,
            top: -355,
            right: 450,
            bottom: 100,
        };
        let dpi = fit_dpi(240, narrow, true);
        assert!(dpi < 240);
        assert!(dpi * 352 / 96 <= 450);
        let set = vec![
            "订阅额度 · 刚刚".into(),
            "5 小时 余 100% · 时间未知".into(),
            "7 天 余 1% · 100:35:00".into(),
        ];
        let a = render(96, 1920, "小珑 · 额度与用量", &set).unwrap();
        let b = render(144, 1920, "小珑 · 额度与用量", &set).unwrap();
        assert_eq!(
            (a.size.cx * 3, a.size.cy * 3),
            (b.size.cx * 2, b.size.cy * 2)
        );
    }
    #[test]
    fn place_above_or_below_on_left_monitor() {
        let work = RECT {
            left: -1920,
            top: -180,
            right: 0,
            bottom: 860,
        };
        let mut pet = RECT {
            left: -1920,
            top: 210,
            right: -1730,
            bottom: 408,
        };
        let size = SIZE { cx: 400, cy: 176 };
        let p = locate(pet, work, size);
        assert_eq!((p.x, p.y), (-1920, 34));
        pet.top = -180;
        pet.bottom = 10;
        let p = locate(pet, work, size);
        assert_eq!((p.x, p.y), (-1920, 10));
    }
    #[test]
    fn transparency_and_scaled_text() {
        let lines = vec![
            "本地估算 · 自本次启动".to_owned(),
            "12345 Token".to_owned(),
            "仅统计已收到的用量".to_owned(),
        ];
        let mut small = render(96, 1920, "小珑 · 额度与用量", &lines).unwrap();
        let large = render(192, 3840, "小珑 · 额度与用量", &lines).unwrap();
        assert_eq!(large.size.cy, 2 * small.size.cy);
        assert!(small.bytes().starts_with(&[0; 4]));
        assert!(small
            .bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|v| v[..3].iter().all(|&x| x <= v[3])));
        assert!(small
            .bytes()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|v| v[2] > 245 && v[1] > 235 && v[0] > 220));
        let tip = render(96, 1920, "等你点头啦", &[]).unwrap();
        assert!(tip.size.cy < small.size.cy);
    }
}
