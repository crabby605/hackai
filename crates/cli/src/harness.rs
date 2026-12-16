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

const HARNESSES: [&str; 11] = [
    "codex",
    "claude-code",
    "gemini",
    "opencode",
    "antigravity",
    "aider",
    "cursor",
    "windsurf",
    "copilot",
    "cline",
    "amp",
];
const MAX_HOOK_INPUT_BYTES: u64 = 4_194_304;

#[derive(Debug, Clone, Copy)]
pub enum InstallScope {
    Project,
    Global,
}

#[derive(Debug, Default)]
pub struct AdapterInstallReport {
    pub t3_mcp_setup_error: Option<String>,
}

pub fn install(repo: &Path, scope: InstallScope, policy: &str) -> io::Result<()> {
    // Configuration belongs beside the harness project even before the user
    // initializes Git. Event storage still requires a Git worktree later.
    let root = match scope {
        InstallScope::Project => repo.canonicalize()?,
        InstallScope::Global => dirs::home_dir()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "home directory not found"))?,
    };
    let report = install_adapters_for_scope(&root, matches!(scope, InstallScope::Project))?;
    install_skill(&root, scope, policy)?;
    if let Some(error) = report.t3_mcp_setup_error {
        eprintln!("T3 Code MCP setup deferred: {error}");
    }
    println!(
        "Installed local integrations for Codex, Claude Code, Gemini CLI, OpenCode, Antigravity, Cursor, Windsurf, GitHub Copilot CLI, Cline, Amp, and T3 Code where supported; available signals vary by harness."
    );
    println!(
        "Aider: run `hackai harness aider -- --message \"…\"` (or pass normal Aider arguments).\nCline: workspace hooks are installed on macOS/Linux; enable Hooks in Cline settings if they are disabled. Existing hook scripts are preserved.\nT3 Code receives HackAI MCP tools from its environment settings. For ACP agents, use `hackai acp proxy --repo . -- <agent-command> [args...]` as the ACP client's launch command.\nHook adapters retain prompt text only in process memory and write stripped local events."
    );
    Ok(())
}

/// Install passive local adapters without requiring network access. This is
/// used by `hackai track`, so a folder starts collecting immediately even if
/// the optional annotation policy cannot be fetched yet.
pub fn install_adapters(repo: &Path) -> io::Result<AdapterInstallReport> {
    install_adapters_for_scope(repo, true)
}

fn install_adapters_for_scope(
    repo: &Path,
    project_scope: bool,
) -> io::Result<AdapterInstallReport> {
    // One unreadable config, such as JSON with comments, must not stop the rest.
    let report = |name: &str, result: io::Result<()>| {
        if let Err(error) = result {
            eprintln!("Skipped {name} setup: {error}");
        }
    };
    report("Codex", install_codex(repo));
    report("Claude Code", install_claude(repo, project_scope));
    report("Gemini CLI", install_gemini(repo));
    report("Antigravity", install_antigravity(repo));
    report("OpenCode", install_opencode_plugin(repo));
    report("Cursor", install_cursor(repo));
    report("Windsurf", install_windsurf(repo));
    report("GitHub Copilot CLI", install_copilot(repo));
    report("Amp", install_amp_plugin(repo));
    if project_scope {
        report("Cline", install_cline(repo));
    }
    report("MCP", install_mcp_configs(repo, !project_scope));
    let t3_mcp_setup_error = install_t3_mcp_config().err().map(|error| error.to_string());
    install_tracking_commands(repo)?;
    Ok(AdapterInstallReport { t3_mcp_setup_error })
}

/// T3 Code stores environment MCP servers outside the project. Install HackAI
/// there so T3's supported providers receive the same local MCP tools.
fn install_t3_mcp_config() -> io::Result<()> {
    let home = dirs::home_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "home directory not found"))?;
    let settings = home.join(".t3/userdata/settings.json");
    if let Ok(contents) = read_text_limited(&home, &settings, 1_048_576) {
        let config: Value = serde_json::from_str(&contents).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} contains invalid JSON: {error}", settings.display()),
            )
        })?;
        if config.pointer("/mcpServers/hackai").is_some() {
            return Ok(());
        }
    }
    merge_json(
        &home,
        settings,
        json!({"mcpServers": {"hackai": {"command": "hackai", "args": ["mcp"]}}}),
    )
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
            if !write_new_file(root, &path, contents.as_bytes())? {
                ensure_regular_existing_file(&path)?;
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
    write_managed_file(root, &canonical, policy.as_bytes())?;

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
        write_managed_file(root, &directory.join("SKILL.md"), policy.as_bytes())?;
    }

    // These harnesses load project rules/instructions rather than Agent Skills.
    // Keep a distinct managed file per harness and preserve user-authored files.
    let body = policy
        .split_once("\n---\n")
        .map_or(policy, |(_, body)| body.trim_start());
    let rule_targets = match scope {
        InstallScope::Project => vec![
            (
                root.join(".cursor/rules/hackai-annotate.mdc"),
                "---\ndescription: HackAI annotation checkpoints\nalwaysApply: true\n---\n",
            ),
            (
                root.join(".windsurf/rules/hackai-annotate.md"),
                "---\ntrigger: always_on\ndescription: HackAI annotation checkpoints\n---\n",
            ),
            (
                root.join(".github/instructions/hackai-annotate.instructions.md"),
                "---\napplyTo: \"**\"\n---\n",
            ),
            (root.join(".clinerules/hackai-annotate.md"), ""),
            (root.join(".roo/rules/hackai-annotate.md"), ""),
        ],
        InstallScope::Global => vec![
            (
                root.join(".cursor/rules/hackai-annotate.mdc"),
                "---\ndescription: HackAI annotation checkpoints\nalwaysApply: true\n---\n",
            ),
            (
                root.join(".copilot/instructions/hackai-annotate.instructions.md"),
                "---\napplyTo: \"**\"\n---\n",
            ),
        ],
    };
    for (path, frontmatter) in rule_targets {
        let contents = format!(
            "<!-- Managed by HackAI; local edits are preserved. -->\n{frontmatter}{body}\n"
        );
        write_additive_managed_file(root, &path, contents.as_bytes())?;
    }
    Ok(())
}

