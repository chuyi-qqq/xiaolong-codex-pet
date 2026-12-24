#![windows_subsystem = "windows"]

#[path = "../bridge/wire.rs"]
mod wire;

use serde::Deserialize;
use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::sync::mpsc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Storage::FileSystem::{SECURITY_ANONYMOUS, SECURITY_SQOS_PRESENT};
use wire::{fingerprint, Event, Outcome, Packet};

#[derive(Deserialize)]
struct Usage {
    total_tokens: Option<u64>,
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct Hook {
    hook_event_name: Event,
    session_id: String,
    turn_id: String,
    request_id: Option<String>,
    attempt_number: Option<u32>,
    response_id: Option<String>,
    token_usage: Option<Usage>,
    status: Option<Outcome>,
}

fn packet(data: &[u8]) -> Option<Packet> {
    // serde skips prompt, cwd, tool payloads, assistant messages and errors.
    let h: Hook = serde_json::from_slice(data).ok()?;
    if h.session_id.is_empty() || h.turn_id.is_empty() {
        return None;
    }
    let turn = fingerprint((&h.session_id, h.turn_id));
    let mut msg = Packet {
        turn,
        session: Some(fingerprint(h.session_id)),
        event: h.hook_event_name,
        request: None,
        tokens: None,
        outcome: None,
    };
    if msg.event == Event::PostModelRequest {
        msg.outcome = h.status;
        msg.request = h
            .request_id
            .filter(|id| !id.is_empty())
            .map(|id| fingerprint((turn, id, h.attempt_number)))
            .or_else(|| {
                h.response_id
                    .filter(|id| !id.is_empty())
                    .map(|id| fingerprint((turn, id)))
            });
        msg.tokens = h.token_usage.and_then(|u| {
            u.total_tokens
                .or_else(|| Some(u.input_tokens?.saturating_add(u.output_tokens?)))
        });
    }
    Some(msg)
}

fn forward() -> Option<()> {
    let test = std::env::args()
        .nth(1)
        .and_then(|s| s.strip_prefix("--test-pipe=")?.parse().ok());
    let name = wire::pipe_name(test)?;
    let mut raw = Vec::new();
    let mut input = std::io::stdin().lock().take(4 * 1024 * 1024);
    input.read_to_end(&mut raw).ok()?;
    if input.limit() == 0 {
        return None;
    }
    let bytes = serde_json::to_vec(&packet(&raw)?).ok()?;
    drop(raw);
    // A busy or missing reader drops this event. Never wait for another instance.
    let mut pipe = OpenOptions::new()
        .write(true)
        .security_qos_flags(SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS)
        .open(name)
        .ok()?;
    pipe.write_all(&bytes).ok()
}

fn main() {
    let started = Instant::now();
    std::panic::set_hook(Box::new(|_| {}));
    let (finished, wait) = mpsc::channel();
    if std::thread::Builder::new()
        .spawn(move || {
            forward();
            let _ = finished.send(());
        })
        .is_ok()
    {
        let _ = wait.recv_timeout(Duration::from_millis(45).saturating_sub(started.elapsed()));
    }
    // A stalled stdin or pipe must not delay Codex or report an error.
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_fields_never_enter_packet() {
        let input = br#"{"hook_event_name":"PostModelRequest","session_id":"secret","turn_id":"secret","request_id":"secret","status":"completed","token_usage":{"input_tokens":9,"output_tokens":4,"cached_input_tokens":4},"prompt":"secret","tool_input":{"command":"secret"},"tool_response":"secret","error":"secret"}"#;
        let msg = packet(input).unwrap();
        assert_eq!(msg.session, Some(fingerprint("secret")));
        assert_eq!(msg.tokens, Some(13));
        assert!(!serde_json::to_string(&msg).unwrap().contains("secret"));
        assert!(packet(b"{}").is_none());
        assert!(packet(b"bad").is_none());
    }
}
