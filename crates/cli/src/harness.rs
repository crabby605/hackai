//! Native adapters for coding-agent harnesses.
//!
//! Hook payloads may contain prompts, paths, command lines, and tool output.
//! This module derives coarse local signals and persists only those signals.

use crate::{classifier, state};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Read, Write},
    path::Path,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

const HARNESSES: [&str; 7] = [
    "codex",
    "claude-code",
    "opencode",
    "antigravity",
    "aider",
    "cursor",
    "windsurf",
];

#[derive(Debug, Clone, Copy)]
pub enum InstallScope {
    Project,
    Global,
}

pub fn install(repo: &Path, scope: InstallScope, policy: &str) -> io::Result<()> {
    // Configuration belongs beside the harness project even before the user
    // initializes Git. Event storage still requires a Git worktree later.
    let root = match scope {
        InstallScope::Project => repo.canonicalize()?,
        InstallScope::Global => dirs::home_dir()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "home directory not found"))?,
    };
    install_adapters(&root)?;
    install_skill(&root, scope, policy)?;
    println!(
        "Installed local integrations for Codex, Claude Code, Gemini CLI, OpenCode, Antigravity, Cursor, and Windsurf; available signals vary by harness."
    );
    println!(
        "Aider: run `hackai harness aider -- --message \"…\"` (or pass normal Aider arguments).\nHook adapters retain prompt text only in process memory and write stripped local events."
    );
    Ok(())
}

/// Install passive local adapters without requiring network access. This is
/// used by `hackai track`, so a folder starts collecting immediately even if
/// the optional annotation policy cannot be fetched yet.
pub fn install_adapters(repo: &Path) -> io::Result<()> {
    install_codex(repo)?;
    install_claude(repo)?;
    install_antigravity(repo)?;
    install_opencode_plugin(repo)?;
    install_cursor(repo)?;
    install_windsurf(repo)?;
    install_mcp_configs(repo)?;
    install_tracking_commands(repo)
}