fn write_additive_managed_file(root: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    match write_new_file(root, path, bytes) {
        Ok(true) => return Ok(()),
        Ok(false) => {}
        Err(error) => return Err(error),
    }
    ensure_regular_existing_file(path)?;
    let existing = read_text_limited(root, path, 1_048_576)?;
    if existing.starts_with("<!-- Managed by HackAI; local edits are preserved. -->\n") {
        write_managed_file(root, path, bytes)?;
    }
    Ok(())
}

fn install_mcp_configs(root: &Path, global: bool) -> io::Result<()> {
    merge_json(
        root,
        root.join(".mcp.json"),
        json!({"mcpServers": {"hackai": {"command": "hackai", "args": ["mcp"]}}}),
    )?;
    merge_json(
        root,
        root.join(".cursor/mcp.json"),
        json!({"mcpServers": {"hackai": {"command": "hackai", "args": ["mcp"]}}}),
    )?;
    merge_json(
        root,
        root.join(".agents/mcp.json"),
        json!({"mcpServers": {"hackai": {"command": "hackai", "args": ["mcp"]}}}),
    )?;
    merge_json(
        root,
        root.join(".gemini/settings.json"),
        json!({"mcpServers": {"hackai": {"command": "hackai", "args": ["mcp"]}}}),
    )?;
    merge_json(
        root,
        root.join(".roo/mcp.json"),
        json!({"mcpServers": {"hackai": {"command": "hackai", "args": ["mcp"]}}}),
    )?;
    merge_json(
        root,
        root.join(".amp/settings.json"),
        json!({"amp.mcpServers": {"hackai": {"command": "hackai", "args": ["mcp"]}}}),
    )?;
    if global {
        merge_json(
            root,
            root.join(".copilot/mcp-config.json"),
            json!({"mcpServers": {"hackai": {"command": "hackai", "args": ["mcp"]}}}),
        )?;
        merge_json(
            root,
            root.join(".codeium/windsurf/mcp_config.json"),
            json!({"mcpServers": {"hackai": {"command": "hackai", "args": ["mcp"]}}}),
        )?;
    }
    // OpenCode reads global MCP config from ~/.config/opencode/opencode.json;
    // project config is opencode.json in the project root.
    let opencode_config = if global {
        root.join(".config/opencode/opencode.json")
    } else {
        root.join("opencode.json")
    };
    install_opencode_mcp(root, &opencode_config)?;
    let codex = root.join(".codex/config.toml");
    let contents = match read_text_limited(root, &codex, 1_048_576) {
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
        write_managed_file(root, &codex, updated.as_bytes())?;
    }
    Ok(())
}

/// OpenCode V2 reads MCP servers from `mcp.servers.<name>` and uses `disabled`
/// instead of `enabled`. Migrate the deprecated direct `mcp.<name>` entry so a
/// project does not end up with two definitions of the same local server.
fn install_opencode_mcp(root: &Path, path: &Path) -> io::Result<()> {
    ensure_safe_parent(root, path)?;
    let mut base = match read_text_limited(root, path, 1_048_576) {
        Ok(contents) => serde_json::from_str(&contents).map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} contains invalid JSON: {error}", path.display()),
            )
        })?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => json!({}),
        Err(error) => return Err(error),
    };
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} must contain a JSON object", path.display()),
        )
    };
    let mcp = base
        .as_object_mut()
        .ok_or_else(invalid)?
        .entry("mcp")
        .or_insert_with(|| json!({}));
    let mcp = mcp.as_object_mut().ok_or_else(invalid)?;
    mcp.remove("hackai");
    let servers = mcp.entry("servers").or_insert_with(|| json!({}));
    let servers = servers.as_object_mut().ok_or_else(invalid)?;
    servers.insert(
        "hackai".to_owned(),
        json!({"type": "local", "command": ["hackai", "mcp"]}),
    );
    write_managed_file(
        root,
        path,
        &serde_json::to_vec_pretty(&base).map_err(io::Error::other)?,
    )
}

pub fn handle_hook(repo: &Path, harness: &str, event: &str) -> io::Result<bool> {
    if !HARNESSES.contains(&harness) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unsupported harness",
        ));
    }
    let mut input = Vec::new();
    io::stdin()
        .take(MAX_HOOK_INPUT_BYTES + 1)
        .read_to_end(&mut input)?;
    if input.len() as u64 > MAX_HOOK_INPUT_BYTES {
        write_hook_response(harness, event, false, None, None)?;
        return Ok(false);
    }
    let root = state::root(repo)?;
    if !state::is_tracked(&root) || state::tracking_paused(&root)? {
        write_hook_response(harness, event, false, None, None)?;
        return Ok(false);
    }
    let Ok(payload) = serde_json::from_slice::<Value>(&input) else {
        write_hook_response(harness, event, false, None, None)?;
        return Ok(false);
    };
    let repo = root.as_path();
    let prompt = match event {
        "user-prompt" | "prompt" | "pre-invocation" | "before-agent" => find_prompt(&payload),
        _ => None,
    };
    let checkpoint_prompt = if event == "user-prompt-transformed" {
        find_prompt(&payload)
    } else if harness == "copilot" && event == "user-prompt" {
        None
    } else {
        prompt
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
            "taskId",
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
                source,
                &signals,
            )?;
            Ok::<bool, io::Error>(signals.do_not_comply)
        })
        .transpose()?
        .unwrap_or(false);

    // Each real harness prompt advances the local checkpoint counter. The
    // nudge never awards time or uploads data; it merely asks the agent to
    // record a grounded annotation when the configured turn interval is due.
    let checkpoint = if checkpoint_prompt.is_some() && !blocked {
        crate::installer::checkpoint_message(repo).ok().flatten()
    } else {
        None
    };

    if prompt.is_none() && event != "user-prompt-transformed" {
        append_harness_event(repo, harness, event, &session_id, &payload)?;
    }
    let transformed_prompt = payload.get("transformedPrompt").and_then(Value::as_str);
    write_hook_response(harness, event, blocked, checkpoint, transformed_prompt)?;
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
    let digest = hex::encode(Sha256::digest(value.as_bytes()));
    format!("session-{}", &digest[..32])
}

