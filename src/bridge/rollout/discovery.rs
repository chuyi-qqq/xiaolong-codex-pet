use super::*;
use std::cmp::Reverse;
use std::collections::HashMap;

// The writer can hold a rollout open for hours without publishing a new mtime.
// Probe changed files once. Neither file growth nor a timestamp starts a task.
const PROBE_BYTES: u64 = 8192;
const PROBE_BUDGET: usize = 256;

#[derive(Clone, Copy, Default)]
pub(super) struct Hint {
    stamp: u64,
    main: bool,
    terminal: bool,
}

impl Hint {
    pub(super) fn event(e: &Activity) -> Self {
        Self {
            stamp: e.stamp,
            main: !e.child && e.mood == Mood::Working,
            terminal: e.mood != Mood::Working,
        }
    }

    fn read(path: &Path) -> Option<Self> {
        #[derive(Deserialize)]
        struct Envelope<'a> {
            timestamp: &'a str,
        }
        let mut file = open(path)?;
        let size = file.metadata().ok()?.len();
        let start = size.saturating_sub(PROBE_BYTES);
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut buf = vec![0; (size - start) as usize];
        file.read_exact(&mut buf).ok()?;
        let mut hint = Self::default();
        let id = session_id(path)?;
        for line in buf
            .split_inclusive(|b| *b == b'\n')
            .skip(usize::from(start != 0))
        {
            if !line.ends_with(b"\n") {
                break;
            }
            if let Some(event) = activity(line, id) {
                hint = Self::event(&event);
            } else if !hint.main && !hint.terminal {
                if let Ok(row) = serde_json::from_slice::<Envelope>(line) {
                    hint.stamp = hint.stamp.max(utc(row.timestamp).unwrap_or_default());
                }
            }
        }
        Some(hint)
    }
}

struct Entry {
    size: u64,
    modified: u64,
    hint: Hint,
}

#[derive(Default)]
pub(super) struct Discovery {
    cache: HashMap<PathBuf, Entry>,
    pub(super) desktop_since: Option<u64>,
}

impl Discovery {
    pub(super) fn recent(
        &mut self,
        root: &Path,
        tails: &[(PathBuf, Tail)],
        today: &SYSTEMTIME,
        days: u64,
    ) -> Vec<PathBuf> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let recent = |stamp| {
            now.checked_sub(stamp)
                .is_some_and(|age| age < super::super::QUIET_SECS)
        };
        let rank = |h: Hint, changed: bool, fallback: bool| {
            let current = self
                .desktop_since
                .is_some_and(|start| (start..=now).contains(&h.stamp));
            if h.main
                && (recent(h.stamp)
                    || (current && now.saturating_sub(h.stamp) < super::super::TOOL_WAIT_LIMIT))
            {
                3
            } else if changed {
                2
            } else if recent(h.stamp) || fallback || (current && !h.terminal) {
                1
            } else {
                0
            }
        };
        let mut candidates = Vec::new();
        let mut budget = PROBE_BUDGET;
        let mut old = if days == DISCOVERY_DAYS {
            std::mem::take(&mut self.cache)
        } else {
            HashMap::new()
        };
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
                let Some(id) = name
                    .to_str()
                    .and_then(|s| s.strip_prefix("rollout-"))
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
                let path = entry.path();
                let Ok(meta) = path.symlink_metadata() else {
                    continue;
                };
                if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                    continue;
                }
                let size = meta.len();
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|m| m.duration_since(UNIX_EPOCH).ok())
                    .unwrap_or_default()
                    .as_secs();
                let previous = old.remove(&path).or_else(|| self.cache.remove(&path));
                let grew = previous.as_ref().is_some_and(|p| size > p.size);
                let unseen = previous.is_none();
                let tail = tails.iter().find(|(p, _)| *p == path).map(|(_, t)| t);
                let cached = previous.filter(|p| p.size == size && p.modified == modified);
                let hint = if let Some(t) = tail.filter(|t| t.offset <= size) {
                    Some(t.hint())
                } else if let Some(p) = cached {
                    Some(p.hint)
                } else if budget > 0 {
                    budget -= 1;
                    Hint::read(&path)
                } else {
                    None
                };
                let oversized = unseen && size >= PROBE_BYTES && hint.is_some_and(|h| h.stamp == 0);
                if let Some(hint) = hint {
                    self.cache.insert(
                        path.clone(),
                        Entry {
                            size,
                            modified,
                            hint,
                        },
                    );
                }
                let hint = hint.unwrap_or_default();
                let changed =
                    grew || tail.is_some_and(|t| t.read_size.is_some_and(|last| size > last));
                let rank = rank(hint, changed, recent(modified) || oversized);
                if rank > 0 || age < 2 || tail.is_some() {
                    candidates.push((rank, hint.stamp.min(now), modified.min(now), path));
                }
            }
        }
        // Keep following resumed sessions between wide passes.
        if days < DISCOVERY_DAYS {
            for (path, t) in tails {
                if path.starts_with(root) && !candidates.iter().any(|(_, _, _, p)| p == path) {
                    let h = t.hint();
                    candidates.push((rank(h, false, false), h.stamp, 0, path.clone()));
                }
            }
        }
        candidates
            .sort_unstable_by_key(|(rank, stamp, modified, _)| Reverse((*rank, *stamp, *modified)));
        candidates
            .into_iter()
            .take(MAX_TAILS)
            .enumerate()
            .take_while(|(i, (rank, ..))| *i < 4 || *rank > 0)
            .map(|(_, (_, _, _, path))| path)
            .collect()
    }
}
