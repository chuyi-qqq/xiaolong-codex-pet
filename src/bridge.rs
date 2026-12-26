use crate::language::tr;
mod quota;
mod rollout;
mod sidebar;
mod tasks;
pub use tasks::TaskRow;
mod usage;
mod wire;

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::{mpsc, Arc, Mutex, Weak};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{
    GetLastError, ERROR_OPERATION_ABORTED, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND};
use windows_sys::Win32::System::Pipes::*;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::System::IO::CancelSynchronousIo;
use wire::{Event, Outcome, Packet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mood {
    Idle,
    Thinking,
    Working,
    Approval,
    Done,
    Interrupted,
    Error,
    Unknown,
}

pub struct Snapshot {
    pub mood: Mood,
    pub active: usize,
    pub elapsed_secs: Option<u64>,
    pub tasks: Vec<TaskRow>,
    pub task: String,
    pub tokens: Option<u64>,
    pub token_source: &'static str,
    pub usage: Usage,
    pub lines: Vec<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    pub week: Option<u64>,
    pub turn: Option<u64>,
    pub last: Option<u64>,
    pub input: Option<u64>,
    pub cached: Option<u64>,
    pub output_60s: Option<u64>,
    pub output: Option<u64>,
    pub reasoning: Option<u64>,
}

const QUIET_SECS: u64 = 15 * 60;
const SILENCE_LIMIT: u64 = 60 * 60;
const TOOL_WAIT_LIMIT: u64 = 24 * 60 * 60;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Fallback {
    Reply,
    Notice,
}

struct Turn {
    id: u64,
    change: Instant,
    started: Option<Instant>,
    mood: Mood,
    local: bool,
    lost: Option<Instant>,
    fallback: Option<Fallback>,
    side: sidebar::Evidence,
    // Only the local lifecycle event can distinguish a successful terminal result
    // from a Stop hook or a failed (and possibly retried) model request.
    resolved: bool,
    session: Option<u64>,
    root: Option<u64>,
}

impl Turn {
    fn active(&self) -> bool {
        matches!(self.mood, Mood::Approval | Mood::Working | Mood::Thinking)
    }

    fn label(&self) -> &'static str {
        let age = self.change.elapsed().as_secs();
        if age >= 1800 {
            return "暂无任务";
        }
        if self.side.idle() {
            return "侧栏空闲";
        }
        if self.fallback == Some(Fallback::Notice) {
            return "本轮已结束";
        }
        if self.fallback.is_some() {
            return "已回复";
        }
        match self.mood {
            Mood::Done if self.resolved => "任务已完成",
            Mood::Done => "本轮已结束",
            Mood::Interrupted => "已中断",
            Mood::Error if self.resolved => "任务失败",
            Mood::Error if age < 5 => "请求异常",
            _ => "状态待确认",
        }
    }
}

#[derive(Default)]
struct Model {
    turns: VecDeque<Turn>,
    children: VecDeque<rollout::Activity>,
    titles_enabled: bool,
    sidebar_enabled: bool,
    sidebar_epoch: u64,
    titles: Vec<(u64, String)>,
    per_task: Vec<(u64, u64)>,
    // Only unfinished turns still present in readable tails of this desktop run.
    tracked: Vec<u64>,
    tools: Vec<u64>,
    requests: VecDeque<u64>,
    hook_tokens: Option<u64>,
    file_tokens: Option<u64>,
    usage: Usage,
    usage_turn: Option<u64>,
    usage_stamp: Option<u64>,
    local_enabled: bool,
    local_epoch: u64,
    recorded: Option<quota::Limits>,
    listening: bool,
}

impl Model {
    fn track(&mut self, current: &[u64]) {
        // A lost tail or a desktop restart removes corroboration, not the row.
        // A later matching signal restores it without resetting the turn clock.
        for turn in self.turns.iter_mut().filter(|t| t.active()) {
            if current.contains(&turn.id) {
                turn.lost = None;
            } else if self.tracked.contains(&turn.id) {
                turn.lost = Some(Instant::now());
                turn.side = sidebar::Evidence::None;
            }
        }
        self.tracked.clear();
        self.tracked.extend_from_slice(current);
    }