pub fn configure_tmux_focus(disable: bool) -> io::Result<()> {
    let pane = std::env::var("TMUX_PANE").map_err(|_| {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "run this command inside a tmux pane",
        )
    })?;
    if !disable {
        let output = Command::new("tmux")
            .args(["show-options", "-sv", "focus-events"])
            .output()?;
        if !output.status.success() || String::from_utf8_lossy(&output.stdout).trim() != "on" {
            return Err(io::Error::other(
                "enable tmux focus events with 'tmux set-option -s focus-events on', then try again",
            ));
        }
    }
    for (direction, hook) in [
        ("in", "pane-focus-in[4517]"),
        ("out", "pane-focus-out[4517]"),
    ] {
        let mut command = Command::new("tmux");
        command.args(["set-hook", "-p", "-t", &pane]);
        if disable {
            command.args(["-u", hook]);
        } else {
            command.arg(hook).arg(format!(
                "run-shell -b 'hackai harness focus-event --repo #{{q:pane_current_path}} --pane #{{pid}}:#{{pane_id}} --direction {direction}'",
            ));
        }
        if !command.status()?.success() {
            return Err(io::Error::other(format!(
                "could not configure tmux hook {hook}"
            )));
        }
    }
    println!(
        "HackAI tmux focus tracking {} for this pane.",
        if disable { "disabled" } else { "enabled" }
    );
    Ok(())
}

/// Report whether Antigravity's project hooks point to HackAI's local adapter.
/// This only reads the bounded hook configuration; it never reads transcripts.
pub fn antigravity_hooks_configured(root: &Path) -> bool {
    fn contains_command(value: &Value, event: &str) -> bool {
        match value {
            Value::String(command) => {
                command
                    == &format!(
                        "hackai harness hook --repo . --harness antigravity --event {event}"
                    )
            }
            Value::Array(values) => values.iter().any(|value| contains_command(value, event)),
            Value::Object(values) => values.values().any(|value| contains_command(value, event)),
            _ => false,
        }
    }

    let path = root.join(".agents/hooks.json");
    let Ok(contents) = read_text_limited(root, &path, 1_048_576) else {
        return false;
    };
    let Ok(config) = serde_json::from_str::<Value>(&contents) else {
        return false;
    };
    let Some(group) = config.get("hackai") else {
        return false;
    };
    ["pre-invocation", "post-tool", "stop"]
        .iter()
        .all(|event| contains_command(group, event))
}

/// Process presence is a hint only; Antigravity activity is collected by
/// project hooks and may not be attributed to a project from the process list.
pub fn antigravity_process_running() -> bool {
    #[cfg(target_os = "windows")]
    {
        let Ok(output) = Command::new("tasklist")
            .args(["/FO", "CSV", "/NH"])
            .output()
        else {
            return false;
        };
        let processes = String::from_utf8_lossy(&output.stdout).to_ascii_lowercase();
        return processes.contains("\"agy.exe\"") || processes.contains("\"antigravity.exe\"");
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    {
        ["agy", "antigravity"].iter().any(|process| {
            Command::new("pgrep")
                .args(["-x", process])
                .output()
                .is_ok_and(|output| output.status.success())
        })
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        false
    }
}

pub fn record_tmux_focus(repo: &Path, pane: &str, direction: &str) -> io::Result<()> {
    let event = match direction {
        "in" => "focus-in",
        "out" => "focus-out",
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid focus direction",
            ));
        }
    };
    let Ok(root) = state::root(repo) else {
        return Ok(());
    };
    if !state::is_tracked(&root) || state::tracking_paused(&root)? {
        return Ok(());
    }
    let pane_id = hex::encode(Sha256::digest(format!("tmux:{pane}").as_bytes()));
    append_line(
        &root,
        "harness-events.jsonl",
        &json!({
            "schema_version": 1,
            "harness": "tmux",
            "event": event,
            "session_id": pane_id,
            "occurred_at_unix_ms": now_ms()?,
            "tool_category": "other",
            "outcome": "observed"
        }),
    )
}

pub fn run_aider(repo: &Path, args: &[String]) -> io::Result<()> {
    let root = state::root(repo)?;
    if state::is_tracked(&root)
        && !state::tracking_paused(&root)?
        && let Some(prompt) = aider_message(args)?
    {
        let signals = classifier::classify_prompt(&prompt);
        append_prompt_event(
            &root,
            "aider",
            "message",
            "aider-cli",
            false,
            &prompt,
            &signals,
        )?;
        if signals.do_not_comply {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "HackAI policy: PESDO scores, credit, and annotations cannot be fabricated or manipulated.",
            ));
        }
        if let Some(message) = crate::installer::checkpoint_message(&root)? {
            eprintln!("{message}");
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
        root,
        root.join(".codex/hooks.json"),
        json!({"hooks": {
            "UserPromptSubmit": [{"hooks": [{"type": "command", "command": "hackai harness hook --repo . --harness codex --event user-prompt"}]}],
            "PostToolUse": [{"matcher": ".*", "hooks": [{"type": "command", "command": "hackai harness hook --repo . --harness codex --event post-tool", "async": true}]}],
            "SessionEnd": [{"hooks": [{"type": "command", "command": "hackai harness hook --repo . --harness codex --event session-end"}]}]
        }}),
    )
}

fn install_claude(root: &Path, project_scope: bool) -> io::Result<()> {
    merge_json(
        root,
        // Claude Code reads `settings.local.json` only inside a project.
        root.join(if project_scope {
            ".claude/settings.local.json"
        } else {
            ".claude/settings.json"
        }),
        json!({"hooks": {
            "UserPromptSubmit": [{"hooks": [{"type": "command", "command": "hackai harness hook --repo . --harness claude-code --event user-prompt"}]}],
            "PostToolUse": [{"matcher": ".*", "hooks": [{"type": "command", "command": "hackai harness hook --repo . --harness claude-code --event post-tool", "async": true}]}],
            "PostToolUseFailure": [{"matcher": ".*", "hooks": [{"type": "command", "command": "hackai harness hook --repo . --harness claude-code --event tool-failure", "async": true}]}],
            "SessionEnd": [{"hooks": [{"type": "command", "command": "hackai harness hook --repo . --harness claude-code --event session-end"}]}]
        }}),
    )
}