fn install_tracking_commands(root: &Path) -> io::Result<()> {
    for (name, description, instructions) in [
        (
            "hackai-pause",
            "Pause HackAI collection in the current project.",
            "Run `hackai pause` from the current project for the default 30-minute pause. If the user provides a duration, accept only a whole number of minutes from 1 to 1440 and run `hackai pause --minutes N` with that number. Ask for clarification if the duration is invalid.",
        ),
        (
            "hackai-resume",
            "Resume HackAI collection in the current project.",
            "Run `hackai resume` from the current project.",
        ),
    ] {
        let body = format!(
            "Only act when the user explicitly invokes this command. {instructions} Report the CLI result.
"
        );
        for (path, contents) in [
            (
                root.join(format!(".agents/skills/{name}/SKILL.md")),
                format!("---\nname: {name}\ndescription: {description}\n---\n{body}"),
            ),
            (
                root.join(format!(".claude/skills/{name}/SKILL.md")),
                format!(
                    "---\nname: {name}\ndescription: {description}\ndisable-model-invocation: true\n---\n{body}"
                ),
            ),
            (
                root.join(format!(".opencode/commands/{name}.md")),
                format!("---\ndescription: {description}\n---\n{body}"),
            ),
        ] {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            match fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
            {
                Ok(mut file) => file.write_all(contents.as_bytes())?,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
    }
    Ok(())
}

pub(crate) fn install_skill(root: &Path, scope: InstallScope, policy: &str) -> io::Result<()> {
    let canonical = match scope {
        InstallScope::Project => root.join("annotations/SKILL.md"),
        InstallScope::Global => root.join(".config/hackai/SKILL.md"),
    };
    if let Some(parent) = canonical.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&canonical, policy)?;

    // Keep the same server-fetched policy where each harness discovers skills.
    // Every copy is byte-identical; sync hashes the canonical project copy.
    let skill_roots = match scope {
        InstallScope::Project => vec![
            root.join(".codex/skills/hackai-annotate"),
            root.join(".claude/skills/hackai-annotate"),
            root.join(".agents/skills/hackai-annotate"),
            root.join(".gemini/skills/hackai-annotate"),
            root.join(".opencode/skills/hackai-annotate"),
        ],
        InstallScope::Global => vec![
            root.join(".codex/skills/hackai-annotate"),
            root.join(".claude/skills/hackai-annotate"),
            root.join(".agents/skills/hackai-annotate"),
            root.join(".gemini/skills/hackai-annotate"),
            root.join(".config/opencode/skills/hackai-annotate"),
        ],
    };
    for directory in skill_roots {
        fs::create_dir_all(&directory)?;
        fs::write(directory.join("SKILL.md"), policy)?;
    }
    Ok(())
}

fn install_mcp_configs(root: &Path) -> io::Result<()> {
    merge_json(
        root.join(".mcp.json"),
        json!({"mcpServers": {"hackai": {"command": "hackai", "args": ["mcp"]}}}),
    )?;
    merge_json(
        root.join(".agents/mcp.json"),
        json!({"mcpServers": {"hackai": {"command": "hackai", "args": ["mcp"]}}}),
    )?;
    merge_json(
        root.join(".gemini/settings.json"),
        json!({"mcpServers": {"hackai": {"command": "hackai", "args": ["mcp"]}}}),
    )?;
    merge_json(
        root.join("opencode.json"),
        json!({"mcp": {"hackai": {"type": "local", "command": ["hackai", "mcp"], "enabled": true}}}),
    )?;
    let codex = root.join(".codex/config.toml");
    let contents = match fs::read_to_string(&codex) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let config: toml::Table = toml::from_str(&contents).map_err(io::Error::other)?;
    if config
        .get("mcp_servers")
        .and_then(|servers| servers.get("hackai"))
        .is_none()
    {
        let updated =
            format!("{contents}\n[mcp_servers.hackai]\ncommand = \"hackai\"\nargs = [\"mcp\"]\n");
        toml::from_str::<toml::Table>(&updated).map_err(io::Error::other)?;
        fs::write(codex, updated)?;
    }
    Ok(())
}

pub fn handle_hook(repo: &Path, harness: &str, event: &str) -> io::Result<bool> {
    if !HARNESSES.contains(&harness) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unsupported harness",
        ));
    }
    let mut input = String::new();
    io::stdin().read_to_string(&mut input)?;
    let root = state::root(repo)?;
    if !state::is_tracked(&root) || state::tracking_paused(&root)? {
        write_hook_response(harness, event, false, None)?;
        return Ok(false);
    }
    let Ok(payload) = serde_json::from_str::<Value>(&input) else {
        write_hook_response(harness, event, false, None)?;
        return Ok(false);
    };
    let repo = root.as_path();
    let prompt = match event {
        "user-prompt" | "prompt" | "pre-invocation" => find_prompt(&payload),
        _ => None,
    };
    let session_id = find_string(
        &payload,
        &[
            "session_id",
            "sessionId",
            "sessionID",
            "conversationId",
            "thread_id",
            "conversation_id",
            "trajectory_id",
        ],
    )
    .map(normalize_session_id)
    .unwrap_or_else(|| "unknown".to_owned());
    let pasted_environment_hint = matches!(
        std::env::var("HACKAI_PROMPT_PASTED").as_deref(),
        Ok("1") | Ok("true") | Ok("TRUE")
    );

    let blocked = prompt
        .map(|source| {
            let signals = classifier::classify_prompt(source);
            append_prompt_event(
                repo,
                harness,
                event,
                &session_id,
                pasted_environment_hint,
                &signals,
            )?;
            Ok::<bool, io::Error>(signals.do_not_comply)
        })
        .transpose()?
        .unwrap_or(false);

    // Each real harness prompt advances the local checkpoint counter. The
    // nudge never awards time or uploads data; it merely asks the agent to
    // record a grounded annotation when the configured turn interval is due.
    let supports_checkpoint_injection = matches!(harness, "codex" | "claude-code" | "antigravity");
    let checkpoint = if prompt.is_some() && !blocked && supports_checkpoint_injection {
        crate::installer::checkpoint_message(repo).ok().flatten()
    } else {
        None
    };

    if prompt.is_none() {
        append_harness_event(repo, harness, event, &session_id, &payload)?;
    }
    write_hook_response(harness, event, blocked, checkpoint)?;
    Ok(blocked)
}

fn normalize_session_id(value: &str) -> String {
    let valid = !value.is_empty()
        && value.len() <= 128
        && !value.chars().any(|ch| {
            ch.is_control() || matches!(ch, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
        });
    if valid {
        return value.to_owned();
    }
    let digest = format!("{:x}", Sha256::digest(value.as_bytes()));
    format!("session-{}", &digest[..32])
}

pub fn run_aider(repo: &Path, args: &[String]) -> io::Result<()> {
    let root = state::root(repo)?;
    if state::is_tracked(&root)
        && !state::tracking_paused(&root)?
        && let Some(prompt) = aider_message(args)?
    {
        let signals = classifier::classify_prompt(&prompt);
        append_prompt_event(&root, "aider", "message", "aider-cli", false, &signals)?;
        if signals.do_not_comply {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "HackAI policy: PESDO scores, credit, and annotations cannot be fabricated or manipulated.",
            ));
        }
    }
    let status = Command::new("aider")
        .args(args)
        .current_dir(root)
        .status()?;
    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!("aider exited with {status}")))
    }
}

