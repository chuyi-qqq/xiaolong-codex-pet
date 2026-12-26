use super::{rollout, Core};
use serde::Deserialize;
use std::sync::{mpsc, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Deserialize)]
pub(super) struct Window {
    used_percent: f64,
    window_minutes: u32,
    resets_at: Option<u64>,
}

#[derive(Clone)]
pub(super) struct Limits {
    windows: Vec<Window>,
    pub(super) stamp: u64,
}

impl Limits {
    pub(super) fn observed(windows: impl IntoIterator<Item = Window>, stamp: u64) -> Option<Self> {
        let windows: Vec<_> = windows
            .into_iter()
            .filter(|w| {
                (0.0..=100.0).contains(&w.used_percent) && matches!(w.window_minutes, 300 | 10080)
            })
            .collect();
        (!windows.is_empty()).then_some(Self { windows, stamp })
    }

    pub(super) fn lines(&self) -> Option<Vec<String>> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        self.lines_at(now)
    }

    pub(super) fn lines_at(&self, now: u64) -> Option<Vec<String>> {
        let age = now.checked_sub(self.stamp)?;
        if age > 1800 {
            return None;
        }
        let when = if age < 60 {
            "刚刚".to_owned()
        } else {
            format!("{} 分钟前", age / 60)
        };
        let mut lines = vec![format!("Codex 快照 · {when}")];
        for (mins, title) in [(300, "5 小时"), (10080, "7 天")] {
            let Some(w) = self
                .windows
                .iter()
                .find(|w| w.window_minutes == mins && w.resets_at.is_none_or(|at| at > now))
            else {
                continue;
            };
            let reset = match w.resets_at {
                Some(at) => {
                    let seconds = at - now;
                    format!(
                        "{}:{:02}:{:02}",
                        seconds / 3600,
                        (seconds / 60) % 60,
                        seconds % 60
                    )
                }
                None => "时间未知".into(),
            };
            lines.push(format!(
                "{title} 余 {:.0}% · {reset}",
                100.0 - w.used_percent
            ));
        }
        (lines.len() > 1).then_some(lines)
    }
}

pub(super) fn worker(core: Weak<Core>, rx: mpsc::Receiver<bool>) {
    let mut source = None::<rollout::Tracker>;
    let mut refresh = true;
    let mut epoch = 0;
    let mut names = super::tasks::Titles::default();
    let mut sidebar = super::sidebar::Monitor::default();
    let mut background = rollout::background::Monitor::default();
    loop {
        let Some(c) = core.upgrade() else {
            break;
        };
        let (enabled, checks) = {
            let m = c.model();
            if m.local_epoch != epoch {
                epoch = m.local_epoch;
                source = None;
                names = super::tasks::Titles::default();
            }
            (
                m.local_enabled,
                (m.local_enabled && m.titles_enabled && m.sidebar_enabled)
                    .then_some(m.sidebar_epoch),
            )
        };
        if enabled {
            let tracker = source.get_or_insert_with(rollout::Tracker::new);
            let (sample, events) = tracker.update(refresh);
            let signals = background.poll(
                checks.and_then(|_| tracker.desktop.identity()),
                &tracker.tracked,
            );
            let totals = tracker.turn_totals();
            let mut m = c.model();
            if m.local_enabled && m.local_epoch == epoch {
                m.track(&tracker.tracked);
                m.tools.clone_from(&tracker.tools);
                m.per_task = totals;
                m.file_tokens = sample.total;
                m.usage = sample.usage;
                m.usage_turn = sample.usage_turn;
                m.usage_stamp = sample.stamp;
                m.recorded = sample.limits;
                for event in events {
                    m.observe(event);
                }
                if checks == Some(m.sidebar_epoch) {
                    for signal in signals {
                        m.desktop_signal(signal);
                    }
                }
                m.reconcile(&tracker.replies);
                let sessions = m.names_needed();
                drop(m);
                let titles = names.get(sessions, refresh);
                let mut model = c.model();
                if model.titles_enabled && model.local_enabled && model.local_epoch == epoch {
                    model.titles = titles
                }
                drop(model);
                sidebar.poll(&c);
            }
        } else {
            source = None;
            background = rollout::background::Monitor::default();
        }
        // Let the last sender disconnect when the GUI closes. While disabled
        // there is no periodic wake-up and no open session handle.
        drop(c);
        refresh = if enabled {
            match rx.recv_timeout(Duration::from_secs(2)) {
                Ok(refresh) => refresh,
                Err(mpsc::RecvTimeoutError::Timeout) => false,
                Err(_) => break,
            }
        } else {
            let Ok(refresh) = rx.recv() else {
                break;
            };
            refresh
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_display_live_windows_including_zero_remaining() {
        let window = |mins, reset| Window {
            window_minutes: mins,
            used_percent: 100.0,
            resets_at: Some(reset),
        };
        let limits = Limits::observed([window(300, 102), window(10080, 104)], 100).unwrap();
        assert_eq!(limits.lines_at(100).unwrap().len(), 3);
        assert_eq!(
            limits.lines_at(102).unwrap(),
            ["Codex 快照 · 刚刚", "7 天 余 0% · 0:00:02"]
        );
        assert!(limits.lines_at(104).is_none());
        let short = Limits::observed([window(300, 120)], 100).unwrap();
        assert_eq!(
            short.lines_at(100).unwrap(),
            ["Codex 快照 · 刚刚", "5 小时 余 0% · 0:00:20"]
        );
    }

    #[test]
    fn unsupported_windows_cannot_become_quota() {
        let window = Window {
            used_percent: 4.0,
            window_minutes: 15,
            resets_at: None,
        };
        assert!(Limits::observed([window], 100).is_none());
    }
}