    // The desktop can issue a turn notification without recording its outcome.
    // A later lifecycle row always wins, including cancellation and failure.
    fn desktop_signal(&mut self, s: rollout::background::Signal) {
        if !self.local_enabled
            || !self.titles_enabled
            || !self.sidebar_enabled
            || !self.tracked.contains(&s.turn)
        {
            return;
        }
        let Some(t) = self
            .turns
            .iter_mut()
            .find(|t| t.id == s.turn && t.session == Some(s.session))
        else {
            return;
        };
        if t.resolved
            || t.mood == Mood::Approval
            || t.lost.is_some()
            || !(t.active() || t.side.idle() || t.fallback.is_some())
        {
            return;
        }
        let Some(age) = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| d.as_secs().checked_sub(s.stamp))
        else {
            return;
        };
        let prior = t.side.local_change(t.change).elapsed().as_secs();
        if age > prior || (age == prior && (!s.ended || t.fallback == Some(Fallback::Notice))) {
            return;
        }
        let Some(at) = Instant::now().checked_sub(Duration::from_secs(age)) else {
            return;
        };
        if s.ended {
            self.children.retain(|child| Some(child.root) != t.root);
            t.mood = Mood::Unknown;
            t.side = sidebar::Evidence::None;
            t.fallback = Some(Fallback::Notice);
        } else {
            if t.side.idle() {
                t.side = sidebar::Evidence::None;
            }
            t.side.progress();
            t.mood = Mood::Working;
            t.fallback = None;
        }
        t.change = at;
    }

    fn reconcile(&mut self, replies: &[(u64, u64)]) {
        if replies.is_empty() {
            return;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        for &(id, stamp) in replies {
            self.children.retain(|c| c.turn != id);
            let Some(turn) = self
                .turns
                .iter_mut()
                .find(|t| t.id == id && (t.active() || t.side.idle()))
            else {
                continue;
            };
            if turn.side.confirmed() {
                continue;
            }
            let Some(age) = now.checked_sub(stamp) else {
                continue;
            };
            // A later tool/approval hook is stronger than an earlier final message.
            if turn
                .side
                .local_change(turn.change)
                .elapsed()
                .as_secs()
                .saturating_add(1)
                < age
            {
                continue;
            }
            let Some(at) = Instant::now().checked_sub(Duration::from_secs(age)) else {
                continue;
            };
            turn.fallback = Some(Fallback::Reply);
            turn.side = sidebar::Evidence::None;
            turn.mood = Mood::Unknown;
            turn.change = at;
        }
    }

    fn observe(&mut self, e: rollout::Activity) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let Some(age) = now.checked_sub(e.stamp) else {
            return;
        };
        // A subagent can establish that work is ongoing when the main turn's
        // start is outside the tail. Its end can never finish the main turn.
        if e.child {
            self.children.retain(|c| c.session != e.session);
            if e.mood == Mood::Working
                && (age < QUIET_SECS || self.tracked.contains(&e.turn))
                && !self
                    .turns
                    .iter()
                    .any(|t| t.root == Some(e.root) && (t.resolved || t.mood == Mood::Done))
            {
                self.children.push_front(e);
                self.children.truncate(32);
            }
            return;
        }
        self.children.retain(|c| c.root != e.root);
        if e.mood == Mood::Working {
            if age >= QUIET_SECS && !self.tracked.contains(&e.turn) {
                return;
            }
        } else if age >= 1800
            && !self.turns.iter().any(|t| {
                t.active()
                    && (t.id == e.turn || (e.session_abort() && t.session == Some(e.session)))
            })
        {
            return;
        }
        let Some(mut change) = Instant::now().checked_sub(Duration::from_secs(age)) else {
            return;
        };
        let resolved = e.mood != Mood::Working;
        let started = e
            .started_at
            .and_then(|at| e.stamp.checked_sub(at))
            .and_then(|elapsed| change.checked_sub(Duration::from_secs(elapsed)));
        // An older tail can be rediscovered after a newer turn has already finished.
        if !resolved
            && self.turns.iter().any(|t| {
                t.session == Some(e.session)
                    && t.id != e.turn
                    && t.change > change
                    && t.change.duration_since(change) > Duration::from_secs(1)
            })
        {
            return;
        }
        if let Some(i) = self.turns.iter().position(|t| t.id == e.turn) {
            let prior = &mut self.turns[i];
            prior.session.get_or_insert(e.session);
            prior.root.get_or_insert(e.root);
            if let Some(start) = started {
                prior.started = Some(prior.started.map_or(start, |old| old.min(start)));
            }
            let resume = (prior.fallback.is_some() || prior.side.idle())
                && change.saturating_duration_since(prior.side.local_change(prior.change))
                    >= Duration::from_secs(1);
            if resume && !resolved {
                prior.change = change;
                prior.side = sidebar::Evidence::None;
                prior.mood = Mood::Working;
                prior.fallback = None;
            }
            if !resolved && prior.active() && change > prior.change {
                prior.lost = None;
                prior.side.progress();
                prior.change = change;
            }
            // Tool/approval hooks outrank a delayed start. A final result can still
            // settle a turn whose Stop hook was lost, or correct a provisional Stop.
            if !resolved || (prior.resolved && (prior.mood != Mood::Done || e.mood == Mood::Done)) {
                return;
            }
            if prior.mood == e.mood {
                change = prior.change;
            }
            self.turns.remove(i);
        }
        // A delayed terminal event is scoped to its own turn. Only an unkeyed
        // abort can terminate a different active turn in the same session.
        if !resolved || e.session_abort() {
            self.turns
                .retain(|t| t.session != Some(e.session) || !t.active() || t.change > change);
        }
        self.turns.push_front(Turn {
            id: e.turn,
            started,
            mood: e.mood,
            change,
            local: true,
            lost: None,
            fallback: None,
            side: sidebar::Evidence::None,
            resolved,
            session: Some(e.session),
            root: Some(e.root),
        });
        self.turns.truncate(128);
    }

    fn apply(&mut self, p: Packet) -> bool {
        let mut next = match p.event {
            Event::UserPromptSubmit | Event::PostToolUse => Mood::Thinking,
            Event::PreToolUse => Mood::Working,
            Event::PermissionRequest => Mood::Approval,
            Event::Stop => Mood::Done,
            Event::Interrupt => Mood::Interrupted,
            Event::PostModelRequest => {
                if let (Some(id), Some(count)) = (p.request, p.tokens) {
                    if !self.requests.contains(&id) {
                        self.requests.push_front(id);
                        self.requests.truncate(1024);
                        self.hook_tokens =
                            Some(self.hook_tokens.unwrap_or(0).saturating_add(count));
                    }
                }
                if matches!(p.outcome, Some(Outcome::Completed)) {
                    if let Some(t) = self.turns.iter_mut().find(|t| t.id == p.turn && t.active()) {
                        t.change = Instant::now();
                        t.side.progress();
                        t.lost = None;
                        return false;
                    }
                }
                // Model requests can retry. A completed request is not a completed turn.
                match p.outcome {
                    Some(Outcome::Failed) => Mood::Error,
                    Some(Outcome::Cancelled) => Mood::Unknown,
                    Some(Outcome::Completed)
                        if self.turns.iter().any(|t| {
                            t.id == p.turn
                                && !t.resolved
                                && matches!(t.mood, Mood::Error | Mood::Unknown)
                        }) =>
                    {
                        Mood::Thinking
                    }
                    _ => return false,
                }
            }
        };
        let mut started = (p.event == Event::UserPromptSubmit).then(Instant::now);
        let mut session = p.session;
        let mut root = None;
        if let Some(i) = self.turns.iter().position(|t| t.id == p.turn) {
            let last = &self.turns[i];
            // Background hooks may finish out of order.
            if last.resolved
                || (last.mood == Mood::Done
                    && !matches!(p.event, Event::Interrupt | Event::PostModelRequest))
                || (p.event == Event::UserPromptSubmit && !last.local)
                || (last.mood == Mood::Approval
                    && matches!(next, Mood::Working | Mood::Error | Mood::Unknown))
            {
                return false;
            }
            if next == Mood::Done && matches!(last.mood, Mood::Error | Mood::Unknown) {
                next = Mood::Unknown;
            }
            started = last.started.or(started);
            session = last.session.or(session);
            root = last.root;
            self.turns.remove(i);
        }
        if matches!(p.event, Event::UserPromptSubmit) && session.is_some() {
            self.turns.retain(|t| t.session != session || !t.active());
        }
        self.turns.push_front(Turn {
            id: p.turn,
            started,
            change: Instant::now(),
            mood: next,
            local: false,
            lost: None,
            fallback: None,
            side: sidebar::Evidence::None,
            resolved: next == Mood::Interrupted,
            session,
            root,
        });
        self.turns.truncate(128);
        next == Mood::Done
    }

    fn live(&self, t: &Turn) -> bool {
        t.active()
            && t.lost.is_none()
            && (t.side.running()
                || self.fresh(t.id, t.change.elapsed().as_secs(), t.mood == Mood::Approval))
    }

    fn limit(&self, id: u64, approval: bool) -> u64 {
        if !self.tracked.contains(&id) {
            QUIET_SECS
        } else if approval || self.tools.contains(&id) {
            TOOL_WAIT_LIMIT
        } else {
            SILENCE_LIMIT
        }
    }

    fn fresh(&self, id: u64, age: u64, approval: bool) -> bool {
        age < self.limit(id, approval)
    }

    fn uncertain(&self, t: &Turn) -> bool {
        if !t.active() || self.live(t) {
            return false;
        }
        let elapsed = t.lost.map_or_else(
            || {
                t.change
                    .elapsed()
                    .as_secs()
                    .saturating_sub(self.limit(t.id, t.mood == Mood::Approval))
            },
            |at| at.elapsed().as_secs(),
        );
        elapsed < 1800
    }

    fn visible(&self) -> impl Iterator<Item = &Turn> {
        self.turns.iter().filter(|t| self.live(t))
    }
    // Keep finished turns separate from the live count and exclude superseded
    // turns in the same session, even when a late Stop arrives out of order.
    fn roster(&self) -> (Vec<&Turn>, usize) {
        let mut items: Vec<_> = self.visible().collect();
        items.sort_unstable_by_key(|t| (t.mood != Mood::Approval, t.session.unwrap_or(t.id), t.id));
        let active = items.len();
        let mut recent: Vec<&Turn> = Vec::new();
        for t in &self.turns {
            if t.active() || t.change.elapsed().as_secs() >= if active == 0 { 1800 } else { 12 } {
                continue;
            }
            if let Some(key) = t.session {
                if items.iter().any(|live| live.session == Some(key)) {
                    continue;
                }
                if let Some(i) = recent.iter().position(|r| r.session == Some(key)) {
                    if recent[i].change >= t.change {
                        continue;
                    }
                    recent.remove(i);
                }
            }
            recent.push(t);
            recent.sort_unstable_by_key(|r| std::cmp::Reverse(r.change));
            recent.truncate(2);
        }
        if active == 0 {
            if recent
                .get(1)
                .is_some_and(|t| t.change.elapsed().as_secs() >= 12)
            {
                recent.truncate(1);
            }
            if recent
                .first()
                .is_some_and(|r| self.turns.iter().any(|t| t.change > r.change))
            {
                recent.clear();
            }
        }
        items.truncate(4);
        // Loss of corroboration is not a completion. Keep the identity visible
        // without counting an uncertain turn or summing its tokens as active.
        for t in self.turns.iter().filter(|t| self.uncertain(t)) {
            if items.len() == 4 {
                break;
            }
            if !items
                .iter()
                .any(|other| other.session.is_some() && other.session == t.session)
            {
                items.push(t);
            }
        }
        items.extend(recent);
        (items, active.saturating_sub(4))
    }
    fn names_needed(&self) -> Vec<u64> {
        if !self.titles_enabled || !self.local_enabled {
            return Vec::new();
        }
        let mut ids: Vec<_> = self.roster().0.iter().filter_map(|t| t.session).collect();
        ids.sort_unstable();
        ids.dedup();
        ids
    }
    fn task_rows(&self) -> Vec<TaskRow> {
        let (items, extra) = self.roster();
        let mut rows: Vec<_> = items
            .iter()
            .map(|t| {
                let named = if self.titles_enabled && self.local_enabled {
                    self.titles
                        .iter()
                        .find(|(key, _)| Some(*key) == t.session)
                        .map(|(_, v)| v.clone())
                } else {
                    None
                };
                let code = (t.session.unwrap_or(t.id) % 10000) as u16;
                TaskRow {
                    elapsed_secs: t.started.filter(|_| !t.active() || self.live(t)).map(|at| {
                        if t.active() {
                            at.elapsed()
                        } else {
                            t.change.saturating_duration_since(at)
                        }
                        .as_secs()
                    }),
                    name: named.unwrap_or_else(|| tr_format!("任务 {code:04}", "Task {code:04}")),
                    state: match t.mood {
                        _ if t.side.idle() => "侧栏空闲",
                        _ if t.fallback == Some(Fallback::Notice) => "已结束",
                        _ if t.fallback.is_some() => "已回复",
                        Mood::Thinking | Mood::Working if t.side.running() => "运行中",
                        _ if t.active() && !self.live(t) => "待核实",
                        Mood::Thinking | Mood::Working
                            if t.change.elapsed().as_secs() >= QUIET_SECS =>
                        {
                            "跟踪中"
                        }
                        Mood::Approval => "等确认",
                        Mood::Thinking => "思考中",
                        Mood::Working => "进行中",
                        Mood::Done if t.resolved => "已完成",
                        Mood::Done => "已结束",
                        Mood::Interrupted => "中断",
                        Mood::Error if t.resolved => "失败",
                        Mood::Error if t.label() == "请求异常" => "异常",
                        _ => "待核实",
                    },
                    tokens: self
                        .per_task
                        .iter()
                        .find(|(id, _)| *id == t.id)
                        .map(|(_, v)| *v),
                }
            })
            .collect();
        // Put disambiguation before long names so it survives ellipsis and approval reordering.
        let keys: Vec<String> = rows
            .iter()
            .map(|r| r.name.chars().take(7).collect())
            .collect();
        for (i, row) in rows.iter_mut().enumerate() {
            if keys
                .iter()
                .enumerate()
                .any(|(j, key)| i != j && key == &keys[i])
            {
                let identity = |j: usize| (items[j].session.unwrap_or(items[j].id), items[j].id);
                let index = (0..keys.len())
                    .filter(|&j| keys[i] == keys[j] && identity(j) < identity(i))
                    .count()
                    + 1;
                row.name = format!("{index} · {}", row.name);
            }
        }
        if extra > 0 {
            rows.push(TaskRow {
                name: if extra == 1 {
                    crate::language::tr("另有 1 个任务", "1 more task").into()
                } else {
                    tr_format!("另有 {} 个任务", "{} more tasks", extra)
                },
                elapsed_secs: None,
                state: "活跃",
                tokens: None,
            })
        }
        rows
    }
    fn snapshot(&self) -> Snapshot {
        let mut active = 0;
        let mut pending = false;
        let mut quiet = false;
        let mut mood = Mood::Idle;
        for t in &self.turns {
            let age = t.change.elapsed().as_secs();
            if t.active() {
                if self.live(t) {
                    quiet |= age >= QUIET_SECS && !t.side.running();
                    if active == 0 || t.mood == Mood::Approval {
                        mood = t.mood;
                    }
                    active += 1;
                } else {
                    pending |= self.uncertain(t);
                }
            } else if age < 5 && mood == Mood::Idle {
                mood = t.mood;
            }
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let latest = self.turns.iter().max_by_key(|t| t.change);
        let assisting = active == 0
            && self.children.iter().any(|c| {
                let age = now.saturating_sub(c.stamp);
                self.fresh(c.turn, age, false)
                    && latest.is_none_or(|t| t.change.elapsed().as_secs() > age + 1)
            });
        if assisting {
            mood = Mood::Working;
            active = 1;
        }
        if pending && mood == Mood::Idle {
            mood = Mood::Unknown;
        }
        let task = match mood {
            Mood::Approval => "等待确认",
            _ if assisting => "协作处理中",
            _ if active > 1 => "多任务进行中",
            _ if quiet => "跟踪中",
            Mood::Unknown if pending => "状态待确认",
            Mood::Thinking => "正在思考",
            Mood::Working => "任务进行中",
            _ if latest.is_none_or(|t| t.change.elapsed().as_secs() >= 1800)
                && self
                    .usage_stamp
                    .is_some_and(|s| now.checked_sub(s).is_some_and(|age| age < 60)) =>
            {
                "状态待确认"
            }
            _ => latest.map_or("暂无任务", Turn::label),
        }
        .to_owned();
        let (token_source, tokens) = if self.hook_tokens.is_some() {
            ("本次运行", self.hook_tokens)
        } else if self.file_tokens.is_some() {
            ("最近会话", self.file_tokens)
        } else {
            ("本次运行", None)
        };
        let lines = self
            .recorded
            .as_ref()
            .and_then(quota::Limits::lines)
            .unwrap_or_else(|| {
                let source = if tokens.is_some() {
                    token_source
                } else {
                    "暂无数据"
                };
                let info = if !self.local_enabled {
                    tr("已关闭本地读取", "Local reading is off")
                } else {
                    tr("等候 Codex 更新用量", "Waiting for Codex to update usage")
                };
                vec![
                    format!("本地估算 · {source}"),
                    tokens
                        .map(|n| {
                            let mut digits = n.to_string();
                            for i in (1..digits.len()).rev().skip(2).step_by(3) {
                                digits.insert(i, ',');
                            }
                            format!("{digits} Token")
                        })
                        .unwrap_or_else(|| {
                            if self.listening {
                                tr("暂无近期用量记录", "No recent usage").into()
                            } else {
                                tr("尚未收到用量记录", "No usage yet").into()
                            }
                        }),
                    info.into(),
                ]
            });
        let mut usage = self.usage;
        let current = self.visible().next().filter(|_| active == 1);
        usage.turn = current.and_then(|t| {
            self.per_task
                .iter()
                .find(|(id, _)| *id == t.id)
                .map(|(_, n)| *n)
                .or_else(|| usage.turn.filter(|_| Some(t.id) == self.usage_turn))
        });
        Snapshot {
            elapsed_secs: current
                .and_then(|t| t.started)
                .map(|at| at.elapsed().as_secs()),
            mood,
            active,
            tasks: if assisting {
                Vec::new()
            } else {
                self.task_rows()
            },
            task,
            tokens,
            token_source,
            usage,
            lines,
        }
    }
}