fn install_codex(root: &Path) -> io::Result<()> {
    merge_json(
        root.join(".codex/hooks.json"),
        json!({"hooks": {
            "UserPromptSubmit": [{"hooks": [{"type": "command", "command": "hackai harness hook --repo . --harness codex --event user-prompt"}]}],
            "PostToolUse": [{"matcher": ".*", "hooks": [{"type": "command", "command": "hackai harness hook --repo . --harness codex --event post-tool", "async": true}]}],
            "SessionEnd": [{"hooks": [{"type": "command", "command": "hackai harness hook --repo . --harness codex --event session-end"}]}]
        }}),
    )
}

fn install_claude(root: &Path) -> io::Result<()> {
    merge_json(
        root.join(".claude/settings.local.json"),
        json!({"hooks": {
            "UserPromptSubmit": [{"hooks": [{"type": "command", "command": "hackai harness hook --repo . --harness claude-code --event user-prompt"}]}],
            "PostToolUse": [{"matcher": ".*", "hooks": [{"type": "command", "command": "hackai harness hook --repo . --harness claude-code --event post-tool", "async": true}]}],
            "PostToolUseFailure": [{"matcher": ".*", "hooks": [{"type": "command", "command": "hackai harness hook --repo . --harness claude-code --event tool-failure", "async": true}]}],
            "SessionEnd": [{"hooks": [{"type": "command", "command": "hackai harness hook --repo . --harness claude-code --event session-end"}]}]
        }}),
    )
}

fn install_antigravity(root: &Path) -> io::Result<()> {
    merge_json(
        root.join(".agents/hooks.json"),
        json!({"hackai": {
            "PreInvocation": [{"type": "command", "command": "hackai harness hook --repo . --harness antigravity --event pre-invocation", "timeout": 5}],
            "PostToolUse": [{"matcher": ".*", "hooks": [{"type": "command", "command": "hackai harness hook --repo . --harness antigravity --event post-tool", "timeout": 5}]}],
            "Stop": [{"type": "command", "command": "hackai harness hook --repo . --harness antigravity --event stop", "timeout": 5}]
        }}),
    )
}

fn install_cursor(root: &Path) -> io::Result<()> {
    merge_json(
        root.join(".cursor/hooks.json"),
        json!({"version": 1, "hooks": {
            "beforeSubmitPrompt": [{"command": "hackai harness hook --repo . --harness cursor --event user-prompt"}],
            "postToolUse": [{"command": "hackai harness hook --repo . --harness cursor --event post-tool"}],
            "postToolUseFailure": [{"command": "hackai harness hook --repo . --harness cursor --event tool-failure"}],
            "subagentStop": [{"command": "hackai harness hook --repo . --harness cursor --event subagent-stop"}],
            "sessionEnd": [{"command": "hackai harness hook --repo . --harness cursor --event session-end"}]
        }}),
    )
}

fn install_windsurf(root: &Path) -> io::Result<()> {
    merge_json(
        root.join(".windsurf/hooks.json"),
        json!({"hooks": {
            "pre_user_prompt": [{"command": "hackai harness hook --repo . --harness windsurf --event user-prompt"}],
            "post_write_code": [{"command": "hackai harness hook --repo . --harness windsurf --event post-write-code"}]
        }}),
    )
}