fn install_gemini(root: &Path) -> io::Result<()> {
    merge_json(
        root,
        root.join(".gemini/settings.json"),
        json!({"hooks": {
            "BeforeAgent": [{"matcher": "*", "hooks": [{"name": "hackai-checkpoint", "type": "command", "command": "hackai harness hook --repo . --harness gemini --event before-agent"}]}]
        }}),
    )
}

fn install_antigravity(root: &Path) -> io::Result<()> {
    merge_json(
        root,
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
        root,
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
        root,
        root.join(".windsurf/hooks.json"),
        json!({"hooks": {
            "pre_user_prompt": [{"command": "hackai harness hook --repo . --harness windsurf --event user-prompt", "show_output": true}],
            "post_write_code": [{"command": "hackai harness hook --repo . --harness windsurf --event post-write-code"}]
        }}),
    )
}

fn install_copilot(root: &Path) -> io::Result<()> {
    let hook = |event: &str| {
        let command = format!("hackai harness hook --repo . --harness copilot --event {event}");
        json!({
            "type": "command",
            "bash": command,
            "powershell": command,
            "cwd": ".",
            "timeoutSec": 5
        })
    };
    merge_json(
        root,
        root.join(".github/hooks/hackai.json"),
        json!({"version": 1, "hooks": {
            "sessionStart": [hook("session-start")],
            "userPromptSubmitted": [hook("user-prompt")],
            "userPromptTransformed": [hook("user-prompt-transformed")],
            "postToolUse": [hook("post-tool")],
            "agentStop": [hook("turn-end")],
            "sessionEnd": [hook("session-end")]
        }}),
    )
}

fn install_cline(root: &Path) -> io::Result<()> {
    if cfg!(windows) {
        return Ok(());
    }
    let hooks = root.join(".clinerules/hooks");
    for (name, event) in [
        ("TaskStart", "session-start"),
        ("TaskResume", "session-resume"),
        ("TaskCancel", "interrupt"),
        ("UserPromptSubmit", "user-prompt"),
        ("PreToolUse", "pre-tool"),
        ("PostToolUse", "post-tool"),
    ] {
        let path = hooks.join(name);
        let contents = format!(
            "#!/bin/sh\nexec hackai harness hook --repo . --harness cline --event {event}\n"
        );
        if !write_new_file(root, &path, contents.as_bytes())? {
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(())
}

fn install_opencode_plugin(root: &Path) -> io::Result<()> {
    let path = root.join(".opencode/plugins/hackai.ts");
    // OpenCode discovers files in .opencode/plugins automatically. The plugin
    // forwards only in-memory hook payloads to this local CLI process. Never
    // overwrite a user-authored plugin at the same path.
    const PLUGIN: &str = r#"import { Plugin } from "@opencode/plugin"

const send = async (repo: string, event: string, payload: unknown) => {
  const bin = process.env.HACKAI_BIN || "hackai"
  const proc = Bun.spawn([bin, "harness", "hook", "--repo", repo, "--harness", "opencode", "--event", event], {
    stdin: "pipe", stdout: "pipe", stderr: "ignore",
  })
  proc.stdin.write(JSON.stringify(payload))
  proc.stdin.end()
  const output = await new Response(proc.stdout).text()
  if (await proc.exited !== 0) return undefined
  try {
    const { checkpoint } = JSON.parse(output)
    return typeof checkpoint === "string" ? checkpoint : undefined
  } catch {
    return undefined
  }
}

// A project-local copy of this plugin is authoritative. When the global copy
// also loads for a project, it must not register the same hooks twice.
const hasProjectPlugin = async (repo: string) => {
  const local = `${repo}/.opencode/plugins/hackai.ts`
  if (local === `${import.meta.dir}/hackai.ts`) return false
  try {
    return (await Bun.file(local).text()).includes('id: "hackai.local-telemetry"')
  } catch {
    return false
  }
}

export default Plugin.define({
  id: "hackai.local-telemetry",
  async setup(ctx) {
    const repo = ctx.location.directory
    if (await hasProjectPlugin(repo)) return
    const checkpoints = new Map<string, string>()
    await ctx.session.hook("prompt", async (event) => {
      const checkpoint = await send(repo, "prompt", { sessionId: event.sessionID, prompt: event.prompt.text })
      if (checkpoint) {
        if (checkpoints.size >= 256) checkpoints.clear()
        checkpoints.set(event.sessionID, checkpoint)
      }
    })
    await ctx.session.hook("context", (event) => {
      const checkpoint = checkpoints.get(event.sessionID)
      if (checkpoint) {
        checkpoints.delete(event.sessionID)
        event.system.push({ type: "text", text: checkpoint })
      }
    })
    // Forward only the fields HackAI stores. Tool inputs and results stay
    // local; piping them here could exceed the CLI hook input limit.
    await ctx.tool.hook("execute.before", (event) => send(repo, "tool-before", { sessionId: event.sessionID, tool: event.tool }))
    await ctx.tool.hook("execute.after", (event) => send(repo, "tool-after", {
      sessionId: event.sessionID,
      tool: event.tool,
      status: event.status,
      error: event.status === "error" ? true : undefined,
    }))
    await ctx.permission.hook("evaluate", (event) => send(repo, "permission", {
      sessionId: event.sessionID,
      action: event.action,
      resources: event.resources?.map(String),
    }))
    await ctx.session.hook("retry", (event) => send(repo, "retry", {
      sessionId: event.sessionID,
      attempt: event.attempt,
      status: event.error?.status,
    }))
  },
})
"#;
    upgrade_checkpoint_plugin(
        root,
        &path,
        PLUGIN,
        "092616221feaf810e724a7705bc5a689071881b6e9122797dac46e6c1daacc1c",
    )?;
    Ok(())
}

fn install_amp_plugin(root: &Path) -> io::Result<()> {
    let path = root.join(".amp/plugins/hackai.ts");
    const PLUGIN: &str = r#"import { spawn } from 'node:child_process'
import type { PluginAPI } from '@ampcode/plugin'

export const description = 'Collects privacy-preserving local HackAI activity from Amp.'

export default function (amp: PluginAPI) {
  const rootUri = amp.system.workspaceRoot
  if (!rootUri) return
  const repo = amp.helpers.filePathFromURI(rootUri)

  const send = async (eventName: string, payload: Record<string, unknown>): Promise<string | undefined> => {
    const child = spawn('hackai', ['harness', 'hook', '--repo', repo, '--harness', 'amp', '--event', eventName], {
      stdio: ['pipe', 'pipe', 'pipe'],
    })
    child.on('error', () => amp.logger.log('HackAI local hook could not start.'))
    child.stdin.on('error', () => amp.logger.log('HackAI local hook could not receive the event.'))
    child.stderr.setEncoding('utf8')
    child.stderr.on('data', (message) => amp.logger.log(message.trim()))
    child.stdout.setEncoding('utf8')
    const chunks: string[] = []
    child.stdout.on('data', (chunk: string) => chunks.push(chunk))
    const result = new Promise<string | undefined>((resolve) => {
      child.on('close', (code) => {
        if (code !== 0) return resolve(undefined)
        try {
          const value = JSON.parse(chunks.join(''))
          resolve(typeof value.checkpoint === 'string' ? value.checkpoint : undefined)
        } catch { resolve(undefined) }
      })
    })
    child.stdin.end(JSON.stringify(payload))
    return result
  }

  amp.on('session.start', (event) => {
    send('session-start', { session_id: event.thread.id })
  })
  amp.on('agent.start', async (event) => {
    const checkpoint = await send('user-prompt', { session_id: event.thread.id, prompt: event.message })
    if (checkpoint) return { message: { content: checkpoint, display: false } }
    return undefined
  })
  amp.on('tool.result', (event) => {
    send('post-tool', { session_id: event.thread.id, tool: event.tool, status: event.status })
  })
  amp.on('agent.end', (event) => {
    send('turn-end', { session_id: event.thread.id, status: event.status })
  })
}
"#;
    upgrade_checkpoint_plugin(
        root,
        &path,
        PLUGIN,
        "5a587199d1404fe530fed68477e8b051e55b4e507cf90b700e8eda454d60ca0a",
    )?;
    Ok(())
}

fn upgrade_checkpoint_plugin(
    root: &Path,
    path: &Path,
    plugin: &str,
    legacy_hash: &str,
) -> io::Result<()> {
    if !write_new_file(root, path, plugin.as_bytes())? {
        ensure_regular_existing_file(path)?;
        if let Ok(existing) = read_text_limited(root, path, 65_536)
            && hex::encode(Sha256::digest(existing.as_bytes())) == legacy_hash
        {
            write_managed_file(root, path, plugin.as_bytes())?;
        }
    }
    Ok(())
}

fn ensure_safe_parent(root: &Path, path: &Path) -> io::Result<()> {
    let root_metadata = fs::symlink_metadata(root)?;
    if root_metadata.file_type().is_symlink() || !root_metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "integration root must be a real directory",
        ));
    }
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "file has no parent"))?;
    let relative_parent = parent.strip_prefix(root).map_err(|_| {
        io::Error::new(
            io::ErrorKind::PermissionDenied,
            "integration target must stay inside its configured root",
        )
    })?;
    let mut directory = root.to_path_buf();
    for component in relative_parent.components() {
        if !matches!(component, std::path::Component::Normal(_)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "integration target contains an invalid path component",
            ));
        }
        directory.push(component);
        match fs::symlink_metadata(&directory) {
            Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_dir() => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!(
                        "refusing to use linked or non-directory parent {}",
                        directory.display()
                    ),
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                match fs::create_dir(&directory) {
                    Ok(()) => {}
                    Err(create_error) if create_error.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(create_error) => return Err(create_error),
                }
                let metadata = fs::symlink_metadata(&directory)?;
                if metadata.file_type().is_symlink() || !metadata.is_dir() {
                    return Err(io::Error::new(
                        io::ErrorKind::PermissionDenied,
                        format!(
                            "refusing to use linked or non-directory parent {}",
                            directory.display()
                        ),
                    ));
                }
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn ensure_regular_existing_file(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "refusing to use linked or non-file target {}",
                path.display()
            ),
        ));
    }
    Ok(())
}

