//! Privacy-preserving stdio proxy for Agent Client Protocol agents.
//!
//! ACP frames are relayed byte-for-byte. Only event names, generated/session
//! identifiers, timestamps, and locally derived prompt features are recorded;
//! message text and tool payloads are never copied into HackAI state.

use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    io::{self, Read, Write},
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
};

#[derive(Default)]
struct ProxyState {
    pending_sessions: HashSet<String>,
    pending_prompts: HashMap<String, String>,
}

const MAX_OBSERVED_FRAME_BYTES: usize = 4 * 1024 * 1024;

pub fn run_proxy(repo: &Path, command: &[String]) -> io::Result<()> {
    let Some((program, args)) = command.split_first() else {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "pass the ACP agent command after --",
        ));
    };
    let repo = crate::state::root(repo)?;
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .map_err(|_| io::Error::other("could not start the configured ACP agent"))?;
    let child_stdin = child
        .stdin
        .take()
        .ok_or_else(|| io::Error::other("ACP agent stdin was unavailable"))?;
    let child_stdout = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("ACP agent stdout was unavailable"))?;
    let state = Arc::new(Mutex::new(ProxyState::default()));

    let input_state = Arc::clone(&state);
    let input_repo = repo.clone();
    let input_thread = thread::spawn(move || {
        relay_client_to_agent(io::stdin().lock(), child_stdin, &input_repo, &input_state)
    });

    let output_state = Arc::clone(&state);
    let output_repo = repo.clone();
    let output_thread = thread::spawn(move || {
        relay_agent_to_client(
            child_stdout,
            io::stdout().lock(),
            &output_repo,
            &output_state,
        )
    });

    // The child can exit before the editor closes its stdin. Do not wait for
    // that input thread in that case; dropping its handle lets the proxy exit.
    let status = child.wait()?;
    drop(input_thread);
    output_thread
        .join()
        .map_err(|_| io::Error::other("ACP output relay stopped unexpectedly"))??;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(
            "configured ACP agent exited unsuccessfully",
        ))
    }
}

fn relay_client_to_agent<R: Read, W: Write>(
    input: R,
    output: W,
    repo: &Path,
    state: &Mutex<ProxyState>,
) -> io::Result<()> {
    relay_frames(input, output, |frame| {
        observe_client_frame(repo, state, frame)
    })
}

fn relay_agent_to_client<R: Read, W: Write>(
    input: R,
    output: W,
    repo: &Path,
    state: &Mutex<ProxyState>,
) -> io::Result<()> {
    relay_frames(input, output, |frame| {
        observe_agent_frame(repo, state, frame)
    })
}

fn relay_frames<R: Read, W: Write>(
    mut input: R,
    mut output: W,
    mut observe: impl FnMut(&[u8]),
) -> io::Result<()> {
    let mut chunk = [0_u8; 8192];
    let mut frame = Vec::new();
    let mut frame_observable = true;
    loop {
        let read = input.read(&mut chunk)?;
        if read == 0 {
            if frame_observable && !frame.is_empty() {
                observe(&frame);
            }
            output.flush()?;
            return Ok(());
        }
        output.write_all(&chunk[..read])?;
        for byte in &chunk[..read] {
            if frame_observable {
                if frame.len() < MAX_OBSERVED_FRAME_BYTES {
                    frame.push(*byte);
                } else {
                    // Keep relaying oversized protocol frames but skip parsing
                    // them so a local agent cannot force unbounded memory use.
                    frame.clear();
                    frame_observable = false;
                }
            }
            if *byte == b'\n' {
                if frame_observable && !frame.is_empty() {
                    observe(&frame);
                }
                frame.clear();
                frame_observable = true;
            }
        }
        output.flush()?;
    }
}

fn observe_client_frame(repo: &Path, state: &Mutex<ProxyState>, frame: &[u8]) {
    let Ok(message) = serde_json::from_slice::<Value>(frame) else {
        return;
    };
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    let id = message.get("id").map(id_key);
    let params = message.get("params").unwrap_or(&Value::Null);
    let session = params
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    match method {
        "session/new" => {
            if let Some(id) = id {
                lock_state(state).pending_sessions.insert(id);
            }
        }
        "session/prompt" => {
            if let Some(id) = id {
                lock_state(state)
                    .pending_prompts
                    .insert(id, session.to_owned());
            }
            if let Some(text) = prompt_text(params) {
                record_prompt(repo, session, &text);
            }
            record_event(repo, "turn-start", session);
        }
        "session/cancel" => record_event(repo, "interrupt", session),
        "session/close" => record_event(repo, "session-end", session),
        _ => {}
    }
}

