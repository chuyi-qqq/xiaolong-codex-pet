//! Desktop visibility, low-power timing and notification area hints.
use super::*;

pub(super) const OPACITY: [u8; 4] = [40, 60, 80, 100];

pub(super) fn alpha(percent: u8, interactive: bool) -> u8 {
    if interactive {
        255
    } else {
        ((u16::from(percent.clamp(40, 100)) * 255 + 50) / 100) as u8
    }
}

fn covers_display(w: RECT, monitor: RECT, style: u32) -> bool {
    // Captioned, maximized editors can extend past the work area on auto-hide taskbars.
    style & WS_CAPTION != WS_CAPTION
        && style & WS_CHILD == 0
        && monitor.right > monitor.left
        && monitor.bottom > monitor.top
        && w.left <= monitor.left
        && w.top <= monitor.top
        && w.right >= monitor.right
        && w.bottom >= monitor.bottom
}

fn fullscreen_on(owner: HWND, menu: HWND) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.is_null()
            || fg == owner
            || fg == menu
            || fg == GetShellWindow()
            || fg == GetDesktopWindow()
            || IsIconic(fg) != 0
            || IsWindowVisible(fg) == 0
        {
            return false;
        }
        let monitor = MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST);
        if monitor.is_null() || monitor != MonitorFromWindow(fg, MONITOR_DEFAULTTONULL) {
            return false;
        }
        let mut cls = [0u16; 48];
        let n = GetClassNameW(fg, cls.as_mut_ptr(), 48) as usize;
        if matches!(
            String::from_utf16_lossy(&cls[..n]).as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return false;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut rect = RECT::default();
        GetMonitorInfoW(monitor, &mut info) != 0
            && GetWindowRect(fg, &mut rect) != 0
            && covers_display(rect, info.rcMonitor, GetWindowLongW(fg, GWL_STYLE) as u32)
    }
}

#[derive(Default)]
pub(super) struct Resident {
    manual: bool,
    full: bool,
    quiet: bool,
    shade: u8,
    sampled: Option<Instant>,
    hint: String,
    tray_check: Option<Instant>,
}

impl Resident {
    pub fn hidden(&self) -> bool {
        self.manual || self.full
    }
    fn mode(&mut self, full: bool, p: &Prefs) -> bool {
        let auto = full && p.avoid_fullscreen;
        self.quiet = p.game || (auto && p.fade_fullscreen);
        self.full = auto && !self.quiet;
        self.hidden()
    }
    pub fn quiet(&self) -> bool {
        self.quiet
    }
    pub fn fade(&mut self) -> (u8, u8) {
        self.shade = if self.quiet {
            (self.shade + 1).min(8)
        } else {
            self.shade.saturating_sub(1)
        };
        (255 - 21 * self.shade, 255 - 14 * self.shade)
    }
    pub fn delay(&self) -> Option<u32> {
        match (self.quiet, self.shade) {
            (true, 8) => Some(500),
            (false, 0) => None,
            _ => Some(32),
        }
    }
    pub fn defer(&mut self) {
        self.sampled = None;
    }
    pub fn restore(&mut self) {
        self.manual = false;
        self.full = false;
        self.sampled = Some(Instant::now());
        self.tray_check = None;
    }
    pub fn put_away(&mut self) {
        self.manual = true;
        self.tray_check = None;
    }
    pub fn update(&mut self, hwnd: HWND, menu: HWND, prefs: &Prefs) -> bool {
        if self.manual {
            return true;
        }
        if self
            .sampled
            .is_none_or(|at| at.elapsed() >= Duration::from_millis(650))
        {
            self.sampled = Some(Instant::now());
            return self.mode(
                prefs.avoid_fullscreen && !prefs.game && fullscreen_on(hwnd, menu),
                prefs,
            );
        }
        self.hidden()
    }
    pub fn tray_hint(
        &mut self,
        hwnd: HWND,
        icon: HICON,
        snap: &bridge::Snapshot,
        prefs: &Prefs,
    ) -> bool {
        if self
            .tray_check
            .is_some_and(|t| t.elapsed() < Duration::from_millis(1400))
        {
            return true;
        }
        self.tray_check = Some(Instant::now());
        let hint = hint(&snap.task, &snap.lines, &snap.tasks, prefs, self.hidden());
        if self.hint == hint {
            return true;
        }
        if !tray_text(hwnd, icon, NIM_MODIFY, &hint) {
            return false;
        }
        self.hint = hint;
        true
    }
    pub fn reset_hint(&mut self) {
        self.hint.clear();
        self.tray_check = None
    }
}

fn hint(
    task: &str,
    lines: &[String],
    tasks: &[bridge::TaskRow],
    p: &Prefs,
    hidden: bool,
) -> String {
    let mut first = String::from(tr("小珑", "XiaoLong"));
    if p.show_task && !task.is_empty() {
        first.push_str(" · ");
        first.push_str(status(task))
    }
    if p.show_quota && !p.private {
        for (label, left, _) in lines.iter().skip(1).filter_map(|s| menu::meter(s)).take(2) {
            let title = match label {
                "7 天" => tr("周", "Week"),
                "5 小时" => tr("5小时", "5h"),
                _ => continue,
            };
            first.push_str(&format!(" · {title} {left}%"));
        }
    }
    if p.titles_enabled() && p.local {
        for row in tasks.iter().take(3) {
            let entry = format!("\n{} · {}", status(row.state), row.name);
            if first.encode_utf16().count() + entry.encode_utf16().count() > 96 {
                break;
            }
            first.push_str(&entry);
        }
    }
    let action = if hidden {
        tr("左击恢复小珑", "Click to restore")
    } else if p.game {
        tr("左击退出游戏模式", "Click to exit game mode")
    } else if p.private {
        tr("隐私模式", "Privacy mode")
    } else {
        tr("左击查看用量", "Click for usage")
    };
    tr_format!(
        "{first}\n{action} · 右击设置",
        "{first}\n{action} · Right-click for settings"
    )
}

