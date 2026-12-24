use super::quota::{Limits, Window};
use super::usage::{Ledger, Request};
use super::{wire::fingerprint, Mood, Usage};
use serde::Deserialize;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf, Prefix};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_OPEN_REPARSE_POINT,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Time::{
    FileTimeToSystemTime, SystemTimeToFileTime, TzSpecificLocalTimeToSystemTime,
};

// Only direct drive paths, no UNC, alternate streams, aliases or redirected components.
fn direct(path: &Path) -> bool {
    let Some(std::path::Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let Some(s) = path.to_str() else { return false };
    let plain = s.strip_prefix(r"\\?\").unwrap_or(s).replace('/', "\\");
    if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        || !path.is_absolute()
        || plain.get(2..).is_none_or(|rest| rest.contains(':'))
    {
        return false;
    }
    let Some(drive) = plain.get(..3) else {
        return false;
    };
    let drive: Vec<u16> = drive.encode_utf16().chain([0]).collect();
    // Reject mapped shares and unknown/invalid drives before resolving a path.
    if !matches!(unsafe { GetDriveTypeW(drive.as_ptr()) }, 2 | 3 | 6)
        || path
            .ancestors()
            .filter(|p| p.is_absolute())
            .collect::<Vec<_>>()
            .iter()
            .rev()
            .any(|p| {
                !p.symlink_metadata()
                    .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0)
            })
    {
        return false;
    }
    path.canonicalize().is_ok_and(|p| {
        p.to_string_lossy()
            .trim_start_matches(r"\\?\")
            .eq_ignore_ascii_case(&plain)
    })
}

fn regular(file: &File) -> bool {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // Reject multi-linked files before reading any bytes.
    unsafe {
        GetFileInformationByHandle(file.as_raw_handle(), &mut info) != 0
            && info.nNumberOfLinks == 1
            && info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0
    }
}

fn open(path: &Path) -> Option<File> {
    if !direct(path) {
        return None;
    }
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    regular(&file).then_some(file)
}

#[derive(Deserialize)]
struct Row {
    #[serde(rename = "type")]
    kind: String,
    timestamp: Option<String>,
    payload: Payload,
}

#[derive(Deserialize)]
struct Payload {
    #[serde(rename = "type")]
    kind: String,
    info: Option<Counts>,
    rate_limits: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Counts {
    total_token_usage: Option<Totals>,
    last_token_usage: Option<Request>,
}

#[derive(Deserialize)]
struct Totals {
    total_tokens: u64,
}

fn ticks(time: &SYSTEMTIME) -> Option<u64> {
    let mut out = FILETIME::default();
    (unsafe { SystemTimeToFileTime(time, &mut out) } != 0)
        .then_some((u64::from(out.dwHighDateTime) << 32) | u64::from(out.dwLowDateTime))
}

fn monday_local(today: SYSTEMTIME) -> Option<SYSTEMTIME> {
    let midnight = SYSTEMTIME {
        wYear: today.wYear,
        wMonth: today.wMonth,
        wDay: today.wDay,
        ..Default::default()
    };
    let days = (u64::from(today.wDayOfWeek) + 6) % 7;
    days_before(&midnight, days)
}

fn days_before(date: &SYSTEMTIME, days: u64) -> Option<SYSTEMTIME> {
    let time = ticks(date)?.checked_sub(days * 86400 * 10_000_000)?;
    let ft = FILETIME {
        dwLowDateTime: time as u32,
        dwHighDateTime: (time >> 32) as u32,
    };
    let mut day = SYSTEMTIME::default();
    (unsafe { FileTimeToSystemTime(&ft, &mut day) } != 0).then_some(day)
}

fn week_start() -> Option<u64> {
    let mut today = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut today) };
    let monday = monday_local(today)?;
    let mut utc = SYSTEMTIME::default();
    // Convert local midnight using the offset in effect on Monday, even in DST weeks.
    if unsafe { TzSpecificLocalTimeToSystemTime(std::ptr::null(), &monday, &mut utc) } == 0 {
        return None;
    }
    (ticks(&utc)? / 10_000_000).checked_sub(11_644_473_600)
}

// Codex writes UTC instants. Never assign the file's modification date to an old limit.
fn utc(text: &str) -> Option<u64> {
    let s = text.strip_suffix('Z')?;
    let (s, fraction) = s.split_once('.').unwrap_or((s, ""));
    if !s.is_ascii()
        || s.len() != 19
        || !fraction.bytes().all(|b| b.is_ascii_digit())
        || &s[4..5] != "-"
        || &s[7..8] != "-"
        || &s[10..11] != "T"
        || &s[13..14] != ":"
        || &s[16..17] != ":"
    {
        return None;
    }
    let time = SYSTEMTIME {
        wYear: s[..4].parse().ok()?,
        wMonth: s[5..7].parse().ok()?,
        wDay: s[8..10].parse().ok()?,
        wHour: s[11..13].parse().ok()?,
        wMinute: s[14..16].parse().ok()?,
        wSecond: s[17..].parse().ok()?,
        ..Default::default()
    };
    (ticks(&time)? / 10_000_000).checked_sub(11_644_473_600)
}

#[derive(Clone, Default)]
pub(super) struct Sample {
    pub stamp: Option<u64>,
    pub order: u64,
    pub total: Option<u64>,
    pub limits: Option<Limits>,
    pub usage: Usage,
    pub usage_turn: Option<u64>,
}

impl Sample {
    fn merge(&mut self, next: Sample) {
        if next.total.is_some() && (self.total.is_none() || next.order >= self.order) {
            self.total = next.total;
            self.order = next.order;
            self.stamp = next.stamp;
        }
        // Limit-only snapshots and request-only events can arrive separately.
        // Keep a single intact set of windows, never synthesize a missing one.
        if next.limits.as_ref().map(|v| v.stamp) > self.limits.as_ref().map(|v| v.stamp) {
            self.limits = next.limits;
        }
    }
}

fn sample(line: &[u8]) -> Option<Sample> {
    // Drop non-statistics rows as raw bytes. No transcript strings enter the model.
    if line.len() > 32768 || !line.windows(13).any(|w| w == br#""token_count""#) {
        return None;
    }
    let row: Row = serde_json::from_slice(line).ok()?;
    if row.kind != "event_msg" || row.payload.kind != "token_count" {
        return None;
    }
    let stamp = row.timestamp.as_deref().and_then(utc);
    let fraction = row
        .timestamp
        .as_deref()
        .and_then(|t| t.split_once('.'))
        .map(|(_, f)| {
            f.bytes()
                .take(3)
                .filter(u8::is_ascii_digit)
                .zip([100, 10, 1])
                .map(|(b, p)| u64::from(b - b'0') * p)
                .sum::<u64>()
        })
        .unwrap_or_default();
    let total = row
        .payload
        .info
        .as_ref()
        .and_then(|i| i.total_token_usage.as_ref())
        .map(|i| i.total_tokens);
    let usage = row
        .payload
        .info
        .and_then(|i| i.last_token_usage)
        .map(Request::detail)
        .unwrap_or_default();
    let limits = row.payload.rate_limits.as_ref().and_then(|b| {
        if b["limit_id"] != "codex" {
            return None;
        }
        let windows = ["primary", "secondary"]
            .into_iter()
            .filter_map(|k| Window::deserialize(&b[k]).ok());
        Limits::observed(windows, stamp?)
    });
    Some(Sample {
        stamp,
        order: stamp.unwrap_or_default() * 1000 + fraction,
        total,
        limits,
        usage,
        usage_turn: None,
    })
}

const TAIL: u64 = 256 * 1024;

#[derive(Clone)]
pub(super) struct Activity {
    pub session: u64,
    pub turn: u64,
    pub root: u64,
    pub child: bool,
    pub mood: Mood,
    pub stamp: u64,
    pub reported: Option<Usage>,
    pub started_at: Option<u64>,
}
impl Activity {
    // Initial scans publish only the latest event. Preserve a real start when
    // several usage snapshots have already followed it in the same tail.
    fn follow(mut self, previous: Option<&Self>) -> Self {
        if self.reported.is_some() {
            self.started_at = previous
                .filter(|p| p.turn == self.turn && p.session == self.session)
                .and_then(|p| p.started_at)
                .filter(|start| *start <= self.stamp);
        }
        self
    }

    pub(super) fn session_abort(&self) -> bool {
        self.mood == Mood::Interrupted && self.root == fingerprint("")
    }
}

#[derive(Deserialize)]
struct ReportRow<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    timestamp: &'a str,
    #[serde(borrow)]
    payload: Report<'a>,
}