struct Core {
    model: Mutex<Model>,
    refresh: mpsc::SyncSender<bool>,
}

impl Core {
    fn model(&self) -> std::sync::MutexGuard<'_, Model> {
        self.model.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Bridge {
    core: Arc<Core>,
    readers: Vec<JoinHandle<()>>,
}

impl Bridge {
    pub fn start(_data_dir: PathBuf, local_enabled: bool) -> Self {
        Self::new(None, local_enabled)
    }

    fn new(test: Option<u32>, local_enabled: bool) -> Self {
        let (refresh, rx) = mpsc::sync_channel(1);
        let core = Arc::new(Core {
            model: Mutex::default(),
            refresh,
        });
        let readers = listeners(&core, test);
        core.model().listening = !readers.is_empty();
        core.model().local_enabled = local_enabled;
        if test.is_none() {
            let state = Arc::downgrade(&core);
            thread::spawn(move || quota::worker(state, rx));
        }
        Self { core, readers }
    }

    pub fn snapshot(&self) -> Snapshot {
        self.core.model().snapshot()
    }

    pub fn refresh(&self) {
        let _ = self.core.refresh.try_send(true);
    }

    pub fn set_titles(&self, enabled: bool, sidebar: bool) {
        let mut m = self.core.model();
        if m.titles_enabled != enabled || m.sidebar_enabled != sidebar {
            m.reset_sidebar();
        }
        m.titles_enabled = enabled;
        m.sidebar_enabled = sidebar;
        if !enabled {
            m.titles.clear()
        }
        let _ = self.core.refresh.try_send(false);
    }
    pub fn set_local_source(&self, enabled: bool) {
        let mut m = self.core.model();
        if m.local_enabled != enabled {
            m.local_epoch = m.local_epoch.wrapping_add(1);
            m.reset_sidebar();
        }
        m.local_enabled = enabled;
        if !enabled {
            m.file_tokens = None;
            m.usage = Usage::default();
            m.usage_turn = None;
            m.usage_stamp = None;
            m.titles.clear();
            m.per_task.clear();
            m.tracked.clear();
            m.tools.clear();
            m.children.clear();
            m.recorded = None;
            m.turns.retain(|turn| !turn.local);
        }
        let _ = self.core.refresh.try_send(false);
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        for reader in &self.readers {
            // Cancel only our own waiting pipe threads; the GUI never joins a blocked reader.
            unsafe {
                CancelSynchronousIo(reader.as_raw_handle());
            }
        }
    }
}

fn listeners(core: &Arc<Core>, test: Option<u32>) -> Vec<JoinHandle<()>> {
    let mut threads = Vec::new();
    let Some(name) = wire::pipe_name(test) else {
        return threads;
    };
    let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
    for i in 0..4 {
        let flags = if i == 0 {
            FILE_FLAG_FIRST_PIPE_INSTANCE
        } else {
            0
        };
        // Inbound, local-only, one bounded message per connection, no replies.
        let handle = unsafe {
            CreateNamedPipeW(
                name.as_ptr(),
                PIPE_ACCESS_INBOUND | flags,
                PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_REJECT_REMOTE_CLIENTS,
                4,
                0,
                512,
                0,
                null(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            break;
        }
        let file = unsafe { File::from_raw_handle(handle) };
        let state = Arc::downgrade(core);
        if let Ok(t) = thread::Builder::new().spawn(move || receive(file, state)) {
            threads.push(t);
        } else {
            break;
        }
    }
    threads
}

fn receive(mut file: File, state: Weak<Core>) {
    let pipe = file.as_raw_handle();
    let mut bytes = [0; 512];
    while state.strong_count() > 0 {
        let ready = unsafe {
            ConnectNamedPipe(pipe, null_mut()) != 0
                || match GetLastError() {
                    ERROR_PIPE_CONNECTED => true,
                    ERROR_OPERATION_ABORTED => break,
                    _ => false,
                }
        };
        let msg = if ready {
            file.read(&mut bytes)
                .ok()
                .and_then(|n| serde_json::from_slice::<Packet>(&bytes[..n]).ok())
        } else {
            None
        };
        unsafe {
            DisconnectNamedPipe(pipe);
        }
        if let (Some(p), Some(core)) = (msg, state.upgrade()) {
            if core.model().apply(p) {
                let _ = core.refresh.try_send(true);
            }
        }
    }
}

pub fn self_test(_data_dir: PathBuf) -> Result<(), String> {
    // Use a dedicated pipe, never the installed app's settings, account or process.
    let id = std::process::id();
    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("pet-hook.exe");
    let invoke = |input: Option<&str>| -> Result<(), String> {
        let start = Instant::now();
        let mut child = Command::new(&exe)
            .arg(format!("--test-pipe={id}"))
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| e.to_string())?;
        if let Some(msg) = input {
            let mut stdin = child.stdin.take().ok_or("Hook 缺少输入管道")?;
            stdin.write_all(msg.as_bytes()).map_err(|e| e.to_string())?;
        }
        while child.try_wait().map_err(|e| e.to_string())?.is_none() {
            if start.elapsed() >= Duration::from_millis(300) {
                let _ = child.kill();
                let _ = child.wait();
                return Err("Hook 进程超时".into());
            }
            thread::sleep(Duration::from_millis(1));
        }
        let out = child.wait_with_output().map_err(|e| e.to_string())?;
        if out.status.code() != Some(0)
            || !out.stdout.is_empty()
            || !out.stderr.is_empty()
            || start.elapsed() >= Duration::from_millis(300)
        {
            return Err("Hook 退出状态、静默或时限异常".into());
        }
        Ok(())
    };
    let msg = |name: &str| {
        format!(r#"{{"hook_event_name":"{name}","session_id":"mock","turn_id":"test"}}"#)
    };
    invoke(Some(&msg("Stop")))?;
    invoke(None)?;
    let bridge = Bridge::new(Some(id), false);
    invoke(Some("bad"))?;
    for (name, expected) in [
        ("UserPromptSubmit", Mood::Thinking),
        ("PreToolUse", Mood::Working),
        ("PermissionRequest", Mood::Approval),
        ("PostToolUse", Mood::Thinking),
        ("Stop", Mood::Done),
    ] {
        invoke(Some(&msg(name)))?;
        let start = Instant::now();
        while bridge.snapshot().mood != expected {
            if start.elapsed() > Duration::from_millis(300) {
                return Err(format!("Hook 联动异常 {name}"));
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
    for _ in 0..2 {
        invoke(Some(
            r#"{"hook_event_name":"PostModelRequest","session_id":"mock","turn_id":"test","request_id":"a","attempt_number":1,"status":"completed","token_usage":{"total_tokens":42}}"#,
        ))?;
    }
    if bridge.core.model().hook_tokens != Some(42) {
        return Err("Hook 用量统计或去重失败".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn packet(event: Event, turn: u64) -> Packet {
        Packet {
            event,
            turn,
            session: None,
            outcome: None,
            tokens: None,
            request: None,
        }
    }

    #[test]
    fn simultaneous_turns_and_delayed_delivery() {
        let mut m = Model::default();
        m.apply(packet(Event::PermissionRequest, 1));
        m.apply(packet(Event::PreToolUse, 2));
        m.apply(packet(Event::UserPromptSubmit, 1));
        assert_eq!(m.snapshot().active, 2);
        assert_eq!(m.snapshot().mood, Mood::Approval);
        assert_eq!(m.snapshot().task, "等待确认");
        m.apply(packet(Event::Interrupt, 1));
        assert_eq!(m.snapshot().mood, Mood::Working);
        assert!(m.apply(packet(Event::Stop, 2)));
        assert!(!m.apply(packet(Event::Stop, 2)));
        m.apply(packet(Event::PostToolUse, 2));
        assert_eq!(m.snapshot().mood, Mood::Done);
        assert_eq!(m.snapshot().task, "本轮已结束");
        assert_eq!(m.snapshot().active, 0);
    }

    #[test]
    fn multiple_tasks_keep_identity_and_protect_titles() {
        let mut m = Model {
            local_enabled: true,
            titles_enabled: true,
            ..Default::default()
        };
        m.apply(packet(Event::PreToolUse, 121));
        m.apply(packet(Event::PermissionRequest, 34));
        m.turns[0].session = Some(7);
        m.turns[1].session = Some(9);
        m.titles = vec![(9, "Work".into()), (7, "Review".into())];
        m.per_task = vec![(121, 102)];
        let snap = m.snapshot();
        assert_eq!(snap.active, 2);
        assert_eq!(snap.tasks[0].name, "Review");
        assert_eq!(snap.tasks[0].tokens, None);
        assert_eq!(snap.tasks[1].tokens, Some(102));
        assert_eq!(m.names_needed(), vec![7, 9]);
        m.titles_enabled = false;
        assert!(
            m.names_needed().is_empty()
                && m.snapshot()
                    .tasks
                    .iter()
                    .all(|r| r.name.starts_with("任务 "))
        );
        m.apply(packet(Event::Stop, 121));
        let remaining = m.snapshot();
        assert_eq!(remaining.active, 1);
        assert_eq!(remaining.tasks[1].state, "已结束");
        assert!(remaining.tasks[1].name.starts_with("任务 "));
        m.turns[0].change -= Duration::from_secs(13);
        assert_eq!(m.snapshot().tasks.len(), 1);
    }
    #[test]
    fn named_turn_stays_identifiable_through_finish_and_restart() {
        let mut m = Model {
            local_enabled: true,
            titles_enabled: true,
            titles: vec![(17, "动画优化".into()), (18, "修复菜单".into())],
            ..Default::default()
        };
        let mut start = packet(Event::UserPromptSubmit, 1);
        start.session = Some(17);
        m.apply(start);
        assert_eq!(m.names_needed(), vec![17]);
        assert_eq!(m.snapshot().tasks[0].name, "动画优化");
        m.apply(packet(Event::PreToolUse, 2));
        m.turns[0].session = Some(18);
        m.apply(packet(Event::Stop, 1));
        m.turns[0].resolved = true;
        let partial = m.snapshot();
        assert_eq!(partial.active, 1);
        assert_eq!(partial.tasks[0].name, "修复菜单");
        assert_eq!(partial.tasks[1].name, "动画优化");
        assert_eq!(partial.tasks[1].state, "已完成");
        assert_eq!(m.names_needed(), vec![17, 18]);
        m.apply(packet(Event::Stop, 2));
        m.turns[0].resolved = true;
        m.turns[0].change -= Duration::from_secs(6);
        m.turns[1].change -= Duration::from_secs(10);
        let end = m.snapshot();
        assert_eq!(end.active, 0);
        assert_eq!(end.tasks.len(), 2);
        assert_eq!(end.tasks[0].name, "修复菜单");
        assert_eq!(end.tasks[0].state, "已完成");
        assert!(end.usage.turn.is_none());
        m.apply(packet(Event::PreToolUse, 3));
        m.turns[0].session = Some(18);
        assert_eq!(
            m.snapshot()
                .tasks
                .iter()
                .filter(|r| r.name == "修复菜单")
                .count(),
            1
        );
        m.turns.clear();
        assert!(m.snapshot().tasks.is_empty());
    }
    #[test]
    fn similar_titles_keep_numbers_when_approval_moves_and_overflow_is_counted() {
        let mut m = Model {
            local_enabled: true,
            titles_enabled: true,
            ..Default::default()
        };
        for id in 1..=6 {
            m.apply(packet(Event::PreToolUse, id));
            m.turns[0].session = Some(id);
            m.titles.push((id, format!("桌宠菜单与动画升级第{id}版")));
        }
        let before = m.snapshot();
        assert_eq!(before.tasks.len(), 5);
        assert_eq!(before.tasks[4].name, "另有 2 个任务");
        assert!(before.tasks[2].name.starts_with("3 · "));
        m.apply(packet(Event::PermissionRequest, 3));
        assert_eq!(m.snapshot().tasks[0].name, before.tasks[2].name);
    }

    #[test]
    fn no_double_counting() {
        let mut m = Model::default();
        for request in [2, 2, 3] {
            let mut p = packet(Event::PostModelRequest, 1);
            p.request = Some(request);
            p.tokens = Some(18);
            m.apply(p);
        }
        assert_eq!(m.hook_tokens, Some(36));
        assert_eq!(m.snapshot().tokens, Some(36));
        assert_eq!(m.snapshot().token_source, "本次运行");
        m.file_tokens = Some(90);
        assert!(m.snapshot().lines[0].contains("本地估算"));
        assert_eq!(m.snapshot().lines[1], "36 Token");
        assert_eq!(m.snapshot().tokens, Some(36));
        assert_eq!(m.snapshot().token_source, "本次运行");
    }

    #[test]
    fn task_usage_is_scoped_to_one_active_turn_and_stopping_clears_local_values() {
        let bridge = Bridge::new(Some(99), true);
        {
            let mut m = bridge.core.model();
            m.usage = Usage {
                week: Some(900),
                turn: Some(42),
                last: Some(11),
                ..Default::default()
            };
            m.usage_turn = Some(5);
            m.apply(packet(Event::PreToolUse, 5));
            assert_eq!(m.snapshot().usage.turn, Some(42));
            m.apply(packet(Event::UserPromptSubmit, 6));
            assert_eq!(m.snapshot().usage.turn, None);
            m.apply(packet(Event::Stop, 5));
            assert_eq!(m.snapshot().usage.turn, None);
            assert_eq!(m.snapshot().usage.week, Some(900));
        }
        bridge.set_local_source(false);
        assert_eq!(bridge.snapshot().usage, Usage::default());
    }

    #[test]
    fn delayed_stop_keeps_the_new_turn_clock_and_tokens() {
        let mut m = Model::default();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let start = rollout::Activity {
            session: 11,
            root: 2,
            child: false,
            turn: 2,
            mood: Mood::Working,
            stamp: now - 74,
            reported: None,
            started_at: Some(now - 4080),
        };
        m.observe(start.clone());
        m.apply(packet(Event::PermissionRequest, 2));
        m.observe(rollout::Activity {
            stamp: now,
            turn: 1,
            root: 1,
            mood: Mood::Done,
            ..start.clone()
        });
        m.per_task = vec![(2, 105)];
        let view = m.snapshot();
        assert_eq!(view.mood, Mood::Approval);
        assert_eq!(view.usage.turn, Some(105));
        assert!(view.elapsed_secs.unwrap() >= 4080);
        m.observe(rollout::Activity {
            stamp: now,
            session: 12,
            turn: 3,
            root: 3,
            reported: Some(Usage::default()),
            started_at: None,
            ..start
        });
        let view = m.snapshot();
        assert!(view.elapsed_secs.is_none());
        assert!(view.tasks[0].elapsed_secs.unwrap() >= 4080);
        assert_eq!(view.tasks[1].elapsed_secs, None);
    }

    #[test]
    fn orphan_turns_stop_counting_then_retire_without_fabricating_success() {
        for (evt, tool, limit) in [
            (Event::UserPromptSubmit, false, SILENCE_LIMIT),
            (Event::PreToolUse, true, TOOL_WAIT_LIMIT),
            (Event::PermissionRequest, false, TOOL_WAIT_LIMIT),
        ] {
            let mut m = Model::default();
            m.apply(packet(evt, 5));
            m.track(&[5]);
            if tool {
                m.tools.push(5);
            }
            m.turns[0].change -= Duration::from_secs(limit - 5);
            assert_eq!(m.snapshot().active, 1);
            m.turns[0].change -= Duration::from_secs(6);
            let stale = m.snapshot();
            assert_eq!(stale.active, 0);
            assert_eq!(stale.tasks[0].state, "待核实");
            m.turns[0].change -= Duration::from_secs(1800);
            let retired = m.snapshot();
            assert_eq!(retired.task, "暂无任务");
            assert!(retired.tasks.is_empty());
            m.apply(packet(Event::PostToolUse, 5));
            assert_eq!(m.snapshot().active, 1);
        }
    }

    #[test]
    fn reply_fallback_is_scoped_and_cannot_mask_later_approval_or_failure() {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let mut m = Model::default();
        m.apply(packet(Event::UserPromptSubmit, 1));
        m.turns[0].change -= Duration::from_secs(100);
        m.apply(packet(Event::PermissionRequest, 2));
        m.reconcile(&[(1, now - 30), (2, now - 30)]);
        assert_eq!(m.snapshot().active, 1);
        assert_eq!(m.snapshot().mood, Mood::Approval);
        m.observe(rollout::Activity {
            session: 10,
            turn: 1,
            root: 1,
            child: false,
            stamp: now,
            mood: Mood::Error,
            reported: None,
            started_at: None,
        });
        m.reconcile(&[(1, now - 30)]);
        assert_eq!(m.snapshot().tasks[1].state, "失败");
    }

    #[test]
    fn quiet_approval_and_work_keep_distinct_names_and_end_independently() {
        let mut m = Model {
            local_enabled: true,
            titles_enabled: true,
            titles: vec![(1, "Build".into()), (2, "Review".into())],
            ..Default::default()
        };
        m.track(&[1, 2]);
        m.tools.push(1);
        for (id, event) in [(1, Event::UserPromptSubmit), (2, Event::PermissionRequest)] {
            let mut p = packet(event, id);
            p.session = Some(id);
            m.apply(p);
            m.turns[0].change -= Duration::from_secs(12 * 3600);
        }
        let s = m.snapshot();
        assert_eq!(s.active, 2);
        assert_eq!(s.mood, Mood::Approval);
        assert_eq!(s.tasks[0].state, "等确认");
        assert_eq!(s.tasks[0].name, "Review");
        assert_eq!(s.tasks[1].name, "Build");
        assert_eq!(s.tasks[1].state, "跟踪中");
        m.apply(packet(Event::Interrupt, 2));
        assert_eq!(m.snapshot().active, 1);
        assert_eq!(m.snapshot().task, "跟踪中");
        m.apply(packet(Event::Stop, 1));
        assert_eq!(m.snapshot().active, 0);
    }

    #[test]
    fn losing_evidence_preserves_the_name_and_excludes_unverified_tokens() {
        let mut m = Model {
            local_enabled: true,
            titles_enabled: true,
            titles: vec![(12, "Build".into())],
            per_task: vec![(1, 100)],
            ..Default::default()
        };
        let mut start = packet(Event::UserPromptSubmit, 1);
        start.session = Some(12);
        m.apply(start);
        m.track(&[1]);
        m.track(&[]);
        let lost = m.snapshot();
        assert_eq!(lost.active, 0);
        assert_eq!(lost.usage.turn, None);
        assert_eq!(lost.task, "状态待确认");
        assert_eq!(lost.tasks[0].name, "Build");
        assert_eq!(lost.tasks[0].state, "待核实");
        m.track(&[1]);
        assert_eq!(m.snapshot().active, 1);
        m.turns[0].change -= Duration::from_secs(3600);
        m.track(&[]);
        let mut new = packet(Event::UserPromptSubmit, 2);
        new.session = Some(12);
        m.apply(new);
        let next = m.snapshot();
        assert_eq!((next.active, next.tasks.len()), (1, 1));
        assert_eq!(next.tasks[0].tokens, None);
    }

    #[test]
    fn resume_after_sleep_applies_old_completion_without_replaying_celebration() {
        let mut m = Model::default();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let event = |mood, stamp| rollout::Activity {
            session: 1,
            turn: 2,
            root: 2,
            child: false,
            mood,
            stamp,
            reported: None,
            started_at: None,
        };
        m.track(&[2]);
        m.tools.push(2);
        m.observe(event(Mood::Working, now - 7200));
        assert_eq!(m.snapshot().active, 1);
        m.track(&[]);
        m.observe(event(Mood::Done, now - 3600));
        assert_eq!(m.snapshot().mood, Mood::Idle);
        assert!(m.snapshot().tasks.is_empty());
        m.observe(event(Mood::Working, now - 7200));
        assert_eq!(m.snapshot().active, 0);
    }

    #[test]
    fn successful_model_request_refreshes_active_hooks_but_never_reopens_a_stop() {
        let mut m = Model::default();
        m.apply(packet(Event::UserPromptSubmit, 1));
        m.turns[0].change -= Duration::from_secs(QUIET_SECS + 1);
        assert_eq!(m.snapshot().active, 0);
        let mut request = packet(Event::PostModelRequest, 1);
        request.outcome = Some(Outcome::Completed);
        m.apply(request);
        assert_eq!(m.snapshot().active, 1);
        m.apply(packet(Event::Stop, 1));
        let mut late = packet(Event::PostModelRequest, 1);
        late.outcome = Some(Outcome::Completed);
        m.apply(late);
        assert_eq!(m.snapshot().active, 0);
    }

    #[test]
    fn local_events_do_not_override_hooks_or_repeat_completion() {
        let mut m = Model::default();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let event = |turn, mood| rollout::Activity {
            reported: None,
            started_at: None,
            session: 1,
            root: turn,
            child: false,
            turn,
            mood,
            stamp: now,
        };
        m.observe(event(1, Mood::Working));
        assert_eq!(m.snapshot().mood, Mood::Working);
        m.apply(packet(Event::PermissionRequest, 1));
        m.observe(event(1, Mood::Working));
        assert_eq!(m.snapshot().mood, Mood::Approval);
        assert!(m.apply(packet(Event::Stop, 1)));
        m.observe(event(1, Mood::Done));
        assert_eq!(m.turns.len(), 1);
        m.observe(event(2, Mood::Done));
        let original = m.turns[0].change;
        assert!(!m.apply(packet(Event::Stop, 2)));
        m.observe(event(2, Mood::Done));
        assert_eq!(m.turns[0].change, original);
        assert_eq!(m.snapshot().mood, Mood::Done);
    }

    #[test]
    fn confirmed_completion_outlives_animation_and_yields_to_active_tasks() {
        let mut m = Model::default();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let event = |session, turn, mood| rollout::Activity {
            reported: None,
            started_at: None,
            session,
            root: turn,
            child: false,
            turn,
            mood,
            stamp: now,
        };
        m.observe(event(1, 1, Mood::Working));
        m.apply(packet(Event::PreToolUse, 1));
        m.observe(event(1, 1, Mood::Done));
        m.turns[0].change -= Duration::from_secs(20);
        assert_eq!(m.snapshot().mood, Mood::Idle);
        assert_eq!(m.snapshot().task, "任务已完成");
        m.turns[0].change -= Duration::from_secs(1800);
        assert_eq!(m.snapshot().task, "暂无任务");
        m.observe(event(2, 2, Mood::Working));
        m.observe(event(3, 3, Mood::Working));
        assert_eq!(m.snapshot().task, "多任务进行中");
        m.observe(event(3, 3, Mood::Done));
        assert_eq!(m.snapshot().task, "任务进行中");
        m.observe(event(2, 2, Mood::Interrupted));
        assert_eq!(m.snapshot().task, "已中断");
    }

    #[test]
    fn older_root_does_not_resurrect_a_finished_session() {
        let mut m = Model::default();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let event = |turn, mood, stamp| rollout::Activity {
            session: 42,
            turn,
            root: turn,
            mood,
            stamp,
            child: false,
            reported: None,
            started_at: None,
        };
        m.observe(event(2, Mood::Done, now));
        m.observe(event(1, Mood::Working, now - 12));
        assert_eq!(m.snapshot().active, 0);
        assert_eq!(m.snapshot().task, "任务已完成");
    }
    #[test]
    fn stop_does_not_turn_failure_into_success() {
        let mut m = Model::default();
        let mut failure = packet(Event::PostModelRequest, 1);
        failure.outcome = Some(Outcome::Failed);
        m.apply(failure);
        m.apply(packet(Event::Stop, 1));
        assert_eq!(m.snapshot().task, "状态待确认");
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        m.observe(rollout::Activity {
            reported: None,
            started_at: None,
            session: 1,
            root: 1,
            child: false,
            turn: 1,
            mood: Mood::Error,
            stamp: now,
        });
        assert!(!m.apply(packet(Event::Stop, 1)));
        assert_eq!(m.snapshot().task, "任务失败");
    }

    #[test]
    fn a_late_child_never_hides_a_finished_root_without_a_visible_start() {
        let mut m = Model::default();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let event = |turn, mood| rollout::Activity {
            reported: None,
            started_at: None,
            session: turn,
            turn,
            mood,
            root: 5,
            child: turn != 5,
            stamp: now,
        };
        m.usage_stamp = Some(now);
        assert_eq!(m.snapshot().task, "状态待确认");
        m.observe(event(6, Mood::Working));
        assert_eq!(m.snapshot().task, "协作处理中");
        m.observe(event(6, Mood::Done));
        assert_eq!(m.snapshot().task, "状态待确认");
        m.observe(event(5, Mood::Done));
        m.turns[0].change -= Duration::from_secs(50);
        m.observe(event(7, Mood::Working));
        assert_eq!(m.snapshot().task, "任务已完成");
        assert_eq!(m.snapshot().active, 0);
        m.observe(event(7, Mood::Done));
        assert_eq!(m.snapshot().mood, Mood::Idle);
    }

    #[test]
    fn quota_does_not_hide_usage_or_require_login() {
        let mut m = Model {
            file_tokens: Some(9000),
            local_enabled: true,
            ..Default::default()
        };
        let window = serde_json::from_str(r#"{"used_percent":13,"window_minutes":300}"#).unwrap();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        m.recorded = quota::Limits::observed([window], now);
        let snap = m.snapshot();
        assert!(snap.lines[0].starts_with("Codex 快照"));
        assert_eq!(snap.tokens, Some(9000));
        assert_eq!(snap.token_source, "最近会话");
        m.recorded = None;
        assert!(!m.snapshot().lines.join("").contains("订阅设置"));
    }
}