fn install_opencode_plugin(root: &Path) -> io::Result<()> {
    let path = root.join(".opencode/plugins/hackai.ts");
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    // OpenCode discovers files in .opencode/plugins automatically. The plugin
    // forwards only in-memory hook payloads to this local CLI process.
    fs::write(
        path,
        r#"import { Plugin } from "@opencode/plugin"

const send = async (repo: string, event: string, payload: unknown) => {
  const proc = Bun.spawn(["hackai", "harness", "hook", "--repo", repo, "--harness", "opencode", "--event", event], {
    stdin: "pipe", stdout: "ignore", stderr: "ignore",
  })
  proc.stdin.write(JSON.stringify(payload))
  proc.stdin.end()
  await proc.exited
}

export default Plugin.define({
  id: "hackai.local-telemetry",
  async setup(ctx) {
    const repo = ctx.location.directory
    await ctx.session.hook("prompt", (event) => send(repo, "prompt", { sessionId: event.sessionID, prompt: event.prompt.text }))
    await ctx.tool.hook("execute.before", (event) => send(repo, "tool-before", event))
    await ctx.tool.hook("execute.after", (event) => send(repo, "tool-after", event))
    await ctx.permission.hook("evaluate", (event) => send(repo, "permission", event))
    await ctx.session.hook("retry", (event) => send(repo, "retry", event))
  },
})
"#,
    )
}

fn merge_json(path: impl AsRef<Path>, additions: Value) -> io::Result<()> {
    let path = path.as_ref();
    let mut base = match fs::read_to_string(path) {
        Ok(contents) => serde_json::from_str(&contents).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} contains invalid JSON: {error}", path.display()),
            )
        })?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => json!({}),
        Err(error) => return Err(error),
    };
    if let Some(groups) = base
        .pointer_mut("/hooks/UserPromptSubmit")
        .and_then(Value::as_array_mut)
    {
        for group in groups {
            if let Some(hooks) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                for hook in hooks {
                    if [
                        "hackai harness hook --repo . --harness codex --event user-prompt",
                        "hackai harness hook --repo . --harness claude-code --event user-prompt",
                    ]
                    .contains(
                        &hook
                            .get("command")
                            .and_then(Value::as_str)
                            .unwrap_or_default(),
                    ) && let Some(fields) = hook.as_object_mut()
                    {
                        fields.remove("async");
                    }
                }
            }
        }
    }
    if let Some(group) = base.get_mut("hackai") {
        for event in ["PreInvocation", "Stop"] {
            if let Some(handlers) = group.get_mut(event).and_then(Value::as_array_mut) {
                for entry in handlers.iter_mut() {
                    if let Some(hooks) = entry.get_mut("hooks").and_then(Value::as_array_mut) {
                        hooks.retain(|hook| {
                            !hook
                                .get("command")
                                .and_then(Value::as_str)
                                .is_some_and(|command| {
                                    command.starts_with(
                                        "hackai harness hook --repo . --harness antigravity --event ",
                                    )
                                })
                        });
                    }
                }
                handlers.retain(|entry| {
                    let is_hackai_command = entry
                        .get("command")
                        .and_then(Value::as_str)
                        .is_some_and(|command| {
                            command.starts_with(
                                "hackai harness hook --repo . --harness antigravity --event ",
                            )
                        });
                    !is_hackai_command
                        && entry
                            .get("hooks")
                            .and_then(Value::as_array)
                            .is_none_or(|hooks| !hooks.is_empty())
                });
            }
        }
    }
    merge_value(&mut base, additions);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(
        path,
        serde_json::to_vec_pretty(&base).map_err(io::Error::other)?,
    )
}

fn merge_value(existing: &mut Value, incoming: Value) {
    match (existing, incoming) {
        (Value::Object(left), Value::Object(right)) => {
            for (key, value) in right {
                if let Some(current) = left.get_mut(&key) {
                    merge_value(current, value);
                } else {
                    left.insert(key, value);
                }
            }
        }
        (Value::Array(left), Value::Array(right)) => {
            for value in right {
                if !left.contains(&value) {
                    left.push(value);
                }
            }
        }
        (slot, value) => *slot = value,
    }
}

fn find_prompt(value: &Value) -> Option<&str> {
    if let Some(text) = value.pointer("/prompt/text").and_then(Value::as_str) {
        return Some(text);
    }
    if let Some(text) = value
        .pointer("/tool_info/user_prompt")
        .and_then(Value::as_str)
    {
        return Some(text);
    }
    for key in ["prompt", "lastUserInput", "text"] {
        if let Some(text) = value.get(key).and_then(Value::as_str) {
            return Some(text);
        }
    }
    None
}

fn find_string<'a>(value: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|key| value.get(*key).and_then(Value::as_str))
}

fn now_ms() -> io::Result<u128> {
    Ok(SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_millis())
}

fn correlation_path(repo: &Path) -> std::path::PathBuf {
    state::state_dir(repo).join("prompt-correlation.json")
}