#[derive(Deserialize)]
struct Report<'a> {
    thread_id: &'a str,
    turn_id: &'a str,
    root_turn_id: &'a str,
    turn_token_usage: Totals,
    usage: Request,
}

fn attribution(line: &[u8], session: &str) -> Option<Activity> {
    let record: ReportRow<'_> = serde_json::from_slice(line).ok()?;
    let p = record.payload;
    if record.kind != "token_usage_record"
        || p.thread_id != session
        || p.turn_id.is_empty()
        || p.turn_id != p.root_turn_id
    {
        return None;
    }
    let mut reported = p.usage.detail();
    let count = p.turn_token_usage.total_tokens;
    if reported.last.is_some_and(|n| n > count) {
        return None;
    }
    reported.turn = Some(count);
    Some(Activity {
        session: fingerprint(session),
        turn: fingerprint((session, p.turn_id)),
        root: fingerprint(p.turn_id),
        child: false,
        mood: Mood::Working,
        stamp: utc(record.timestamp)?,
        reported: Some(reported),
        started_at: None,
    })
}

#[derive(Deserialize)]
struct LifecycleRow<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    timestamp: &'a str,
    #[serde(borrow)]
    payload: Lifecycle<'a>,
}

#[derive(Deserialize)]
struct Lifecycle<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    turn_id: Option<&'a str>,
    root_turn_id: Option<&'a str>,
    status: Option<&'a str>,
    error: Option<serde::de::IgnoredAny>,
    completed_at: Option<u64>,
    started_at: Option<u64>,
}

