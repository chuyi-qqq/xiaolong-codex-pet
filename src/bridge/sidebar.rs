//! Read-only corroboration for already known, unfinished local turns.
use super::{rollout, tasks, wire::fingerprint, Core, Model, Mood, Turn};
use std::collections::HashMap;
use std::sync::{mpsc, Arc, Weak};
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::HWND,
    System::{Com::*, Variant::VARIANT},
    UI::Accessibility::*,
};
use windows_core::Result;
use windows_sys::Win32::UI::WindowsAndMessaging::{EnumWindows, IsIconic};

// Same Store identity and process checks as the launch watcher. No screenshots.
fn desktop_windows() -> Vec<HWND> {
    unsafe extern "system" fn check(
        hwnd: windows_sys::Win32::Foundation::HWND,
        data: isize,
    ) -> i32 {
        if crate::launch::desktop_process(hwnd).is_some() {
            let out = &mut *(data as *mut Vec<HWND>);
            out.push(HWND(hwnd));
            return (out.len() < 2) as i32;
        }
        1
    }
    let mut out = Vec::new();
    unsafe {
        EnumWindows(Some(check), std::ptr::addr_of_mut!(out) as isize);
    }
    out
}
unsafe fn automation() -> Result<IUIAutomation2> {
    let client: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
    client.SetConnectionTimeout(500)?;
    client.SetTransactionTimeout(700)?;
    Ok(client)
}

const PERIOD: Duration = Duration::from_secs(8);

