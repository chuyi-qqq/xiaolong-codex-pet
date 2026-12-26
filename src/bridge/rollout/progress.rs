use super::{fingerprint, utc, Activity, Mood};
use serde::Deserialize;

const SETTLE: u64 = 12;

#[derive(Deserialize)]
struct Row<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    timestamp: &'a str,
    #[serde(borrow)]
    payload: Item<'a>,
}

#[derive(Deserialize)]
struct Item<'a> {
    #[serde(rename = "type")]
    kind: &'a str,
    role: Option<&'a str>,
    phase: Option<&'a str>,
    turn_id: Option<&'a str>,
    call_id: Option<&'a str>,
}

#[derive(Default)]
pub(super) struct Progress {
    // Only keep the turn fingerprint, time and whether trailing accounting arrived.
    answer: Option<(Option<u64>, u64, bool)>,
    tools: Vec<u64>,
}

impl Progress {
    pub(super) fn waiting(&self) -> bool {
        !self.tools.is_empty()
    }

    pub(super) fn signal(&mut self, next: &Activity, prior: Option<&Activity>) {
        if next.mood != Mood::Working || next.reported.is_none() {
            *self = Self::default();
            return;
        }
        if prior.is_some_and(|e| e.turn != next.turn) {
            self.tools.clear();
        }
        // The final assistant item normally precedes the request's usage row.
        // Allow exactly one adjacent matching report, including across two polls.
        self.answer = self.answer.and_then(|(turn, at, billed)| {
            (!billed
                && turn.is_none_or(|id| id == next.turn)
                && next.stamp.checked_sub(at).is_some_and(|d| d <= SETTLE))
            .then_some((Some(next.turn), at, true))
        });
    }

    pub(super) fn item(
        &mut self,
        line: &[u8],
        session: &str,
        prior: Option<&Activity>,
    ) -> Option<u64> {
        let row: Row<'_> = serde_json::from_slice(line).ok()?;
        let at = utc(row.timestamp)?;
        let p = row.payload;
        let key = p
            .turn_id
            .filter(|id| !id.is_empty())
            .map(|id| fingerprint((session, id)));
        let live = prior.filter(|e| e.mood == Mood::Working);
        if live.is_some_and(|e| at < e.stamp || key.is_some_and(|id| id != e.turn)) {
            return None;
        }
        let call = fingerprint(p.call_id.unwrap_or_default());
        match (row.kind, p.kind) {
            ("response_item", "message")
                if p.role == Some("assistant") && p.phase == Some("final_answer") =>
            {
                self.answer = Some((key.or_else(|| live.map(|e| e.turn)), at, false));
                self.tools.clear();
                return None;
            }
            ("response_item", "function_call" | "custom_tool_call" | "local_shell_call")
            | ("event_msg", "exec_command_begin") => {
                if self.tools.len() < 32 && !self.tools.contains(&call) {
                    self.tools.push(call);
                }
            }
            ("response_item", "function_call_output" | "custom_tool_call_output")
            | ("event_msg", "exec_command_end") => self.tools.retain(|id| *id != call),
            ("response_item", "message" | "reasoning") | ("event_msg", "user_message") => (),
            _ => return None,
        }
        self.answer = None;
        // A user message or context switch is not progress on the preceding turn.
        if p.kind == "user_message" || (p.kind == "message" && p.role != Some("assistant")) {
            return None;
        }
        Some(at)
    }

    pub(super) fn reply(&self, e: &Activity, now: u64) -> Option<u64> {
        let (turn, at, _) = self.answer?;
        let stamp = e.stamp.max(at);
        (turn == Some(e.turn)
            && e.mood == Mood::Working
            && stamp.saturating_sub(at) <= SETTLE
            && now.checked_sub(stamp).is_some_and(|age| age >= SETTLE))
        .then_some(stamp)
    }
}