fn activity(line: &[u8], session: &str) -> Option<Activity> {
    if line.len() <= 32768 && line.windows(20).any(|w| w == br#""token_usage_record""#) {
        return attribution(line, session);
    }
    if !line
        .windows(6)
        .any(|s| s == br#""task_"# || s == br#""turn_"#)
    {
        return None;
    }
    // Deserialize the complete lifecycle record even when the assistant reply is
    // long. IgnoredAny skips error details; unknown fields (including prose) are skipped.
    let row: LifecycleRow<'_> = serde_json::from_slice(line).ok()?;
    if row.kind != "event_msg" {
        return None;
    }
    let p = row.payload;
    let mood = match p.kind {
        "task_started" | "turn_started" => Mood::Working,
        "task_complete" | "turn_complete" if p.error.is_some() => Mood::Error,
        "task_complete" | "turn_complete" => match p.status {
            None | Some("completed" | "success" | "succeeded") => Mood::Done,
            Some("failed" | "error") => Mood::Error,
            Some("aborted" | "interrupted" | "canceled" | "cancelled") => Mood::Interrupted,
            _ => Mood::Unknown,
        },
        "turn_aborted" => Mood::Interrupted,
        _ => return None,
    };
    let turn = match p.turn_id.filter(|s| !s.is_empty()) {
        Some(id) => id,
        None if mood == Mood::Interrupted && p.root_turn_id.is_none() => "",
        _ => return None,
    };
    let root = p.root_turn_id.filter(|s| !s.is_empty()).unwrap_or(turn);
    let time = if mood == Mood::Working {
        p.started_at
    } else {
        p.completed_at
    };
    let stamp = time.unwrap_or(utc(row.timestamp)?);
    Some(Activity {
        session: fingerprint(session),
        turn: fingerprint((session, turn)),
        root: fingerprint(root),
        child: root != turn,
        mood,
        stamp,
        started_at: (mood == Mood::Working).then_some(stamp),
        reported: None,
    })
}

struct Tail {
    file: File,
    offset: u64,
    last: Sample,
}

impl Tail {
    fn selected(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?;
        if !name.starts_with("rollout-")
            || !name.ends_with(".jsonl")
            || name.contains(':')
            || name.to_ascii_lowercase().contains(".sqlite")
        {
            return None;
        }
        Some(Self {
            file: open(path)?,
            offset: 0,
            last: Sample::default(),
        })
    }

    fn update(
        &mut self,
        session: &str,
        events: &mut Vec<Activity>,
        started: u64,
        ledger: &mut Ledger,
    ) -> Option<Sample> {
        let end = self.file.metadata().ok()?.len();
        if end < self.offset {
            self.offset = 0;
            self.last = Sample::default();
        }
        if self.offset == end {
            return Some(self.last.clone());
        }
        let baseline = self.offset == 0;
        let start = self.offset.max(end.saturating_sub(TAIL));
        self.file.seek(SeekFrom::Start(start)).ok()?;
        let mut data = Vec::new();
        self.file
            .by_ref()
            .take(end - start)
            .read_to_end(&mut data)
            .ok()?;
        // Re-read incomplete lines next time. Never retain a conversation fragment.
        let mut skip = self.offset != start;
        let mut latest_activity = None;
        let mut stream = ledger.stream(fingerprint(session));
        self.offset = start;
        for line in data.split_inclusive(|b| *b == b'\n') {
            if !line.ends_with(b"\n") {
                break;
            }
            let fresh = stream
                .as_deref_mut()
                .is_some_and(|s| s.advance(self.offset, self.offset + line.len() as u64));
            if !skip {
                if let Some(next) = sample(line) {
                    if let Some(s) = stream.as_deref_mut().filter(|_| fresh) {
                        s.observe(&next);
                    }
                    self.last.merge(next);
                } else if let Some(event) = activity(line, session) {
                    if let Some(s) = stream.as_deref_mut().filter(|_| fresh) {
                        s.activity(&event);
                    }
                    if baseline {
                        latest_activity = Some(event.follow(latest_activity.as_ref()));
                    } else if event.mood == Mood::Working || event.stamp >= started {
                        events.push(event);
                    }
                }
            }
            skip = false;
            self.offset += line.len() as u64;
        }
        events.extend(latest_activity.filter(|e| e.mood == Mood::Working || e.stamp > started));
        Some(self.last.clone())
    }
}

fn dated(root: &Path, day: &SYSTEMTIME) -> PathBuf {
    root.join(format!(
        r"{:04}\{:02}\{:02}",
        day.wYear, day.wMonth, day.wDay
    ))
}

// Rollouts stay in the directory of their creation date even after a resume.
const QUICK_DAYS: u64 = 8;
const DISCOVERY_DAYS: u64 = 31;
const MAX_TAILS: usize = 12;
fn recent(root: &Path, open: &[(PathBuf, Tail)], today: &SYSTEMTIME, days: u64) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let now = SystemTime::now();
    for age in 0..days {
        let Some(day) = days_before(today, age) else {
            continue;
        };
        let dir = dated(root, &day);
        if !direct(&dir) {
            continue;
        }
        let Ok(entries) = dir.read_dir() else {
            continue;
        };
        for entry in entries.take(512).flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(id) = name
                .strip_prefix("rollout-")
                .and_then(|s| s.strip_suffix(".jsonl"))
            else {
                continue;
            };
            if id.len() != 56
                || !id
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() || c == b'-' || c == b'T')
            {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            if meta.is_file() && meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 {
                let modified = meta.modified().unwrap_or(UNIX_EPOCH);
                if age < 2 || now.duration_since(modified).unwrap_or_default().as_secs() < 900 {
                    candidates.push((modified, entry.path()));
                }
            }
        }
    }
    // Keep following open files between wider discovery passes.
    for (path, tail) in open {
        if path.starts_with(root) && !candidates.iter().any(|(_, p)| p == path) {
            if let Ok(time) = tail.file.metadata().and_then(|m| m.modified()) {
                if time.elapsed().is_ok_and(|age| age.as_secs() < 86400) {
                    candidates.push((time, path.clone()));
                }
            }
        }
    }
    candidates.sort_unstable_by_key(|v| std::cmp::Reverse(v.0));
    // Keep the previous four-file fallback for quota. Read extra tails only for recent writes.
    candidates
        .into_iter()
        .take(MAX_TAILS)
        .enumerate()
        .take_while(|(i, (modified, _))| {
            *i < 4 || now.duration_since(*modified).unwrap_or_default().as_secs() < 900
        })
        .map(|(_, (_, path))| path)
        .collect()
}