pub(super) fn key(title: &str) -> Option<u64> {
    // Never match on the shortened display label.
    tasks::safe_label(title).map(|_| fingerprint(title.trim()))
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Mark {
    Working,
    Background,
    Clear,
}

type Rows = HashMap<u64, Option<Mark>>;

fn insert(rows: &mut Rows, name: u64, mark: Option<Mark>) {
    rows.entry(name).and_modify(|v| *v = None).or_insert(mark);
}

fn status(text: &str) -> Option<Mark> {
    match text.trim().trim_end_matches(['.', '…']) {
        "正在处理" | "正在运行" | "进行中" | "Working" | "Running" | "In progress" => {
            Some(Mark::Working)
        }
        _ => None,
    }
}

unsafe fn row_mark(row: &IUIAutomationElement) -> Result<Option<Mark>> {
    let children = row.GetCachedChildren()?;
    let mut actions = 0;
    let mut mark = None;
    for i in 0..children.Length()? {
        let child = children.GetElement(i)?;
        let role = child.CachedAriaRole()?.to_string();
        match role.as_str() {
            "status" if mark.is_none() && !child.CachedIsOffscreen()?.as_bool() => {
                mark = status(&child.CachedName()?.to_string());
                if mark.is_none() {
                    return Ok(None);
                }
            }
            "button" => actions += 1,
            _ => return Ok(None),
        }
    }
    // A missing child tree or an unfamiliar row is never evidence of idleness.
    Ok(if actions == 2 {
        Some(mark.unwrap_or(Mark::Clear))
    } else {
        None
    })
}

unsafe fn scan(client: &IUIAutomation2) -> Result<Rows> {
    let mut rows = Rows::new();
    let handles = desktop_windows();
    let &[hwnd] = handles.as_slice() else {
        return Ok(rows);
    };
    let minimized = IsIconic(hwnd.0) != 0;
    let root = client.ElementFromHandle(hwnd)?;
    let nav =
        client.CreatePropertyCondition(UIA_AriaRolePropertyId, &VARIANT::from("navigation"))?;
    let side = client.CreatePropertyConditionEx(
        UIA_ClassNamePropertyId,
        &VARIANT::from("sidebar-foreground"),
        PropertyConditionFlags_MatchSubstring,
    )?;
    let bar = root.FindFirst(
        TreeScope_Descendants,
        &client.CreateAndCondition(&nav, &side)?,
    )?;
    if bar.CurrentIsOffscreen()?.as_bool() {
        return Ok(rows);
    }
    let buttons = client.CreatePropertyConditionEx(
        UIA_ClassNamePropertyId,
        &VARIANT::from("app-action-sidebar-thread-selected"),
        PropertyConditionFlags_MatchSubstring,
    )?;
    let cache = client.CreateCacheRequest()?;
    cache.SetTreeScope(TreeScope(TreeScope_Element.0 | TreeScope_Children.0))?;
    for p in [
        UIA_ClassNamePropertyId,
        UIA_NamePropertyId,
        UIA_AriaRolePropertyId,
        UIA_IsOffscreenPropertyId,
    ] {
        cache.AddProperty(p)?;
    }
    let list = bar.FindAllBuildCache(TreeScope_Descendants, &buttons, &cache)?;
    if list.Length()? > 512 {
        return Ok(Rows::new());
    }
    for j in 0..list.Length()? {
        let row = list.GetElement(j)?;
        let class = row.CachedClassName()?.to_string();
        if row.CachedIsOffscreen()?.as_bool()
            || row.CachedAriaRole()? != "button"
            || !class.split_ascii_whitespace().any(|s| s == "sidebar-item")
        {
            continue;
        }
        if let Some(name) = key(&row.CachedName()?.to_string()) {
            let mark = match row_mark(&row).ok().flatten() {
                Some(Mark::Working) if minimized => Some(Mark::Background),
                other => other,
            };
            insert(&mut rows, name, mark);
        }
    }
    if (IsIconic(hwnd.0) != 0) != minimized || crate::launch::desktop_process(hwnd.0).is_none() {
        rows.clear()
    }
    Ok(rows)
}
// UI Automation has no turn ID or success marker. Require the same unique row
// to go from busy to intact-but-clear twice. A missing row breaks that sequence.
#[derive(Default, Clone, Copy, Debug)]
pub(super) enum Evidence {
    #[default]
    None,
    Seen {
        title: u64,
        live: Option<Instant>,
        minimized: bool,
        clear: Option<Instant>,
    },
    Idle {
        previous: Instant,
    },
}

impl Evidence {
    pub(super) fn running(self) -> bool {
        matches!(self, Self::Seen {live:Some(seen), ..} if seen.elapsed() < PERIOD * 3)
    }

    pub(super) fn confirmed(self) -> bool {
        // A minimized renderer can freeze on a stale spinner. Its presence must
        // never veto a final reply recorded for the matching turn.
        self.running()
            && matches!(
                self,
                Self::Seen {
                    clear: None,
                    minimized: false,
                    ..
                }
            )
    }

    pub(super) fn idle(self) -> bool {
        matches!(self, Self::Idle { .. })
    }

    pub(super) fn local_change(self, displayed: Instant) -> Instant {
        match self {
            Self::Idle { previous } => previous,
            _ => displayed,
        }
    }

    pub(super) fn progress(&mut self) {
        if let Self::Seen { clear, .. } = self {
            *clear = None;
        }
    }
}

impl Turn {
    fn sample_sidebar(&mut self, signal: Option<(u64, Mark)>, started: Instant) {
        if self.resolved || (!self.active() && !self.side.idle()) || self.change > started {
            return;
        }
        if let Some((title, state @ (Mark::Working | Mark::Background))) = signal {
            if let Evidence::Idle { previous } = self.side {
                self.change = previous;
                self.mood = Mood::Working;
            }
            self.side = Evidence::Seen {
                title,
                live: Some(started),
                minimized: state == Mark::Background,
                clear: None,
            };
            return;
        }
        let Evidence::Seen {
            title, live, clear, ..
        } = &mut self.side
        else {
            return;
        };
        if signal != Some((*title, Mark::Clear)) || self.mood == Mood::Approval {
            // Preserve the prior row identity across a collapsed sidebar, but
            // never let a hidden or ambiguous row count as either observation.
            *live = None;
            *clear = None;
        } else if clear.is_some_and(|at| started.saturating_duration_since(at) < PERIOD * 2) {
            self.side = Evidence::Idle {
                previous: self.change,
            };
            self.change = started;
            self.mood = Mood::Unknown;
        } else {
            *clear = Some(started);
        }
    }
}

impl Model {
    fn candidates(&self) -> Vec<(u64, u64)> {
        if !(self.local_enabled && self.titles_enabled && self.sidebar_enabled) {
            return Vec::new();
        }
        self.turns
            .iter()
            .filter_map(|t| {
                let session = t.session?;
                (self.tracked.contains(&t.id)
                    && t.lost.is_none()
                    && (t.active() || (t.side.idle() && t.change.elapsed() < PERIOD * 4))
                    && !self.turns.iter().any(|n| {
                        n.session == Some(session)
                            && n.id != t.id
                            && (n.active() || n.change > t.change)
                    }))
                .then_some((session, t.id))
            })
            .collect()
    }

    pub(super) fn reset_sidebar(&mut self) {
        self.sidebar_epoch = self.sidebar_epoch.wrapping_add(1);
        for t in &mut self.turns {
            if !t.side.idle() {
                t.side = Evidence::None;
            }
        }
    }

    fn accept(
        &mut self,
        candidates: &[(u64, u64)],
        rows: Rows,
        keys: HashMap<u64, Option<u64>>,
        started: Instant,
    ) {
        let valid = self.candidates();
        for &(session, turn) in candidates {
            if !valid.contains(&(session, turn)) {
                continue;
            }
            let signal = rows.iter().find_map(|(&key, &mark)| {
                (keys.get(&key) == Some(&Some(session))).then_some((key, mark?))
            });
            if let Some(t) = self.turns.iter_mut().find(|t| t.id == turn) {
                t.sample_sidebar(signal, started);
            }
        }
    }
}

// No UI Automation calls on the GUI, hook or file-monitor threads. Bound the
// queue and discard late results, including scans crossing a privacy change.
#[derive(Default)]
pub(super) struct Monitor {
    last: Option<Instant>,
    tx: Option<mpsc::SyncSender<u64>>,
}

impl Monitor {
    pub(super) fn poll(&mut self, core: &Arc<Core>) {
        if self.last.is_some_and(|t| t.elapsed() < PERIOD) {
            return;
        }
        let epoch = {
            let m = core.model();
            if m.candidates().is_empty() {
                self.tx = None;
                return;
            }
            m.sidebar_epoch
        };
        self.last = Some(Instant::now());
        if self.tx.is_none() {
            let (tx, rx) = mpsc::sync_channel(1);
            let weak = Arc::downgrade(core);
            if std::thread::Builder::new()
                .spawn(move || worker(weak, rx))
                .is_err()
            {
                return;
            }
            self.tx = Some(tx);
        }
        if let Some(tx) = &self.tx {
            if matches!(tx.try_send(epoch), Err(mpsc::TrySendError::Disconnected(_))) {
                self.tx = None
            }
        }
    }
}

fn worker(weak: Weak<Core>, rx: mpsc::Receiver<u64>) {
    unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return;
        }
        if let Ok(client) = automation() {
            for epoch in rx {
                let started = Instant::now();
                let candidates = {
                    let Some(core) = weak.upgrade() else { break };
                    let m = core.model();
                    if m.sidebar_epoch != epoch {
                        continue;
                    }
                    m.candidates()
                };
                if candidates.is_empty() {
                    continue;
                }
                let keys = rollout::sidebar_keys().unwrap_or_default();
                let rows = if keys.is_empty() {
                    Rows::new()
                } else {
                    scan(&client).unwrap_or_default()
                };
                let Some(core) = weak.upgrade() else { break };
                let mut m = core.model();
                if m.sidebar_epoch == epoch && started.elapsed() < PERIOD {
                    m.accept(&candidates, rows, keys, started);
                }
            }
        }
        CoUninitialize();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    fn now() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }
    fn event(mood: Mood, age: u64) -> rollout::Activity {
        rollout::Activity {
            session: 9,
            turn: 2,
            root: 2,
            child: false,
            stamp: now() - age,
            started_at: None,
            reported: None,
            mood,
        }
    }
    fn task() -> Model {
        let mut m = Model {
            local_enabled: true,
            titles_enabled: true,
            sidebar_enabled: true,
            ..Default::default()
        };
        m.track(&[2]);
        m.observe(event(Mood::Working, 120));
        m
    }
    fn sample(m: &mut Model, mark: Option<Mark>) {
        let rows = mark.into_iter().map(|v| (7, Some(v))).collect();
        m.accept(
            &[(9, 2)],
            rows,
            HashMap::from([(7, Some(9))]),
            Instant::now(),
        );
    }

    fn background(ended: bool, age: u64) -> rollout::background::Signal {
        rollout::background::Signal {
            session: 9,
            turn: 2,
            stamp: now() - age,
            ended,
        }
    }

    #[test]
    fn minimized_spinner_does_not_override_an_explicit_final_answer() {
        let mut m = task();
        sample(&mut m, Some(Mark::Background));
        assert_eq!(m.snapshot().tasks[0].state, "运行中");
        m.reconcile(&[(2, now() - 20)]);
        assert_eq!(m.snapshot().task, "已回复");
        assert_eq!(m.snapshot().active, 0);
    }

    #[test]
    fn background_progress_recovers_a_quiet_turn_without_any_sidebar() {
        let mut m = task();
        let start = Instant::now() - Duration::from_secs(7200);
        m.turns[0].change = start;
        m.turns[0].started = Some(start);
        assert_eq!(m.snapshot().active, 0);
        m.desktop_signal(background(false, 40));
        assert_eq!(m.snapshot().active, 1);
        assert_eq!(m.turns[0].started, Some(start));
        m.desktop_signal(background(true, 75));
        assert_eq!(m.snapshot().active, 1);
        m.desktop_signal(background(true, 20));
        assert_eq!(m.snapshot().task, "本轮已结束");
        assert_eq!(m.snapshot().active, 0);
        let changed = m.turns[0].change;
        m.desktop_signal(background(true, 20));
        assert_eq!(m.turns[0].change, changed);
        m.desktop_signal(background(false, 1));
        assert_eq!(m.snapshot().active, 1);
    }

    #[test]
    fn desktop_notification_beats_stale_spinner_but_not_formal_outcomes() {
        for outcome in [Mood::Error, Mood::Interrupted, Mood::Done] {
            let mut m = task();
            sample(&mut m, Some(Mark::Background));
            m.desktop_signal(background(true, 10));
            assert_eq!(m.snapshot().tasks[0].state, "已结束");
            assert_ne!(m.snapshot().mood, Mood::Done);
            m.observe(event(outcome, 1));
            m.desktop_signal(background(false, 0));
            assert_eq!(m.snapshot().mood, outcome);
        }
    }

    #[test]
    fn never_close_another_turn_or_override_privacy_or_approval() {
        let mut m = task();
        let s = background(true, 5);
        m.desktop_signal(rollout::background::Signal { session: 10, ..s });
        m.desktop_signal(rollout::background::Signal { turn: 3, ..s });
        m.desktop_signal(rollout::background::Signal {
            stamp: now() + 100,
            ..s
        });
        assert_eq!(m.snapshot().active, 1);
        m.titles_enabled = false;
        m.desktop_signal(s);
        assert_eq!(m.snapshot().active, 1);
        m.titles_enabled = true;
        m.turns[0].mood = Mood::Approval;
        m.desktop_signal(s);
        assert_eq!(m.snapshot().mood, Mood::Approval);
    }

    #[test]
    fn spinner_renews_a_quiet_turn_without_changing_the_clock() {
        let mut m = task();
        m.turns[0].change = Instant::now() - Duration::from_secs(4000);
        let prior = m.turns[0].change;
        assert_eq!(m.snapshot().active, 0);
        sample(&mut m, Some(Mark::Working));
        assert_eq!(m.snapshot().active, 1);
        assert_eq!(m.snapshot().tasks[0].state, "运行中");
        assert_eq!(m.turns[0].change, prior);
        sample(&mut m, None);
        assert_eq!(m.snapshot().active, 0);
        assert_eq!(m.snapshot().tasks[0].state, "待核实");
    }

    #[test]
    fn visible_transition_is_provisional_and_scoped_to_one_turn() {
        let mut m = task();
        m.observe(rollout::Activity {
            session: 10,
            turn: 3,
            root: 3,
            ..event(Mood::Working, 30)
        });
        m.track(&[2, 3]);
        sample(&mut m, Some(Mark::Working));
        sample(&mut m, Some(Mark::Clear));
        assert_eq!(m.snapshot().active, 2);
        sample(&mut m, Some(Mark::Clear));
        assert_eq!(m.snapshot().active, 1);
        assert_eq!(m.snapshot().tasks[1].state, "侧栏空闲");
        m.observe(event(Mood::Interrupted, 0));
        assert_eq!(m.snapshot().tasks[1].state, "中断");
        sample(&mut m, Some(Mark::Working));
        assert_eq!(m.snapshot().active, 1);
    }

    #[test]
    fn clear_requires_previous_spinner_continuity_and_no_later_work() {
        for gap in [0, 1, 2, 3, 4, 5] {
            let mut m = task();
            if gap != 0 {
                sample(&mut m, Some(Mark::Working))
            }
            sample(&mut m, Some(Mark::Clear));
            match gap {
                1 => sample(&mut m, None),
                2 => m.observe(event(Mood::Working, 2)),
                3 => m.turns[0].sample_sidebar(Some((8, Mark::Clear)), Instant::now()),
                4 => m.reset_sidebar(),
                5 => m.track(&[]),
                _ => (),
            }
            m.track(&[2]);
            sample(&mut m, Some(Mark::Clear));
            assert_eq!(m.snapshot().active, 1);
        }
    }

    #[test]
    fn hidden_rows_require_two_new_visible_checks_and_can_resume() {
        let mut m = task();
        for mark in [
            Some(Mark::Working),
            Some(Mark::Clear),
            None,
            None,
            Some(Mark::Clear),
        ] {
            sample(&mut m, mark);
            assert_eq!(m.snapshot().active, 1);
        }
        sample(&mut m, Some(Mark::Clear));
        assert_eq!(m.snapshot().task, "侧栏空闲");
        sample(&mut m, Some(Mark::Working));
        assert_eq!(m.snapshot().active, 1);
        assert_eq!(m.snapshot().tasks[0].state, "运行中");
    }

    #[test]
    fn a_confirmed_result_wins_and_an_idle_turn_can_resume() {
        for signal in [Mood::Working, Mood::Done, Mood::Error, Mood::Interrupted] {
            let mut m = task();
            for mark in [Mark::Working, Mark::Clear, Mark::Clear] {
                sample(&mut m, Some(mark))
            }
            assert_eq!(m.snapshot().task, "侧栏空闲");
            assert_eq!(m.snapshot().active, 0);
            m.observe(event(signal, 0));
            assert_eq!(m.snapshot().mood, signal);
            assert_eq!(m.snapshot().active, usize::from(signal == Mood::Working));
        }
    }

    #[test]
    fn spinner_holds_a_reply_until_the_row_clears() {
        let mut m = task();
        let reply = [(2, now() - 14)];
        sample(&mut m, Some(Mark::Working));
        m.reconcile(&reply);
        assert_eq!(m.snapshot().active, 1);
        sample(&mut m, Some(Mark::Clear));
        sample(&mut m, Some(Mark::Clear));
        m.reconcile(&reply);
        assert_eq!(m.snapshot().task, "已回复");
        m.observe(event(Mood::Done, 0));
        assert_eq!(m.snapshot().task, "任务已完成");
    }

    #[test]
    fn ambiguous_names_status_changes_and_privacy_fail_closed() {
        assert_eq!(status("正在处理"), Some(Mark::Working));
        assert_eq!(status("Working…"), Some(Mark::Working));
        assert_eq!(status("Needs approval"), None);
        assert_eq!(key("a@b"), None);
        assert_ne!(
            key(&format!("{}甲", "一".repeat(26))),
            key(&format!("{}乙", "一".repeat(26)))
        );
        let mut m = task();
        let targets = m.candidates();
        let mut rows = Rows::new();
        insert(&mut rows, 7, Some(Mark::Working));
        m.accept(
            &targets,
            rows.clone(),
            HashMap::from([(7, None)]),
            Instant::now(),
        );
        assert!(!m.turns[0].side.running());
        insert(&mut rows, 7, Some(Mark::Working));
        m.accept(
            &targets,
            rows,
            HashMap::from([(7, Some(9))]),
            Instant::now(),
        );
        assert!(!m.turns[0].side.running());
        for (local, titles, enabled) in [
            (false, true, true),
            (true, false, true),
            (true, true, false),
        ] {
            m.local_enabled = local;
            m.titles_enabled = titles;
            m.sidebar_enabled = enabled;
            assert!(m.candidates().is_empty());
            sample(&mut m, Some(Mark::Working));
            assert!(!m.turns[0].side.running());
        }
    }

    #[test]
    fn a_clear_row_cannot_dismiss_an_approval_or_a_new_turn() {
        let mut m = task();
        m.turns[0].mood = Mood::Approval;
        for mark in [Mark::Working, Mark::Clear, Mark::Clear] {
            sample(&mut m, Some(mark))
        }
        assert_eq!(m.snapshot().mood, Mood::Approval);
        m.observe(rollout::Activity {
            turn: 3,
            root: 3,
            ..event(Mood::Working, 1)
        });
        m.track(&[3]);
        sample(&mut m, Some(Mark::Working));
        assert!(!m.turns[0].side.running());
        assert_eq!(m.snapshot().active, 1);
    }
}