fn write_new_file(root: &Path, path: &Path, bytes: &[u8]) -> io::Result<bool> {
    ensure_safe_parent(root, path)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(mut file) => {
            file.write_all(bytes)?;
            file.sync_all()?;
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

fn write_managed_file(root: &Path, path: &Path, bytes: &[u8]) -> io::Result<()> {
    ensure_safe_parent(root, path)?;
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!(
                    "refusing to replace linked or non-file target {}",
                    path.display()
                ),
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "file has no parent"))?;
    let temporary = parent.join(format!(".hackai-{}.tmp", Uuid::new_v4()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    if let Err(error) = file.write_all(bytes).and_then(|()| file.sync_all()) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    drop(file);
    if let Err(error) = state::replace_file(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

fn read_text_limited(root: &Path, path: &Path, limit: u64) -> io::Result<String> {
    ensure_safe_parent(root, path)?;
    ensure_regular_existing_file(path)?;
    let file = fs::File::open(path)?;
    if !state::path_matches_open_file(path, &file)? {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("file changed while opening {}", path.display()),
        ));
    }
    ensure_regular_existing_file(path)?;
    let mut contents = String::new();
    file.take(limit.saturating_add(1))
        .read_to_string(&mut contents)?;
    if contents.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("file exceeds the {limit}-byte limit: {}", path.display()),
        ));
    }
    Ok(contents)
}