fn local_home() -> Option<PathBuf> {
    std::env::var_os("CODEX_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("USERPROFILE").map(|p| PathBuf::from(p).join(".codex")))
}
pub(super) fn titles(sessions: &[u64]) -> Option<Vec<(u64, String)>> {
    let mut file = open(&local_home()?.join("session_index.jsonl"))?;
    let len = file.metadata().ok()?.len();
    let start = len.saturating_sub(128 * 1024);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut tail = Vec::new();
    file.take(len - start).read_to_end(&mut tail).ok()?;
    Some(parse_titles(&tail, start > 0, sessions))
}
fn parse_titles(bytes: &[u8], partial: bool, sessions: &[u64]) -> Vec<(u64, String)> {
    #[derive(Deserialize)]
    struct Name<'a> {
        id: &'a str,
        thread_name: std::borrow::Cow<'a, str>,
    }
    let mut taken = Vec::new();
    let mut names = Vec::new();
    let lines: Vec<_> = bytes
        .split_inclusive(|v| *v == b'\n')
        .skip(usize::from(partial))
        .collect();
    for line in lines.into_iter().rev() {
        if !line.ends_with(b"\n") || line.len() > 2048 {
            continue;
        }
        let Ok(entry) = serde_json::from_slice::<Name>(line) else {
            continue;
        };
        let id = fingerprint(entry.id);
        if !sessions.contains(&id) || taken.contains(&id) {
            continue;
        }
        taken.push(id);
        if let Some(title) = super::tasks::safe_label(&entry.thread_name) {
            names.push((id, title))
        }
        if taken.len() == sessions.len() {
            break;
        }
    }
    names
}
#[test]
fn index_names_are_latest_scoped_and_sanitized() {
    let data = br#"{"id":"a","thread_name":"first"}
{"id":"b","thread_name":"Project"}
{"id":"d","thread_name":"not active"}
{"id":"a","thread_name":"second"}
{"id":"b","thread_name":"C:\\private"}
{"id":"a","thread_name":"unfinished"}"#;
    assert_eq!(
        parse_titles(data, false, &[fingerprint("a"), fingerprint("b")]),
        vec![(fingerprint("a"), String::from("second"))]
    );
    for unsafe_title in [
        "",
        "  ",
        "bad\nline",
        "key=example",
        "a@b.com",
        "sk-example",
        "1234567890",
        "ok\u{202e}bad",
    ] {
        assert!(super::tasks::safe_label(unsafe_title).is_none())
    }
}