pub(super) fn cadence(pose: Pose, eco: bool, dragging: bool) -> u32 {
    if dragging {
        return if eco { 25 } else { 16 };
    }
    match pose {
        Pose::Idle | Pose::Wait | Pose::Think | Pose::Type | Pose::Sad if eco => 100,
        _ if eco => 67,
        Pose::Idle | Pose::Chase | Pose::Blossom | Pose::Bubbles | Pose::Constellation => 40,
        Pose::Sad | Pose::Wait | Pose::Think => 54,
        Pose::Drag | Pose::Land | Pose::Cheer | Pose::Pet => 16,
        Pose::Type => 30,
        Pose::Nap => 48,
        _ => 29,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cover_is_monitor_specific_and_excludes_maximized_editors() {
        let screen = RECT {
            left: -1920,
            top: -40,
            right: 0,
            bottom: 1040,
        };
        assert!(covers_display(screen, screen, WS_POPUP));
        assert!(!covers_display(screen, screen, WS_CAPTION | WS_MAXIMIZE));
        assert!(!covers_display(
            RECT {
                bottom: 1000,
                ..screen
            },
            screen,
            WS_POPUP
        ));
        assert!(!covers_display(
            RECT {
                left: 0,
                right: 1920,
                ..screen
            },
            screen,
            WS_POPUP
        ));
        assert!(!covers_display(screen, screen, WS_CHILD));
    }
    #[test]
    fn manual_hide_survives_leaving_fullscreen() {
        let mut r = Resident::default();
        let mut p = Prefs {
            fade_fullscreen: false,
            ..Default::default()
        };
        assert!(r.mode(true, &p));
        assert!(!r.mode(false, &p));
        p.avoid_fullscreen = false;
        assert!(!r.mode(true, &p));
        r.put_away();
        assert!(r.mode(false, &p));
        r.restore();
        assert!(!r.hidden());
    }
    #[test]
    fn game_fades_reversibly_and_respects_existing_settings() {
        let mut p: Prefs =
            serde_json::from_str(r#"{"avoid_fullscreen":true,"opacity":80}"#).unwrap();
        let mut r = Resident::default();
        assert!(!r.mode(true, &p) && r.quiet());
        let mut alpha = (255, 255);
        for _ in 0..8 {
            let next = r.fade();
            assert!(next.0 < alpha.0 && next.1 < alpha.1);
            alpha = next;
        }
        assert_eq!(r.delay(), Some(500));
        assert_eq!(r.fade(), (87, 143));
        assert!(!r.mode(false, &p) && !r.quiet());
        for _ in 0..8 {
            r.fade();
        }
        assert_eq!(r.delay(), None);
        assert_eq!(r.fade(), (255, 255));
        assert_eq!(p.opacity, 80);
        p.avoid_fullscreen = false;
        assert!(!r.mode(true, &p) && !r.quiet());
        p.game = true;
        assert!(!r.mode(false, &p) && r.quiet());
        assert!(!serde_json::to_string(&p).unwrap().contains("game"));
    }
    #[test]
    fn no_stale_or_unrequested_counters_in_tray() {
        let lines = ["Codex 快照".into(), "7 天 余 46% · 72:00:00".into()];
        let rows = [bridge::TaskRow {
            name: "渲染优化".into(),
            state: "进行中",
            elapsed_secs: None,
            tokens: None,
        }];
        let s = hint("任务进行中", &lines, &rows, &Prefs::default(), true);
        assert!(s.contains("渲染优化"));
        assert!(s.contains("周 46%") && s.contains("左击恢复") && !s.contains("5小时"));
        let safe = hint(
            "任务进行中",
            &lines,
            &rows,
            &Prefs {
                private: true,
                ..Prefs::default()
            },
            false,
        );
        assert!(!safe.contains('%') && safe.contains("隐私模式") && !safe.contains("渲染优化"));
        let p = Prefs {
            show_quota: false,
            show_task: false,
            ..Prefs::default()
        };
        assert_eq!(
            hint("任务进行中", &lines, &rows, &p, false),
            "小珑\n左击查看用量 · 右击设置"
        );
    }
    #[test]
    fn reduced_motion_keeps_drag_fast() {
        assert!(cadence(Pose::Idle, true, false) > cadence(Pose::Idle, false, false));
        assert_eq!(cadence(Pose::Drag, true, true), 25);
        for (pose, _) in crate::art::DEMO {
            assert!(cadence(pose, true, false) >= 67);
        }
        assert_eq!(alpha(40, true), 255);
        assert_eq!(alpha(60, false), 153);
        assert_eq!(alpha(0, false), 102);
    }
}
