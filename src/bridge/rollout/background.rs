//! Optional signals emitted by the running Windows desktop app, independent
//! of sidebar rendering. They can refine a known turn, never create one.
use super::{
    dated, days_before, direct, fingerprint, local_home, open, utc, GetLocalTime, SYSTEMTIME,
};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

const WINDOW: u64 = 256 * 1024;
const FINISH:&[u8]=b" info [electron-message-handler] [desktop-notifications] received turn-complete conversationId=";
const WORK: &[u8] = b" info [host-app-server-manager] Reasoning summary item completed itemId=";

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub(in crate::bridge) struct Signal {
    pub session: u64,
    pub turn: u64,
    pub stamp: u64,
    pub ended: bool,
}

fn uuid(s: &[u8]) -> Option<&str> {
    if s.len() != 36
        || !s.iter().enumerate().all(|(i, b)| match i {
            8 | 13 | 18 | 23 => *b == b'-',
            _ => b.is_ascii_digit() || (b'a'..=b'f').contains(b),
        })
    {
        return None;
    }
    std::str::from_utf8(s).ok()
}

fn signal(line: &[u8], main: bool) -> Option<Signal> {
    let line = line.strip_suffix(b"\n")?;
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    if line.len() > 4096 {
        return None;
    }
    let payload = line
        .get(24..)?
        .strip_prefix(if main { FINISH } else { WORK })?;
    // Only decode the timestamp and the two opaque IDs. Do not parse text
    // between them or accept an embedded log string from another component.
    let (fields, id) = payload.split_at_checked(payload.len().checked_sub(36)?)?;
    let tail = fields.strip_suffix(b" turnId=")?;
    let turn = uuid(id)?;
    let session = if main {
        if !tail.get(36..)?.starts_with(b" rendererWebContentsId=")
            || tail.windows(8).any(|s| s == b" turnId=")
        {
            return None;
        }
        uuid(tail.get(..36)?)?
    } else {
        let (prefix, id) = tail.split_at_checked(tail.len().checked_sub(36)?)?;
        if !prefix.ends_with(b" threadId=") {
            return None;
        }
        uuid(id)?
    };
    let stamp = utc(std::str::from_utf8(line.get(..24)?).ok()?)?;
    Some(Signal {
        session: fingerprint(session),
        turn: fingerprint((session, turn)),
        stamp,
        ended: main,
    })
}

fn name(s: &str) -> Option<(u64, u32)> {
    let base = s.strip_prefix("codex-desktop-")?.strip_suffix(".log")?;
    let (group, rest) = base.split_at_checked(36)?;
    let (pid, part) = rest.strip_prefix('-')?.split_once("-t0-i1-")?;
    let (time, segment) = part.split_once('-')?;
    if time.len() != 6
        || !time.bytes().all(|b| b.is_ascii_digit())
        || segment.is_empty()
        || !segment.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    Some((fingerprint(uuid(group.as_bytes())?), pid.parse().ok()?))
}

fn logs() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("USERPROFILE")?);
    // Respect isolated Codex homes, including installer and development tests.
    (local_home()? == home.join(".codex")).then(|| {
        home.join(r"AppData\Local\Packages\OpenAI.Codex_2p2nqsd0c76g0\LocalCache\Local\Codex\Logs")
    })
}

fn sources(root: &Path, today: &SYSTEMTIME, pid: u32, since: u64) -> Vec<(PathBuf, bool)> {
    let mut entries = Vec::new();
    // A long-lived app can keep appending under its original date.
    let uptime = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map_or(0, |d| d.as_secs().saturating_sub(since))
        / 86400;
    let days = [0, 1, uptime, uptime + 1];
    for (i, &days_back) in days.iter().enumerate() {
        if days[..i].contains(&days_back) {
            continue;
        }
        let Some(date) = days_before(today, days_back) else {
            continue;
        };
        let dir = dated(root, &date);
        if !direct(&dir) {
            continue;
        }
        let Ok(files) = dir.read_dir() else { continue };
        for f in files.take(256).flatten() {
            let Some((group, owner)) = f.file_name().to_str().and_then(name) else {
                continue;
            };
            let path = f.path();
            let Ok(meta) = path.symlink_metadata() else {
                continue;
            };
            if !meta.is_file() || !direct(&path) {
                continue;
            }
            let Some(created) = meta
                .created()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            else {
                continue;
            };
            if created.as_secs() >= since {
                entries.push((owner == pid, created, group, path));
            }
        }
    }
    // Renderer activity must come from the same launch as the verified
    // primary process. A filename, window title or process name alone is insufficient.
    entries.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)));
    let Some(&(true, _, current, _)) = entries.first() else {
        return Vec::new();
    };
    let mut remaining = [4, 2];
    entries
        .into_iter()
        .filter(|e| e.2 == current)
        .filter_map(|(main, _, _, path)| {
            let left = &mut remaining[usize::from(main)];
            if *left == 0 {
                return None;
            }
            *left -= 1;
            Some((path, main))
        })
        .collect()
}

#[derive(Default)]
struct Cursor {
    offset: u64,
    size: u64,
}

impl Cursor {
    fn read(&mut self, path: &Path, main: bool, mut accept: impl FnMut(Signal)) -> Option<()> {
        let mut file = open(path)?;
        let end = file.seek(SeekFrom::End(0)).ok()?;
        if end == self.size {
            return Some(());
        }
        let offset = if end < self.size { 0 } else { self.offset };
        let start = offset.max(end.saturating_sub(WINDOW));
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut bytes = vec![0; (end - start) as usize];
        file.read_exact(&mut bytes).ok()?;
        let mut pos = start;
        for line in bytes.split_inclusive(|b| *b == b'\n') {
            if !line.ends_with(b"\n") {
                break;
            }
            if pos != start || start == offset {
                if let Some(s) = signal(line, main) {
                    accept(s)
                }
            }
            pos += line.len() as u64;
        }
        self.size = end;
        self.offset = pos;
        Some(())
    }
}