pub(super) struct Tracker {
    paths: Vec<(PathBuf, Tail)>,
    scanned: Option<Instant>,
    wide_scan: Option<Instant>,
    started: u64,
    ledger: Ledger,
}

impl Tracker {
    pub(super) fn new() -> Self {
        Self {
            paths: Vec::new(),
            scanned: None,
            wide_scan: None,
            ledger: Ledger::default(),
            started: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        }
    }

    pub(super) fn turn_totals(&self) -> Vec<(u64, u64)> {
        self.ledger.turn_totals()
    }
    pub(super) fn update(&mut self, refresh: bool) -> (Sample, Vec<Activity>) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.ledger.tick(week_start(), now);
        if self
            .scanned
            .is_none_or(|t| t.elapsed().as_secs() >= if refresh { 1 } else { 8 })
        {
            let mut today = SYSTEMTIME::default();
            unsafe { GetLocalTime(&mut today) };
            let days = if refresh || self.wide_scan.is_none_or(|t| t.elapsed().as_secs() >= 60) {
                self.wide_scan = Some(Instant::now());
                DISCOVERY_DAYS
            } else {
                QUICK_DAYS
            };
            let paths = local_home()
                .map(|b| recent(&b.join("sessions"), &self.paths, &today, days))
                .unwrap_or_default();
            self.paths = paths
                .into_iter()
                .filter_map(|path| {
                    if let Some(i) = self.paths.iter().position(|(p, _)| p == &path) {
                        Some(self.paths.swap_remove(i))
                    } else {
                        Tail::selected(&path).map(|t| (path, t))
                    }
                })
                .collect();
            self.scanned = Some(Instant::now());
        }
        let mut events = Vec::new();
        let mut sample = self
            .paths
            .iter_mut()
            .filter_map(|(p, t)| {
                let name = p.file_stem()?.to_str()?;
                let session = name.get(name.len().saturating_sub(36)..)?;
                t.update(session, &mut events, self.started, &mut self.ledger)
            })
            .fold(Sample::default(), |mut combined, next| {
                combined.merge(next);
                combined
            });
        self.ledger.publish(&mut sample);
        events.sort_by_key(|e| e.stamp);
        (sample, events)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_resumed_chats_survive_restart_and_finish_independently() {
        use std::fs;
        use std::io::Write;
        let today = SYSTEMTIME {
            wYear: 2027,
            wMonth: 1,
            wDay: 2,
            ..Default::default()
        };
        let root = std::env::temp_dir().join(format!(
            "xl-resume-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut tracker = Tracker::new();
        let now = tracker.started;
        let mut files = Vec::new();
        for age in [1, 2, 4, 20, 31] {
            let dir = dated(&root, &days_before(&today, age).unwrap());
            fs::create_dir_all(&dir).unwrap();
            let path = dir.join(format!(
                "rollout-2026-12-30T08-00-00-00000000-0000-0000-0000-{age:012}.jsonl"
            ));
            let event = serde_json::json!({"timestamp":"2026-12-30T08:00:00Z","type":"event_msg",
                    "payload":{"type":"task_started","started_at":now-10,"turn_id":format!("turn-{age}")}});
            let mut file = File::create(&path).unwrap();
            writeln!(file, "{event}").unwrap();
            if age == 20 {
                file.set_modified(UNIX_EPOCH).unwrap()
            }
            files.push(path);
        }
        assert_eq!(recent(&root, &[], &today, 2), files[..1]);
        let paths = recent(&root, &[], &today, DISCOVERY_DAYS);
        assert_eq!(paths.len(), 3);
        assert!(files[..3].iter().all(|p| paths.contains(p)));
        tracker.paths = paths
            .into_iter()
            .map(|p| {
                let t = Tail::selected(&p).unwrap();
                (p, t)
            })
            .collect();
        tracker.scanned = Some(Instant::now());
        let mut model = super::super::Model::default();
        for e in tracker.update(false).1 {
            model.observe(e)
        }
        let snap = model.snapshot();
        assert_eq!((snap.active, snap.tasks.len()), (3, 3));
        assert!(snap
            .tasks
            .iter()
            .all(|t| t.elapsed_secs.is_some_and(|n| n >= 9)));
        assert!(tracker.update(false).1.is_empty());
        let done = serde_json::json!({"timestamp":"2026-12-30T08:01:00Z","type":"event_msg",
            "payload":{"type":"task_complete","completed_at":now,"turn_id":"turn-4"}});
        writeln!(
            OpenOptions::new().append(true).open(&files[2]).unwrap(),
            "{done}"
        )
        .unwrap();
        for e in tracker.update(false).1 {
            model.observe(e)
        }
        let snap = model.snapshot();
        assert_eq!((snap.active, snap.tasks.len()), (2, 3));
        assert_eq!(snap.tasks[2].state, "已完成");
        assert!(snap.tasks[..2]
            .iter()
            .all(|t| t.elapsed_secs.is_some_and(|n| n >= 9)));
    }

    #[test]
    fn monday_is_local_midnight_even_across_a_year_boundary() {
        let sunday = SYSTEMTIME {
            wYear: 2027,
            wMonth: 1,
            wDay: 3,
            wDayOfWeek: 0,
            wHour: 23,
            wMinute: 20,
            ..Default::default()
        };
        let m = monday_local(sunday).unwrap();
        assert_eq!(
            (m.wYear, m.wMonth, m.wDay, m.wHour, m.wMinute),
            (2026, 12, 28, 0, 0)
        );
        let m = monday_local(SYSTEMTIME {
            wDay: 4,
            wDayOfWeek: 1,
            ..sunday
        })
        .unwrap();
        assert_eq!(
            (m.wYear, m.wMonth, m.wDay, m.wHour, m.wMinute),
            (2027, 1, 4, 0, 0)
        );
    }

    #[test]
    fn request_subsets_are_not_charged_a_second_time() {
        let data=br#"{"timestamp":"2026-12-23T17:55:27.444Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":123456},"last_token_usage":{"input_tokens":730,"cached_input_tokens":500,"output_tokens":60,"reasoning_output_tokens":30}}}}"#;
        let reading = sample(data).unwrap();
        assert_eq!(reading.order, 1798048527444);
        assert_eq!(reading.total, Some(123456));
        assert_eq!(
            reading.usage,
            Usage {
                week: None,
                turn: None,
                last: Some(790),
                input: Some(730),
                cached: Some(500),
                output: Some(60),
                output_60s: None,
                reasoning: Some(30)
            }
        );
        let data=br#"{"type":"event_msg","payload":{"type":"token_count","info":{"last_token_usage":{"input_tokens":20,"cached_input_tokens":200,"reasoning_output_tokens":8}}}}"#;
        let reading = sample(data).unwrap();
        assert_eq!(reading.usage.input, Some(20));
        assert_eq!(reading.usage.last, None);
        assert_eq!(reading.usage.cached, None);
        assert_eq!(reading.usage.reasoning, None);
    }

    #[test]
    fn recover_a_main_turn_from_attributed_usage_without_a_visible_start() {
        let row = serde_json::json!({"timestamp":"2026-12-23T17:55:27.444Z","type":"token_usage_record",
            "payload":{"thread_id":"main","turn_id":"turn","root_turn_id":"turn",
                       "thread_token_usage":{"total_tokens":12345678},
                       "turn_token_usage":{"total_tokens":5040},
                       "usage":{"total_tokens":40,"input_tokens":29,"output_tokens":11}}});
        let text = serde_json::to_vec(&row).unwrap();
        let e = activity(&text, "main").unwrap();
        assert!(activity(&text, "another").is_none());
        let first = activity(br#"{"timestamp":"2026-12-23T16:00:00Z","type":"event_msg","payload":{"type":"task_started","turn_id":"turn"}}"#, "main").unwrap();
        let follow = e.clone().follow(Some(&first));
        assert!(follow.started_at.is_some_and(|s| s < e.stamp));
        assert_eq!(e.clone().follow(Some(&follow)).started_at, first.started_at);
        assert_eq!(
            e.clone()
                .follow(Some(&Activity { turn: 19, ..first }))
                .started_at,
            None
        );
        assert!(e.started_at.is_none());
        let mut child = row.clone();
        child["payload"]["turn_id"] = serde_json::json!("child");
        assert!(activity(&serde_json::to_vec(&child).unwrap(), "main").is_none());
        let mut book = Ledger::default();
        book.tick(Some(e.stamp - 100), e.stamp + 5);
        let stream = book.stream(e.session).unwrap();
        let count = |n| Sample {
            total: Some(n),
            stamp: Some(e.stamp),
            order: e.stamp * 1000,
            usage: Usage {
                last: Some(40),
                ..Default::default()
            },
            ..Default::default()
        };
        stream.observe(&count(12300000));
        stream.activity(&e);
        stream.observe(&count(12300040));
        stream.activity(&e);
        stream.observe(&count(12300040));
        let mut out = Sample::default();
        book.publish(&mut out);
        assert_eq!(out.usage_turn, Some(e.turn));
        assert_eq!(out.usage.turn, Some(5040));
        assert_eq!(out.usage.output_60s, Some(11));
        assert_eq!(out.usage.week, Some(40));
        assert_eq!(out.usage.last, Some(40));
        book.stream(e.session).unwrap().activity(&Activity {
            mood: Mood::Done,
            reported: None,
            ..e
        });
        book.publish(&mut out);
        assert_eq!(out.usage.turn, None);
    }

    #[test]
    fn window_only_and_count_only_events_do_not_erase_each_other() {
        let limit=br#"{"timestamp":"2026-12-23T17:55:27Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"limit_id":"codex","primary":{"window_minutes":10080,"used_percent":47.0}}}}"#;
        let count=br#"{"timestamp":"2026-12-23T17:55:28Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":760}}}}"#;
        for (a, b) in [
            (limit.as_slice(), count.as_slice()),
            (count.as_slice(), limit.as_slice()),
        ] {
            let mut out = Sample::default();
            out.merge(sample(a).unwrap());
            out.merge(sample(b).unwrap());
            assert_eq!(out.total, Some(760));
            assert_eq!(out.limits.unwrap().lines_at(1798048529).unwrap().len(), 2);
        }
    }

    #[test]
    fn use_only_cumulative_counts_from_selected_events() {
        let count = |line: &[u8]| sample(line).and_then(|s| s.total);
        assert_eq!(count(br#"{"type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":74}}}}"#), Some(74));
        assert_eq!(count(br#"{"type":"response_item","payload":{"type":"token_count","info":{"total_token_usage":{"total_tokens":74}}}}"#), None);
        assert_eq!(
            count(br#"{"type":"event_msg","payload":{"type":"token_count","info":null}}"#),
            None
        );
        assert!(Tail::selected(Path::new("ordinary.jsonl")).is_none());
    }

    #[test]
    fn recent_week_only_without_fabricating_five_hours() {
        let data=br#"{"timestamp":"2026-12-23T17:55:27.444Z","type":"event_msg","payload":{"type":"token_count","info":null,"rate_limits":{"limit_id":"codex","primary":{"window_minutes":10080,"used_percent":47.0,"resets_at":1798322328},"secondary":null}}}"#;
        let limits = sample(data).unwrap().limits.unwrap();
        let lines = limits.lines_at(1798048527).unwrap();
        assert!(lines[0].starts_with("Codex 快照"));
        assert_eq!(lines.len(), 2);
        assert!(lines[1].starts_with("7 天 余 53%"));
        assert!(limits.lines_at(1798048527 + 1801).is_none());
        assert!(limits.lines_at(1798048526).is_none());
    }

    #[test]
    fn unrelated_limits_and_conversation_content_are_ignored() {
        let data=br#"{"timestamp":"2026-12-23T17:55:27Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{"limit_id":"other","primary":{"window_minutes":300,"used_percent":1}}}}"#;
        assert!(sample(data).unwrap().limits.is_none());
        let wrong=br#"{"timestamp":"2026-12-23T17:55:27Z","type":"response_item","payload":{"type":"task_complete","turn_id":"x"}}"#;
        assert!(activity(wrong, "s").is_none());
        let aborted=br#"{"timestamp":"2026-12-23T17:55:27Z","type":"event_msg","payload":{"type":"turn_aborted","turn_id":"x"}}"#;
        let e = activity(aborted, "s").unwrap();
        assert_eq!(e.turn, fingerprint(("s".to_owned(), "x".to_owned())));
        assert_eq!(e.mood, Mood::Interrupted);
    }

    #[test]
    fn lifecycle_errors_after_long_replies_and_subagent_turns() {
        let mut row = serde_json::json!({"timestamp":"2026-12-23T17:55:27Z","type":"event_msg",
            "payload":{"type":"task_complete","turn_id":"root","root_turn_id":"root",
                       "last_agent_message":"x".repeat(120_000)}});
        let parse = |data: &serde_json::Value| {
            activity(&serde_json::to_vec(data).unwrap(), "id").map(|e| e.mood)
        };
        assert_eq!(parse(&row), Some(Mood::Done));
        row["payload"]["error"] = serde_json::json!({"message":"redacted"});
        assert_eq!(parse(&row), Some(Mood::Error));
        row["payload"]["turn_id"] = serde_json::json!("child");
        assert!(
            activity(&serde_json::to_vec(&row).unwrap(), "id")
                .unwrap()
                .child
        );
        let aborted=br#"{"timestamp":"2026-12-23T17:55:27Z","type":"event_msg","payload":{"type":"turn_aborted"}}"#;
        assert_eq!(activity(aborted, "s").unwrap().mood, Mood::Interrupted);
    }
}