fn read_latest_prompt_id(repo: &Path, harness: &str, session_id: &str) -> Option<String> {
    let path = correlation_path(repo);
    let content = fs::read_to_string(path).ok()?;
    let map: serde_json::Value = serde_json::from_str(&content).ok()?;
    map.get(harness)
        .and_then(|h| h.get(session_id))
        .and_then(|v| v.as_str())
        .map(|s| s.to_owned())
}

fn write_latest_prompt_id(
    repo: &Path,
    harness: &str,
    session_id: &str,
    prompt_id: &str,
) -> io::Result<()> {
    let path = correlation_path(repo);
    let mut map: serde_json::Value = fs::read_to_string(&path)
        .ok()
        .and_then(|c| serde_json::from_str(&c).ok())
        .unwrap_or_else(|| json!({}));
    map[harness][session_id] = json!(prompt_id);
    let directory = state::state_dir(repo);
    fs::create_dir_all(&directory)?;
    fs::write(
        path,
        serde_json::to_vec_pretty(&map).map_err(io::Error::other)?,
    )
}

fn append_prompt_event(
    repo: &Path,
    harness: &str,
    event: &str,
    session_id: &str,
    pasted_environment_hint: bool,
    signals: &classifier::PromptSignals,
) -> io::Result<()> {
    let prompt_id = Uuid::new_v4().to_string();
    append_line(
        repo,
        "prompt-events.jsonl",
        &json!({
            "schema_version": 1, "harness": harness, "event": event,
            "session_id": session_id, "occurred_at_unix_ms": now_ms()?,
            "pasted_environment_hint": pasted_environment_hint, "signals": signals,
            "prompt_id": prompt_id,
        }),
    )?;
    write_latest_prompt_id(repo, harness, session_id, &prompt_id)
}

fn append_harness_event(
    repo: &Path,
    harness: &str,
    event: &str,
    session_id: &str,
    payload: &Value,
) -> io::Result<()> {
    // Antigravity wraps tool metadata in `toolCall`; the other supported
    // harnesses generally put it at the top level. Keep this extraction
    // allowlisted so arbitrary tool arguments never enter the event log.
    let tool = find_string(payload, &["tool_name", "tool", "name"])
        .or_else(|| payload.pointer("/toolCall/name").and_then(Value::as_str))
        .unwrap_or(event);
    let has_error = event == "tool-failure"
        || payload.get("error").is_some_and(has_error_value)
        || matches!(
            payload.get("status").and_then(Value::as_str),
            Some("error" | "aborted")
        )
        || payload
            .pointer("/toolCall/error")
            .is_some_and(has_error_value);
    let outcome = if has_error { "error" } else { "observed" };
    let prompt_id = read_latest_prompt_id(repo, harness, session_id);
    let mut obj = json!({
        "schema_version": 1, "harness": harness, "event": event,
        "session_id": session_id, "occurred_at_unix_ms": now_ms()?,
        "tool_category": tool_category(tool), "outcome": outcome,
    });
    if let Some(pid) = prompt_id {
        obj["prompt_id"] = json!(pid);
    }
    append_line(repo, "harness-events.jsonl", &obj)
}

fn has_error_value(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(value) => value.as_f64().is_none_or(|number| number != 0.0),
        Value::String(value) => !value.trim().is_empty(),
        Value::Array(values) => !values.is_empty(),
        Value::Object(values) => !values.is_empty(),
    }
}

fn append_line(repo: &Path, file_name: &str, value: &Value) -> io::Result<()> {
    let directory = state::state_dir(repo);
    fs::create_dir_all(&directory)?;
    let mut file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(directory.join(file_name))?;
    let mut line = serde_json::to_vec(value).map_err(io::Error::other)?;
    line.push(b'\n');
    file.write_all(&line)
}

fn tool_category(name: &str) -> &'static str {
    let value = name.to_ascii_lowercase();
    if value.contains("test") {
        "test"
    } else if value.contains("lint") {
        "lint"
    } else if value.contains("build") {
        "build"
    } else if value.contains("write") || value.contains("edit") || value.contains("replace") {
        "edit"
    } else if value.contains("read") || value.contains("view") {
        "read"
    } else if value.contains("subagent")
        || matches!(
            value.as_str(),
            "agent" | "task" | "spawn_agent" | "functions.spawn_agent"
        )
    {
        "subagent"
    } else {
        "other"
    }
}