#[derive(Default)]
pub(in crate::bridge) struct Monitor {
    owner: Option<(u32, u64)>,
    files: Vec<(PathBuf, bool, Cursor)>,
    checked: Option<Instant>,
}

impl Monitor {
    pub(in crate::bridge) fn poll(
        &mut self,
        owner: Option<(u32, u64)>,
        tracked: &[u64],
    ) -> Vec<Signal> {
        if owner != self.owner {
            *self = Self {
                owner,
                ..Self::default()
            };
        }
        let Some((pid, since)) = owner else {
            return Vec::new();
        };
        if tracked.is_empty() {
            return Vec::new();
        }
        if self.checked.is_none_or(|t| t.elapsed().as_secs() >= 30) {
            let Some(root) = logs() else {
                return Vec::new();
            };
            let mut today = SYSTEMTIME::default();
            unsafe { GetLocalTime(&mut today) };
            let mut old = std::mem::take(&mut self.files);
            self.files = sources(&root, &today, pid, since)
                .into_iter()
                .map(|(path, main)| {
                    if let Some(i) = old.iter().position(|(p, _, _)| p == &path) {
                        old.swap_remove(i)
                    } else {
                        (path, main, Cursor::default())
                    }
                })
                .collect();
            self.checked = Some(Instant::now());
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let mut latest = HashMap::<u64, Signal>::new();
        for (path, main, cursor) in &mut self.files {
            cursor.read(path, *main, |s| {
                if (since..=now).contains(&s.stamp)
                    && tracked.contains(&s.turn)
                    && latest
                        .get(&s.turn)
                        .is_none_or(|prev| (prev.stamp, prev.ended) < (s.stamp, s.ended))
                {
                    latest.insert(s.turn, s);
                }
            });
        }
        latest.into_values().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    fn id(n: u8) -> String {
        format!("{n:08x}-0000-0000-0000-{n:012x}")
    }
    fn notice() -> String {
        format!("2026-03-04T13:30:11.234Z info [electron-message-handler] [desktop-notifications] received turn-complete conversationId={} rendererWebContentsId=1 rendererWindowVisible=false turnId={}\r\n",id(1),id(2))
    }
    #[test]
    fn parse_only_strict_events_from_expected_process() {
        let work=format!("2026-03-04T13:30:10.234Z info [host-app-server-manager] Reasoning summary item completed itemId=xyz summary=ignored summaryPartCount=1 threadId={} turnId={}\n", id(1),id(2));
        let end = notice();
        let n = signal(end.as_bytes(), true).unwrap();
        let w = signal(work.as_bytes(), false).unwrap();
        assert!(n.ended && !w.ended);
        assert_eq!(n.session, fingerprint(id(1).as_str()));
        assert_eq!(n.turn, fingerprint((id(1).as_str(), id(2).as_str())));
        assert_eq!(n.turn, w.turn);
        assert_eq!(n.stamp, w.stamp + 1);
        assert!(signal(end.as_bytes(), false).is_none());
        assert!(signal(work.as_bytes(), true).is_none());
        for bad in [
            format!("x{end}"),
            end.replace(&id(2), "invalid"),
            end.replace("turn-complete", "turn-started"),
            end.replace(" turnId=", " turnId=wrong turnId="),
            end.trim_end().to_owned(),
        ] {
            assert!(signal(bad.as_bytes(), true).is_none());
        }
    }

    #[test]
    fn tail_ignores_torn_rows_and_recovers_after_truncation() {
        let path = std::env::temp_dir().join(format!(
            "background-{}-{}.log",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut file = std::fs::File::create_new(&path).unwrap();
        let mut tail = Cursor::default();
        let text = notice();
        file.write_all(&text.as_bytes()[..50]).unwrap();
        tail.read(&path, true, |_| panic!()).unwrap();
        file.write_all(&text.as_bytes()[50..]).unwrap();
        let mut hits = 0;
        tail.read(&path, true, |_| hits += 1).unwrap();
        tail.read(&path, true, |_| hits += 1).unwrap();
        assert_eq!(hits, 1);
        file.set_len(0).unwrap();
        file.seek(SeekFrom::Start(0)).unwrap();
        tail.read(&path, true, |_| panic!()).unwrap();
        file.write_all(text.as_bytes()).unwrap();
        tail.read(&path, true, |_| hits += 1).unwrap();
        assert_eq!(hits, 2);
    }

    #[test]
    fn only_current_launch_can_supply_activity() {
        let root = std::env::temp_dir().join(format!(
            "desktop-signals-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut today = SYSTEMTIME::default();
        unsafe { GetLocalTime(&mut today) };
        let dir = dated(&root, &today);
        std::fs::create_dir_all(&dir).unwrap();
        let make = |group, pid, thread| {
            std::fs::File::create_new(dir.join(format!(
                "codex-desktop-{}-{pid}-t{thread}-i1-120000-0.log",
                id(group)
            )))
            .unwrap()
        };
        make(1, 10, 0);
        make(1, 11, 0);
        make(1, 12, 5);
        make(2, 13, 0);
        let since = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            - 60;
        assert_eq!(sources(&root, &today, 10, since).len(), 2);
        assert!(sources(&root, &today, 20, since).is_empty());
        assert!(sources(&root, &today, 10, since + 120).is_empty());
    }
}
