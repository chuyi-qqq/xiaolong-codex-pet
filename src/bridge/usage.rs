use super::rollout::{Activity, Sample};
use super::{Mood, Usage};
use serde::Deserialize;
use std::collections::HashMap;

#[derive(Deserialize)]
pub(super) struct Request {
    total_tokens: Option<u64>,
    input_tokens: Option<u64>,
    cached_input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    reasoning_output_tokens: Option<u64>,
}

impl Request {
    pub(super) fn detail(self) -> Usage {
        let input = self.input_tokens;
        let output = self.output_tokens;
        let last = self.total_tokens.or_else(|| input?.checked_add(output?));
        // Both detail counters are subsets, never additions to the request.
        Usage {
            last,
            input,
            cached: self
                .cached_input_tokens
                .filter(|v| input.is_some_and(|n| *v <= n)),
            output,
            reasoning: self
                .reasoning_output_tokens
                .filter(|v| output.is_some_and(|n| *v <= n)),
            ..Default::default()
        }
    }
}

struct Current {
    id: u64,
    started: u64,
    count: Option<u64>,
    reported: bool,
}

#[derive(Default)]
pub(super) struct Stream {
    offset: u64,
    previous: Option<u64>,
    seen: Option<(u64, Usage)>,
    reported: Option<(u64, Usage)>,
    closed: Option<u64>,
    order: u64,
    turn: Option<Current>,
    weekly: Option<u64>,
    // One bucket per second; keep no response IDs, content or per-request trace.
    recent_output: Vec<(u64, u64)>,
    monday: Option<u64>,
    now: u64,
}

fn add(value: &mut Option<u64>, amount: u64) {
    *value = Some(value.unwrap_or(0).saturating_add(amount));
}

impl Stream {
    // Re-selecting a session after it left the open tails must not
    // re-charge old snapshots. A skipped interval may hide a turn boundary.
    pub(super) fn advance(&mut self, start: u64, end: u64) -> bool {
        if end <= self.offset {
            return false;
        }
        if start > self.offset {
            self.previous = None;
            self.turn = None;
        }
        self.offset = end;
        true
    }

    pub(super) fn activity(&mut self, e: &Activity) {
        if e.child || e.stamp > self.now {
            return;
        }
        if e.mood == Mood::Working {
            if self.closed == Some(e.turn)
                || self
                    .turn
                    .as_ref()
                    .is_some_and(|t| t.id != e.turn && e.stamp < t.started)
            {
                return;
            }
            if !self.turn.as_ref().is_some_and(|t| t.id == e.turn) {
                self.turn = Some(Current {
                    id: e.turn,
                    started: e.stamp,
                    count: None,
                    reported: false,
                });
            }
            if let (Some(report), Some(turn)) =
                (e.reported.filter(|r| r.turn.is_some()), &mut self.turn)
            {
                // turn_token_usage is already cumulative. It is independent
                // of the token_count baseline and can recover a truncated start.
                if !turn.reported || report.turn > turn.count {
                    if let Some(n) = report.output.filter(|n| {
                        report.last.is_none_or(|total| *n <= total) && self.now - e.stamp < 60
                    }) {
                        self.recent_output
                            .retain(|(ts, _)| self.now.saturating_sub(*ts) < 60);
                        if let Some((_, sum)) =
                            self.recent_output.iter_mut().find(|(t, _)| *t == e.stamp)
                        {
                            *sum = sum.saturating_add(n);
                        } else {
                            self.recent_output.push((e.stamp, n));
                        }
                    }
                    turn.reported = true;
                    turn.count = report.turn;
                    self.reported = Some((e.stamp * 1000, report));
                }
            }
        } else if e.session_abort() {
            if self.turn.as_ref().is_some_and(|t| t.started <= e.stamp) {
                self.closed = self.turn.take().map(|t| t.id);
            }
        } else {
            self.closed = Some(e.turn);
            if self.turn.as_ref().is_some_and(|t| t.id == e.turn) {
                self.turn = None;
            }
        }
    }