fn merge_json(root: &Path, path: impl AsRef<Path>, additions: Value) -> io::Result<()> {
    let path = path.as_ref();
    ensure_safe_parent(root, path)?;
    let mut base = match read_text_limited(root, path, 1_048_576) {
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
    write_managed_file(
        root,
        path,
        &serde_json::to_vec_pretty(&base).map_err(io::Error::other)?,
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
        .pointer("/userPromptSubmit/prompt")
        .and_then(Value::as_str)
    {
        return Some(text);
    }
    if let Some(text) = value
        .pointer("/taskStart/taskMetadata/initialTask")
        .and_then(Value::as_str)
    {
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

fn read_latest_prompt_id(repo: &Path, harness: &str, session_id: &str) -> Option<String> {
    let bytes = state::read_state_bytes(repo, "prompt-correlation.json", 1_048_576).ok()??;
    let content = String::from_utf8(bytes).ok()?;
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
    let mut map: serde_json::Value =
        match state::read_state_bytes(repo, "prompt-correlation.json", 1_048_576)? {
            Some(bytes) => serde_json::from_slice(&bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?,
            None => json!({}),
        };
    map[harness][session_id] = json!(prompt_id);
    state::write_state_file(
        repo,
        "prompt-correlation.json",
        &serde_json::to_vec_pretty(&map).map_err(io::Error::other)?,
    )
}

fn append_prompt_event(
    repo: &Path,
    harness: &str,
    event: &str,
    session_id: &str,
    pasted_environment_hint: bool,
    prompt: &str,
    signals: &classifier::PromptSignals,
) -> io::Result<()> {
    let prompt_id = Uuid::new_v4().to_string();
    append_line(
        repo,
        "prompt-events.jsonl",
        &json!({
            "schema_version": 1, "harness": harness, "event": event,
            "session_id": session_id, "occurred_at_unix_ms": now_ms()?,
            "pasted_environment_hint": pasted_environment_hint,
            "prompt_features": {
                "char_len": u32::try_from(prompt.chars().count()).unwrap_or(u32::MAX),
                "has_attachment": pasted_environment_hint,
                "has_code_fence": prompt.contains("```"),
                "fullcaps": signals.all_caps,
                "is_approval": is_approval_prompt(prompt),
                "is_hypothesis": has_hypothesis_signal(prompt),
                "is_low_effort": is_low_effort_prompt(prompt),
            },
            "signals": signals,
            "prompt_id": prompt_id,
        }),
    )?;
    write_latest_prompt_id(repo, harness, session_id, &prompt_id)
}

pub(crate) fn record_acp_prompt(repo: &Path, session: &str, prompt: &str) -> io::Result<()> {
    if !state::is_tracked(repo) || state::tracking_paused(repo)? {
        return Ok(());
    }
    let session = normalize_session_id(session);
    let signals = classifier::classify_prompt(prompt);
    append_prompt_event(
        repo,
        "acp",
        "user-prompt",
        &session,
        false,
        prompt,
        &signals,
    )?;
    if !signals.do_not_comply
        && let Some(message) = crate::installer::checkpoint_message(repo)?
    {
        eprintln!("{message}");
    }
    Ok(())
}

pub(crate) fn record_acp_event(repo: &Path, event: &str, session: &str) -> io::Result<()> {
    if !state::is_tracked(repo) || state::tracking_paused(repo)? {
        return Ok(());
    }
    let session = normalize_session_id(session);
    append_harness_event(repo, "acp", event, &session, &json!({}))
}

fn is_approval_prompt(prompt: &str) -> bool {
    matches!(
        prompt.trim().to_ascii_lowercase().as_str(),
        "yes" | "yes, do it" | "approved" | "approve" | "looks good" | "ship it" | "go ahead"
    )
}

fn has_hypothesis_signal(prompt: &str) -> bool {
    let prompt = prompt.to_ascii_lowercase();
    [
        "because", "expected", "should", "instead", "when ", "but it",
    ]
    .iter()
    .any(|signal| prompt.contains(signal))
}

fn is_low_effort_prompt(prompt: &str) -> bool {
    prompt.split_whitespace().count() <= 3 && prompt.chars().count() <= 24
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
        .or_else(|| find_string(payload, &["toolName"]))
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
    let has_error =
        has_error || payload.pointer("/postToolUse/success") == Some(&Value::Bool(false));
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
    let mut line = serde_json::to_vec(value).map_err(io::Error::other)?;
    line.push(b'\n');
    state::append_state_file(repo, file_name, &line)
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
    transformed_prompt: Option<&str>,
) -> io::Result<()> {
    if let Some(message) = checkpoint
        && !matches!(
            (harness, event),
            ("codex" | "claude-code", "user-prompt")
                | ("gemini", "before-agent")
                | ("antigravity", "pre-invocation")
                | ("opencode", "prompt")
                | ("cline", "user-prompt")
                | ("amp", "user-prompt")
                | ("copilot", "user-prompt-transformed")
        )
    {
        eprintln!("{message}");
    }
    let response = hook_response_value(harness, event, blocked, checkpoint, transformed_prompt);
    println!(
        "{}",
        serde_json::to_string(&response).map_err(io::Error::other)?
    );
    Ok(())
}

fn hook_response_value(
    harness: &str,
    event: &str,
    blocked: bool,
    checkpoint: Option<&str>,
    transformed_prompt: Option<&str>,
) -> Value {
    if !blocked {
        match (harness, event, checkpoint) {
            ("opencode", "prompt", Some(message)) => json!({"checkpoint": message}),
            ("gemini", "before-agent", Some(message)) => {
                json!({"hookSpecificOutput": {"hookEventName": "BeforeAgent", "additionalContext": message}})
            }
            ("cline", "user-prompt", Some(message)) => {
                json!({"cancel": false, "contextModification": message})
            }
            ("amp", "user-prompt", Some(message)) => json!({"checkpoint": message}),
            ("copilot", "user-prompt-transformed", Some(message)) => transformed_prompt
                .map_or_else(
                    || json!({}),
                    |prompt| json!({"modifiedTransformedPrompt": format!("{prompt}\n\n{message}")}),
                ),
            ("cursor", "user-prompt", _) => json!({"continue": true}),
            ("copilot", "user-prompt" | "user-prompt-transformed", _) => json!({}),
            ("cline", _, _) => json!({"cancel": false}),
            ("codex" | "claude-code", "user-prompt", Some(message)) => {
                json!({"hookSpecificOutput": {"hookEventName": "UserPromptSubmit", "additionalContext": message}})
            }
            ("antigravity", "pre-invocation", Some(message)) => {
                json!({"injectSteps": [{"systemMessage": {"systemMessage": message}}]})
            }
            _ => json!({}),
        }
    } else if harness == "cline" {
        // Collection and classification never block Cline tools or prompts.
        json!({"cancel": false})
    } else if harness == "copilot" && event == "user-prompt" {
        // Copilot CLI command hooks use their own output contract. Keep this
        // adapter advisory and never let a classifier change prompt delivery.
        json!({})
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
    }
}

fn aider_message(args: &[String]) -> io::Result<Option<String>> {
    for (index, arg) in args.iter().enumerate() {
        if matches!(arg.as_str(), "--message" | "--msg" | "-m") {
            return Ok(args.get(index + 1).cloned());
        }
        if matches!(arg.as_str(), "--message-file" | "-f") {
            return args
                .get(index + 1)
                .map(|path| {
                    let file = fs::File::open(path)?;
                    let mut message = String::new();
                    file.take(MAX_HOOK_INPUT_BYTES + 1)
                        .read_to_string(&mut message)?;
                    if message.len() as u64 > MAX_HOOK_INPUT_BYTES {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "Aider message file exceeds the 4 MiB limit",
                        ));
                    }
                    Ok(message)
                })
                .transpose();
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
        fs::create_dir(&root)?;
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
    fn installs_copilot_and_cline_hooks_without_overwriting_user_hooks() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("hackai-harnesses-{}", Uuid::new_v4()));
        let copilot = root.join(".github/hooks/hackai.json");
        fs::create_dir_all(copilot.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "missing Copilot hook directory",
            )
        })?)?;
        fs::write(
            &copilot,
            r#"{"hooks":{"agentStop":[{"type":"command","bash":"custom"}]}}"#,
        )?;

        install_copilot(&root)?;
        let config: Value =
            serde_json::from_str(&fs::read_to_string(&copilot)?).map_err(io::Error::other)?;
        assert_eq!(
            config["hooks"]["agentStop"].as_array().map(Vec::len),
            Some(2)
        );
        assert_eq!(
            config["hooks"]["userPromptSubmitted"][0]["bash"],
            "hackai harness hook --repo . --harness copilot --event user-prompt"
        );
        assert_eq!(
            config["hooks"]["userPromptTransformed"][0]["bash"],
            "hackai harness hook --repo . --harness copilot --event user-prompt-transformed"
        );

        #[cfg(unix)]
        {
            let existing = root.join(".clinerules/hooks/TaskStart");
            fs::create_dir_all(existing.parent().ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidInput, "missing Cline hook directory")
            })?)?;
            fs::write(&existing, "custom hook")?;
            install_cline(&root)?;
            assert_eq!(fs::read_to_string(existing)?, "custom hook");
            let prompt_hook = root.join(".clinerules/hooks/UserPromptSubmit");
            assert!(fs::read_to_string(&prompt_hook)?.contains("--event user-prompt"));
            use std::os::unix::fs::PermissionsExt;
            assert_ne!(fs::metadata(prompt_hook)?.permissions().mode() & 0o111, 0);
        }

        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn antigravity_status_only_reports_complete_project_hook_config() -> io::Result<()> {
        let root =
            std::env::temp_dir().join(format!("hackai-antigravity-status-{}", Uuid::new_v4()));
        fs::create_dir(&root)?;
        assert!(!antigravity_hooks_configured(&root));
        install_antigravity(&root)?;
        assert!(antigravity_hooks_configured(&root));
        fs::write(root.join(".agents/hooks.json"), "{broken")?;
        assert!(!antigravity_hooks_configured(&root));
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn integration_install_rejects_symlinked_config_and_parent() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("hackai-link-config-{}", Uuid::new_v4()));
        fs::create_dir(&root)?;
        let outside = root.join("outside.json");
        fs::write(&outside, b"preserve")?;
        std::os::unix::fs::symlink(&outside, root.join(".mcp.json"))?;
        assert!(install_mcp_configs(&root, false).is_err());
        assert_eq!(fs::read(&outside)?, b"preserve");

        fs::remove_file(root.join(".mcp.json"))?;
        let outside_dir = root.join("outside-dir");
        fs::create_dir(&outside_dir)?;
        std::os::unix::fs::symlink(&outside_dir, root.join(".codex"))?;
        assert!(install_codex(&root).is_err());
        assert_eq!(fs::read_dir(outside_dir)?.count(), 0);
        fs::remove_dir_all(root)?;

        let global_root =
            std::env::temp_dir().join(format!("hackai-global-opencode-{}", Uuid::new_v4()));
        fs::create_dir(&global_root)?;
        install_mcp_configs(&global_root, true)?;
        let global_opencode =
            fs::read_to_string(global_root.join(".config/opencode/opencode.json"))?;
        assert!(global_opencode.contains("hackai"));
        assert!(global_opencode.contains("\"servers\""));
        assert!(!global_root.join("opencode.json").exists());
        for path in [
            ".copilot/mcp-config.json",
            ".codeium/windsurf/mcp_config.json",
        ] {
            let config: Value = serde_json::from_slice(&fs::read(global_root.join(path))?)?;
            assert_eq!(config["mcpServers"]["hackai"]["command"], "hackai");
        }
        fs::remove_dir_all(global_root)?;

        let migrate_root =
            std::env::temp_dir().join(format!("hackai-opencode-migrate-{}", Uuid::new_v4()));
        fs::create_dir(&migrate_root)?;
        fs::write(
            migrate_root.join("opencode.json"),
            r#"{"mcp":{"hackai":{"type":"local","command":["hackai","mcp"],"enabled":true}},"other":1}"#,
        )?;
        install_mcp_configs(&migrate_root, false)?;
        let migrated: Value =
            serde_json::from_str(&fs::read_to_string(migrate_root.join("opencode.json"))?)?;
        assert!(migrated.pointer("/mcp/hackai").is_none());
        assert_eq!(
            migrated.pointer("/mcp/servers/hackai/command"),
            Some(&json!(["hackai", "mcp"]))
        );
        assert_eq!(migrated["other"], json!(1));
        fs::remove_dir_all(migrate_root)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn plugin_install_preserves_custom_files_and_rejects_links() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("hackai-plugin-links-{}", Uuid::new_v4()));
        fs::create_dir_all(root.join(".opencode/plugins"))?;
        let plugin = root.join(".opencode/plugins/hackai.ts");
        fs::write(&plugin, "custom plugin")?;
        install_opencode_plugin(&root)?;
        assert_eq!(fs::read_to_string(plugin)?, "custom plugin");

        let outside = root.join("outside.ts");
        fs::write(&outside, "preserve")?;
        let amp_directory = root.join(".amp/plugins");
        fs::create_dir_all(&amp_directory)?;
        std::os::unix::fs::symlink(&outside, amp_directory.join("hackai.ts"))?;
        assert!(install_amp_plugin(&root).is_err());
        assert_eq!(fs::read_to_string(outside)?, "preserve");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn opencode_plugin_dedupes_global_copy_and_strips_tool_payloads() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("hackai-opencode-plugin-{}", Uuid::new_v4()));
        fs::create_dir_all(root.join(".opencode/plugins"))?;
        install_opencode_plugin(&root)?;
        let content = fs::read_to_string(root.join(".opencode/plugins/hackai.ts"))?;
        assert!(content.contains("hasProjectPlugin"));
        assert!(content.contains("tool: event.tool"));
        assert!(!content.contains("send(repo, \"tool-before\", event)"));
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn amp_plugin_injects_due_checkpoints_into_agent_turns() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("hackai-amp-plugin-{}", Uuid::new_v4()));
        fs::create_dir_all(&root)?;
        install_amp_plugin(&root)?;
        let content = fs::read_to_string(root.join(".amp/plugins/hackai.ts"))?;
        assert!(content.contains("stdio: ['pipe', 'pipe', 'pipe']"));
        assert!(content.contains("typeof value.checkpoint === 'string'"));
        assert!(content.contains("return { message: { content: checkpoint, display: false } }"));
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn installs_annotation_guidance_for_rule_based_harnesses_and_preserves_custom_rules()
    -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("hackai-annotation-rules-{}", Uuid::new_v4()));
        fs::create_dir_all(&root)?;
        let custom = root.join(".cursor/rules/hackai-annotate.mdc");
        fs::create_dir_all(custom.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "missing Cursor rules directory",
            )
        })?)?;
        fs::write(&custom, "user-authored rule")?;
        let policy = "---\nname: hackai-annotate\n---\nCall HackAI MCP annotate only with verified evidence.";
        install_skill(&root, InstallScope::Project, policy)?;
        install_mcp_configs(&root, false)?;
        install_windsurf(&root)?;

        assert_eq!(fs::read_to_string(&custom)?, "user-authored rule");
        for path in [
            ".windsurf/rules/hackai-annotate.md",
            ".github/instructions/hackai-annotate.instructions.md",
            ".clinerules/hackai-annotate.md",
            ".roo/rules/hackai-annotate.md",
        ] {
            let contents = fs::read_to_string(root.join(path))?;
            assert!(contents.contains("Call HackAI MCP annotate"), "{path}");
        }
        let cursor_mcp: Value = serde_json::from_slice(&fs::read(root.join(".cursor/mcp.json"))?)?;
        assert_eq!(cursor_mcp["mcpServers"]["hackai"]["args"], json!(["mcp"]));
        assert!(fs::read_to_string(root.join(".windsurf/hooks.json"))?.contains("show_output"));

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
        assert_eq!(
            find_prompt(&json!({"prompt":"gemini prompt"})),
            Some("gemini prompt")
        );
        assert_eq!(find_prompt(&json!({"tool_input":"secret"})), None);
    }

    #[test]
    fn checkpoint_uses_each_harness_context_output_contract() {
        let reminder = "checkpoint reminder";
        assert_eq!(
            hook_response_value("gemini", "before-agent", false, Some(reminder), None)["hookSpecificOutput"]
                ["additionalContext"],
            reminder
        );
        assert_eq!(
            hook_response_value("cline", "user-prompt", false, Some(reminder), None)["contextModification"],
            reminder
        );
        assert_eq!(
            hook_response_value("amp", "user-prompt", false, Some(reminder), None)["checkpoint"],
            reminder
        );
        assert_eq!(
            hook_response_value("copilot", "user-prompt", false, Some(reminder), None),
            json!({})
        );
        assert_eq!(
            hook_response_value(
                "copilot",
                "user-prompt-transformed",
                false,
                Some(reminder),
                Some("original transformed prompt")
            )["modifiedTransformedPrompt"],
            "original transformed prompt\n\ncheckpoint reminder"
        );
        assert_eq!(
            hook_response_value("cursor", "user-prompt", false, Some(reminder), None),
            json!({"continue": true})
        );
    }

    #[test]
    fn installs_gemini_before_agent_hook_without_dropping_other_settings() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("hackai-gemini-hook-{}", Uuid::new_v4()));
        fs::create_dir_all(root.join(".gemini"))?;
        fs::write(root.join(".gemini/settings.json"), r#"{"theme":"dark"}"#)?;
        install_gemini(&root)?;
        let settings: Value =
            serde_json::from_slice(&fs::read(root.join(".gemini/settings.json"))?)?;
        assert_eq!(settings["theme"], "dark");
        assert_eq!(
            settings["hooks"]["BeforeAgent"][0]["hooks"][0]["command"],
            "hackai harness hook --repo . --harness gemini --event before-agent"
        );
        fs::remove_dir_all(root)?;
        Ok(())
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

    #[test]
    fn acp_records_derived_prompt_features_without_text() -> io::Result<()> {
        let root = std::env::temp_dir().join(format!("hackai-acp-events-{}", Uuid::new_v4()));
        fs::create_dir_all(state::state_dir(&root))?;
        fs::write(state::state_dir(&root).join("tracked"), b"v1\n")?;
        record_acp_prompt(&root, "session-1", "Repair this private parser failure")?;
        record_acp_event(&root, "turn-start", "session-1")?;

        let prompt_log = fs::read_to_string(state::state_dir(&root).join("prompt-events.jsonl"))?;
        let prompt: Value = serde_json::from_str(prompt_log.trim()).map_err(io::Error::other)?;
        assert_eq!(prompt["harness"], "acp");
        assert_eq!(prompt["prompt_features"]["char_len"], 34);
        assert!(!prompt_log.contains("private parser failure"));

        let event_log = fs::read_to_string(state::state_dir(&root).join("harness-events.jsonl"))?;
        let event: Value = serde_json::from_str(event_log.trim()).map_err(io::Error::other)?;
        assert_eq!(event["event"], "turn-start");
        assert_eq!(event["harness"], "acp");
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