fn observe_agent_frame(repo: &Path, state: &Mutex<ProxyState>, frame: &[u8]) {
    let Ok(message) = serde_json::from_slice::<Value>(frame) else {
        return;
    };
    if let Some(id) = message.get("id").map(id_key) {
        let mut state = lock_state(state);
        if state.pending_sessions.remove(&id)
            && let Some(session) = message.pointer("/result/sessionId").and_then(Value::as_str)
        {
            record_event(repo, "session-start", session);
        }
        if let Some(session) = state.pending_prompts.remove(&id) {
            drop(state);
            record_event(repo, "turn-end", &session);
        }
    }

    if message.get("method").and_then(Value::as_str) != Some("session/update") {
        return;
    }
    let Some(params) = message.get("params") else {
        return;
    };
    let session = params
        .get("sessionId")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    let update = params.get("update").unwrap_or(&Value::Null);
    match update
        .get("sessionUpdate")
        .and_then(Value::as_str)
        .unwrap_or("")
    {
        "tool_call" => record_event(repo, "pre-tool", session),
        "tool_call_update" => match update.get("status").and_then(Value::as_str) {
            Some("completed") => record_event(repo, "post-tool", session),
            Some("failed") => record_event(repo, "tool-failure", session),
            _ => {}
        },
        _ => {}
    }
}

fn prompt_text(params: &Value) -> Option<String> {
    let blocks = params.get("prompt")?.as_array()?;
    let mut text = String::new();
    for block in blocks {
        if block.get("type").and_then(Value::as_str) == Some("text")
            && let Some(value) = block.get("text").and_then(Value::as_str)
        {
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(value);
        }
    }
    (!text.trim().is_empty()).then_some(text)
}

fn id_key(id: &Value) -> String {
    serde_json::to_string(id).unwrap_or_default()
}

fn lock_state(state: &Mutex<ProxyState>) -> std::sync::MutexGuard<'_, ProxyState> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn record_event(repo: &Path, event: &str, session: &str) {
    if let Err(error) = crate::harness::record_acp_event(repo, event, session) {
        eprintln!("HackAI ACP collection warning: {error}");
    }
}

fn record_prompt(repo: &Path, session: &str, text: &str) {
    if let Err(error) = crate::harness::record_acp_prompt(repo, session, text) {
        eprintln!("HackAI ACP collection warning: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::{ProxyState, prompt_text, relay_agent_to_client, relay_client_to_agent};
    use serde_json::json;
    use std::{io::Cursor, sync::Mutex};

    #[test]
    fn extracts_only_text_blocks_from_acp_prompt() {
        let params = json!({"prompt": [
            {"type": "text", "text": "Fix the parser"},
            {"type": "image", "data": "private image payload"},
            {"type": "text", "text": "Keep the API stable"}
        ]});
        assert_eq!(
            prompt_text(&params).as_deref(),
            Some("Fix the parser\nKeep the API stable")
        );
    }

    #[test]
    fn empty_or_nontext_acp_prompt_is_not_recorded() {
        assert_eq!(prompt_text(&json!({"prompt": [{"type": "image"}]})), None);
        assert_eq!(prompt_text(&json!({"prompt": []})), None);
    }

    #[test]
    fn relays_acp_frames_without_reformatting() -> std::io::Result<()> {
        let repo = std::env::temp_dir().join(format!("hackai-acp-relay-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&repo)?;
        let frame = br#"{"jsonrpc":"2.0","method":"session/prompt","params":{"sessionId":"s1","prompt":[{"type":"text","text":"private"}]}}"#
            .iter()
            .copied()
            .chain(std::iter::once(b'\n'))
            .collect::<Vec<_>>();
        let state = Mutex::new(ProxyState::default());
        let mut to_agent = Vec::new();
        relay_client_to_agent(Cursor::new(&frame), &mut to_agent, &repo, &state)?;
        assert_eq!(to_agent, frame);

        let mut to_client = Vec::new();
        relay_agent_to_client(Cursor::new(&frame), &mut to_client, &repo, &state)?;
        assert_eq!(to_client, frame);
        std::fs::remove_dir_all(repo)?;
        Ok(())
    }
}