    pub(super) fn observe(&mut self, sample: &Sample) {
        let Some(stamp) = sample.stamp.filter(|s| *s <= self.now) else {
            return;
        };
        if sample.order < self.order {
            return;
        }
        self.order = sample.order;
        let detail = sample.usage;
        let old = self.previous;
        let change = match (old, sample.total) {
            (Some(prev), Some(total)) => {
                self.previous = Some(total);
                // A rate update can repeat last_token_usage verbatim. A reset
                // establishes a new baseline, not a billable request.
                if total <= prev {
                    return;
                }
                total - prev
            }
            (_, total) => {
                if let Some(total) = total {
                    self.previous = Some(total);
                }
                let Some(last) = detail.last.filter(|v| *v > 0) else {
                    return;
                };
                if total.is_some_and(|n| last > n)
                    || self.seen.is_some_and(|(_, prior)| prior == detail)
                {
                    return;
                }
                if total.is_none() {
                    self.previous = old.and_then(|n| n.checked_add(last));
                }
                last
            }
        };
        self.seen = Some((sample.order, detail));
        // The first snapshot of a truncated stream can describe a request
        // before Monday or before task_started. Only charge a proven delta.
        if old.is_none() && sample.total.is_some_and(|n| Some(n) != detail.last) {
            return;
        }
        if self.monday.is_some_and(|m| stamp >= m) {
            add(&mut self.weekly, change);
        }
        if let Some(turn) = self
            .turn
            .as_mut()
            .filter(|turn| !turn.reported && stamp >= turn.started)
        {
            add(&mut turn.count, change);
        }
    }
}

#[derive(Default)]
pub(super) struct Ledger {
    streams: HashMap<u64, Stream>,
    monday: Option<u64>,
    now: u64,
}

impl Ledger {
    pub(super) fn tick(&mut self, monday: Option<u64>, now: u64) {
        self.now = now;
        if monday.is_some() && self.monday != monday {
            self.monday = monday;
            self.streams.retain(|_, stream| {
                stream.weekly = None;
                now.saturating_sub(stream.now) < 86400
            });
        }
    }

    pub(super) fn stream(&mut self, id: u64) -> Option<&mut Stream> {
        // Keep only bounded, numeric book-keeping after a file is closed.
        if self.streams.len() >= 1024 && !self.streams.contains_key(&id) {
            return None;
        }
        let stream = self.streams.entry(id).or_default();
        stream.now = self.now;
        stream.monday = self.monday;
        Some(stream)
    }

    pub(super) fn turn_totals(&self) -> Vec<(u64, u64)> {
        self.streams
            .values()
            .filter_map(|s| s.turn.as_ref())
            .filter_map(|t| Some((t.id, t.count?)))
            .collect()
    }