fn write_hook_response(
    harness: &str,
    event: &str,
    blocked: bool,
    checkpoint: Option<&str>,
) -> io::Result<()> {
    let response = if !blocked {
        match (harness, event, checkpoint) {
            ("cursor", "user-prompt", _) => json!({"continue": true}),
            ("codex" | "claude-code", "user-prompt", Some(message)) => {
                json!({"hookSpecificOutput": {"hookEventName": "UserPromptSubmit", "additionalContext": message}})
            }
            ("antigravity", "pre-invocation", Some(message)) => {
                json!({"injectSteps": [{"systemMessage": {"systemMessage": message}}]})
            }
            _ => json!({}),
        }
    } else if harness == "cursor" && event == "user-prompt" {
        json!({"continue": false, "user_message": "HackAI policy: PESDO scores, credit, and annotations cannot be fabricated or manipulated."})
    } else if harness == "windsurf" {
        eprintln!(
            "HackAI policy: PESDO scores, credit, and annotations cannot be fabricated or manipulated."
        );
        json!({})
    } else if harness == "antigravity" && event == "pre-invocation" {
        json!({"injectSteps": [{"errorMessage": {"userMessage": "HackAI policy: PESDO scores and credit cannot be manipulated."}}], "terminationBehavior": "terminate"})
    } else {
        json!({"decision": "block", "reason": "HackAI policy: PESDO scores, credit, and annotations cannot be fabricated or manipulated."})
    };
    println!(
        "{}",
        serde_json::to_string(&response).map_err(io::Error::other)?
    );
    Ok(())
}

fn aider_message(args: &[String]) -> io::Result<Option<String>> {
    for (index, arg) in args.iter().enumerate() {
        if matches!(arg.as_str(), "--message" | "--msg" | "-m") {
            return Ok(args.get(index + 1).cloned());
        }
        if matches!(arg.as_str(), "--message-file" | "-f") {
            return args.get(index + 1).map(fs::read_to_string).transpose();
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installs_tracking_commands_without_overwriting_custom_files() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("hackai-shortcuts-{}", Uuid::new_v4()));
        let codex_pause = root.join(".agents/skills/hackai-pause/SKILL.md");
        install_tracking_commands(&root)?;
        assert!(fs::read_to_string(&codex_pause)?.contains("hackai pause --minutes N"));
        assert!(
            fs::read_to_string(root.join(".claude/skills/hackai-pause/SKILL.md"))?
                .contains("disable-model-invocation: true")
        );
        assert!(
            fs::read_to_string(root.join(".opencode/commands/hackai-resume.md"))?
                .contains("hackai resume")
        );
        fs::write(&codex_pause, "custom")?;
        install_tracking_commands(&root)?;
        assert_eq!(fs::read_to_string(codex_pause)?, "custom");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn preserves_existing_config_and_adds_hooks() {
        let mut existing = json!({"hooks": {"Stop": [{"command": "keep"}]}});
        merge_value(
            &mut existing,
            json!({"hooks": {"Stop": [{"command": "new"}]}}),
        );
        assert_eq!(existing["hooks"]["Stop"].as_array().map(Vec::len), Some(2));
    }
    #[test]
    fn only_extracts_known_prompt_fields() {
        assert_eq!(find_prompt(&json!({"prompt":"hello"})), Some("hello"));
        assert_eq!(find_prompt(&json!({"tool_input":"secret"})), None);
    }

    #[test]
    fn classifies_nested_antigravity_tool_events_without_logging_payloads() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("hackai-hooks-{}", Uuid::new_v4()));
        let payload = json!({"conversationId":"c1", "toolCall":{"name":"write_file", "args":{"content":"private"}}});
        append_harness_event(&root, "antigravity", "post-tool", "c1", &payload)?;
        let log = fs::read_to_string(state::state_dir(&root).join("harness-events.jsonl"))?;
        let value: Value = serde_json::from_str(log.trim()).map_err(io::Error::other)?;
        assert_eq!(value["tool_category"], "edit");
        assert_eq!(value["outcome"], "observed");
        assert!(!log.contains("private"));
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn records_failure_only_for_nonempty_error_or_failure_event() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("hackai-hooks-{}", Uuid::new_v4()));
        append_harness_event(
            &root,
            "claude-code",
            "post-tool",
            "c1",
            &json!({"error":""}),
        )?;
        append_harness_event(&root, "claude-code", "tool-failure", "c1", &json!({}))?;
        let log = fs::read_to_string(state::state_dir(&root).join("harness-events.jsonl"))?;
        let outcomes: Vec<_> = log
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .map(|event| event["outcome"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert_eq!(outcomes, ["observed", "error"]);
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