    pub(super) fn publish(&self, sample: &mut Sample) {
        let mut usage = self
            .streams
            .values()
            .flat_map(|s| [s.reported, s.seen])
            .flatten()
            .max_by_key(|(stamp, _)| *stamp)
            .map(|(_, detail)| detail)
            .unwrap_or_default();
        for amount in self.streams.values().filter_map(|s| s.weekly) {
            add(&mut usage.week, amount);
        }
        for (ts, n) in self.streams.values().flat_map(|s| &s.recent_output) {
            if self.now.checked_sub(*ts).is_some_and(|age| age < 60) {
                add(&mut usage.output_60s, *n);
            }
        }
        let current = self
            .streams
            .values()
            .filter_map(|s| s.turn.as_ref())
            .max_by_key(|turn| turn.started);
        sample.usage_turn = current.map(|t| t.id);
        usage.turn = current.and_then(|t| t.count);
        sample.usage = usage;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(stamp: u64, total: Option<u64>, last: Option<u64>) -> Sample {
        Sample {
            stamp: Some(stamp),
            order: stamp * 1000,
            total,
            usage: Usage {
                last,
                ..Default::default()
            },
            ..Default::default()
        }
    }
    fn state(ledger: &Ledger) -> Usage {
        let mut sample = Sample::default();
        ledger.publish(&mut sample);
        sample.usage
    }
    fn start(child: bool) -> Activity {
        Activity {
            session: 7,
            turn: 9,
            root: 9,
            child,
            mood: Mood::Working,
            stamp: 105,
            started_at: Some(105),
            reported: None,
        }
    }

    #[test]
    fn late_terminal_does_not_erase_another_turn() {
        let mut book = Ledger::default();
        book.tick(Some(0), 160);
        let s = book.stream(7).unwrap();
        s.activity(&Activity {
            reported: Some(Usage {
                turn: Some(71),
                ..Default::default()
            }),
            ..start(false)
        });
        s.activity(&Activity {
            turn: 8,
            mood: Mood::Done,
            stamp: 120,
            ..start(false)
        });
        s.activity(&Activity {
            turn: 7,
            stamp: 100,
            ..start(false)
        });
        assert_eq!(book.turn_totals(), vec![(9, 71)]);
    }

    #[test]
    fn last_minute_is_bounded_and_does_not_mix_usage_sources() {
        let mut book = Ledger::default();
        book.tick(Some(0), 160);
        let record = |stamp, turn, output| Activity {
            stamp,
            reported: Some(Usage {
                turn: Some(turn),
                output: Some(output),
                last: Some(750),
                ..Default::default()
            }),
            ..start(false)
        };
        let stream = book.stream(7).unwrap();
        stream.activity(&record(100, 800, 100));
        stream.activity(&record(101, 1550, 300));
        stream.activity(&record(101, 1550, 300));
        stream.activity(&record(101, 2300, 60));
        stream.activity(&record(145, 1200, 500));
        stream.activity(&record(159, 3100, 600));
        stream.activity(&record(175, 4100, 100));
        stream.activity(&Activity {
            child: true,
            ..record(160, 4500, 400)
        });
        stream.activity(&Activity {
            mood: Mood::Done,
            stamp: 160,
            ..start(false)
        });
        assert_eq!(state(&book).output_60s, Some(960));
        book.tick(Some(0), 161);
        assert_eq!(state(&book).output_60s, Some(600));
        book.tick(Some(0), 219);
        assert_eq!(state(&book).output_60s, None);
    }
    #[test]
    fn charge_only_observed_deltas_and_reject_duplicate_snapshots() {
        let mut book = Ledger::default();
        book.tick(Some(100), 190);
        let s = book.stream(7).unwrap();
        s.observe(&request(90, Some(4000), Some(222)));
        s.observe(&request(101, Some(4020), Some(20)));
        s.activity(&start(false));
        s.observe(&request(106, Some(4020), Some(20)));
        s.observe(&request(107, Some(4040), Some(20)));
        s.observe(&request(108, Some(4060), Some(20)));
        s.observe(&request(109, Some(4060), Some(20)));
        s.observe(&request(191, Some(6060), Some(2000)));
        s.observe(&request(99, Some(5000), Some(980)));
        assert_eq!(state(&book).week, Some(60));
        assert_eq!(state(&book).turn, Some(40));
        assert_eq!(state(&book).last, Some(20));
        book.stream(7).unwrap().activity(&Activity {
            mood: Mood::Done,
            ..start(false)
        });
        assert_eq!(state(&book).turn, None);
    }

    #[test]
    fn reopening_a_session_does_not_charge_the_same_tail_twice() {
        let mut book = Ledger::default();
        book.tick(Some(100), 190);
        for id in 1..9 {
            let s = book.stream(id).unwrap();
            assert!(s.advance(0, 100));
            s.observe(&request(135, Some(23), Some(23)));
        }
        let s = book.stream(1).unwrap();
        assert!(!s.advance(0, 100));
        assert!(s.advance(100, 120));
        s.observe(&request(141, Some(43), None));
        assert_eq!(state(&book).week, Some(8 * 23 + 20));
        book.tick(Some(200), 225);
        assert_eq!(state(&book).week, None);
        book.stream(1)
            .unwrap()
            .observe(&request(201, Some(51), None));
        assert_eq!(state(&book).week, Some(8));
    }

    #[test]
    fn no_session_total_as_a_task_or_week_and_no_subagent_task() {
        let mut book = Ledger::default();
        book.tick(Some(100), 190);
        let s = book.stream(7).unwrap();
        s.activity(&start(false));
        s.observe(&request(106, Some(100000), Some(500)));
        assert_eq!(state(&book).turn, None);
        assert_eq!(state(&book).week, None);
        assert_eq!(state(&book).last, Some(500));
        let s = book.stream(7).unwrap();
        s.observe(&request(108, Some(100100), Some(100)));
        assert_eq!(state(&book).turn, Some(100));
        let s = book.stream(7).unwrap();
        s.advance(200000, 200100);
        s.activity(&start(true));
        s.observe(&request(120, None, Some(60)));
        s.observe(&request(121, None, Some(60)));
        s.observe(&request(122, None, Some(45)));
        assert_eq!(state(&book).turn, None);
        assert_eq!(state(&book).week, Some(205));
    }
}
