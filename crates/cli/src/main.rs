//! Local-first AI coding time tracker
//!
//! Modular structure:
//! - commands: CLI command implementations grouped by domain
//! - classifier: Local prompt classification (ML + rules)
//! - installer: Hook/integration installation
//! - state: local paths, config, queue, audit, checkpoint
//! - api: HTTP client functions for server communication
//! - git: git command wrappers
//! - harness: harness-specific hook handlers
//! - mcp: MCP server for advisory annotations
//! - processor: deterministic dialogue processor
//! - evidence_export: privacy-safe evidence bundle construction

mod acp;
mod activity;
mod api;
mod classifier;
mod commands;
mod evidence_export;
mod git;
mod harness;
mod installer;
mod mcp;
mod processor;
mod state;
mod tui;

use clap::{Parser, Subcommand, ValueEnum};
use std::{
    io,
    path::{Path, PathBuf},
};

fn tokio_rt() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| io::Error::other(format!("tokio runtime: {e}")))
}

fn clear_stored_token(root: &Path) -> io::Result<()> {
    api::clear_local_api_key(root)
}

#[derive(Parser)]
#[command(
    name = "hackai",
    version,
    about = "Track your AI-assisted coding sessions",
    after_help = "GET STARTED\n  hackai track   Track this folder (Git optional)\n  hackai login   Connect your Hack Club account\n  hackai status  Check tracking and sync\n  hackai dash    Open the terminal dashboard"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Track this folder; Git is optional
    Track {
        #[arg(default_value = ".")]
        repo: PathBuf,
        /// Track locally without dashboard uploads
        #[arg(long)]
        local_only: bool,
        /// Explicitly enable the default dashboard sync behavior
        #[arg(long, conflicts_with = "local_only")]
        dashboard: bool,
        /// Explicitly enable constructive collaboration feedback when non-interactive
        #[arg(long)]
        feedback: bool,
        /// Include previous harness sessions when first enabling tracking
        #[arg(long)]
        import_history: bool,
    },
    /// Stop tracking this folder (interactive: asks about dashboard deletion)
    Untrack {
        #[arg(default_value = ".")]
        repo: PathBuf,
        /// Skip interactive prompts, remove local only
        #[arg(long)]
        local_only: bool,
        /// Also delete from dashboard (requires auth)
        #[arg(long)]
        dashboard: bool,
    },
    /// Time prompt writing, review, or waiting in the current project.
    Activity {
        #[command(subcommand)]
        command: ActivityCommand,
    },
    /// Pause collection in a tracked project and resume automatically.
    Pause {
        #[arg(default_value = ".")]
        repo: PathBuf,
        #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u16).range(1..=1440))]
        minutes: u16,
    },
    /// Resume collection in a tracked project.
    Resume {
        #[arg(default_value = ".")]
        repo: PathBuf,
    },
    /// Show tracking, account connection, local collectors, and queued uploads
    Status {
        #[arg(default_value = ".")]
        repo: PathBuf,
    },
    /// Show the location and state of the local audit log
    Audit {
        #[arg(default_value = ".")]
        repo: PathBuf,
    },
    /// Remove local state only (alias for untrack --local-only)
    Purge {
        #[arg(default_value = ".")]
        repo: PathBuf,
    },
    /// Remove local state only (alias for untrack --local-only)
    Uninstall {
        #[arg(default_value = ".")]
        repo: PathBuf,
    },
    /// Preview or upload a redacted evidence bundle
    Export {
        #[arg(default_value = ".")]
        repo: PathBuf,
        /// Print the redacted bundle summary before any upload.
        #[arg(long)]
        preview: bool,
        /// Upload the redacted bundle after printing its preview. Requires --preview.
        #[arg(long, requires = "preview")]
        upload: bool,
    },
    /// Ingest a local harness transcript into the privacy-preserving event store.
    Ingest {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(value_enum)]
        harness: TranscriptHarness,
        /// JSONL/Markdown transcript, Amp thread export JSON, or OpenCode's opencode.db.
        source: PathBuf,
        #[arg(long, default_value = "default")]
        session: String,
        /// Required for Aider because its default Markdown history lacks turn timestamps.
        #[arg(long)]
        session_started_ms: Option<i64>,
    },
    /// Continuously ingest one local harness transcript; duplicate events are ignored.
    Watch {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(value_enum)]
        harness: TranscriptHarness,
        source: PathBuf,
        #[arg(long, default_value = "default")]
        session: String,
        #[arg(long)]
        session_started_ms: Option<i64>,
        #[arg(long, default_value_t = 5, value_parser = clap::value_parser!(u64).range(1..=300))]
        interval_seconds: u64,
    },
    /// Discover and ingest transcripts that can be safely associated with this repository.
    Collect {
        #[arg(default_value = ".")]
        repo: PathBuf,
        /// Include Amp threads from the signed-in Amp account that match this repository.
        #[arg(long)]
        backfill: bool,
    },
    /// Collect derived git evidence once, without reading or storing paths, code, or commit text.
    Observe {
        #[arg(default_value = ".")]
        repo: PathBuf,
        /// Include commits at or after this Unix timestamp in milliseconds.
        #[arg(long)]
        since_ms: Option<i64>,
        /// Poll derived worktree state at this interval. Omit for one collection pass.
        #[arg(long, value_parser = clap::value_parser!(u64).range(1..=300))]
        interval_seconds: Option<u64>,
    },
    /// Recompute privacy-safe dialogue and episode summaries from local derived events.
    Process {
        #[arg(default_value = ".")]
        repo: PathBuf,
    },
    /// Show the local privacy-safe user/agent transcript trace.
    Transcript {
        #[arg(default_value = ".")]
        repo: PathBuf,
    },
    /// Open the local HackAI terminal dashboard.
    Dash {
        #[arg(default_value = ".")]
        repo: PathBuf,
        /// Fetch optional dashboard totals from the server (may access Keychain).
        #[arg(long)]
        online: bool,
    },
    /// Collect local activity and sync it to the dashboard
    Sync {
        #[arg(default_value = ".")]
        repo: PathBuf,
        /// Force sync even if queue is empty
        #[arg(long)]
        force: bool,
        /// Run the local collection and upload worker every five minutes.
        #[arg(long, hide = true)]
        background: bool,
        /// Install the five-minute background worker for this project.
        #[arg(long)]
        install_background: bool,
        /// Run the single per-user worker that syncs all opted-in projects.
        #[arg(long, hide = true)]
        device_worker: bool,
    },
    /// Call an authenticated server endpoint when a harness has no native tool.
    Api {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long, default_value = "GET")]
        method: String,
        /// Must be /api/v1/... (or the shorthand /v1/...).
        #[arg(long)]
        path: String,
        /// JSON request body, used for POST/PUT/PATCH requests.
        #[arg(long)]
        body: Option<String>,
    },
    /// Authenticate with the server (API token or browser pairing)
    Login {
        #[arg(help = "API token to store locally; omitted starts browser pairing")]
        token: Option<String>,
        /// Explicit API-key form (also accepts HACKAI_API_KEY).
        #[arg(long, conflicts_with = "token")]
        api_key: Option<String>,
        /// Show the pairing URL and code for manual authorization
        #[arg(long)]
        device: bool,
    },
    /// Log out (remove stored token)
    Logout,
    /// Show current authentication status and user info
    Whoami,
    /// Run the local stdio MCP server for advisory annotations.
    Mcp,
    /// Proxy an ACP agent process and record privacy-safe local session events.
    Acp {
        #[command(subcommand)]
        command: AcpCommand,
    },
    /// Install HackAI MCP configuration, supported harness adapters, and policy.
    Install {
        #[arg(default_value = ".")]
        repo: PathBuf,
        /// Install adapters and the policy into the user profile instead of this project.
        #[arg(long)]
        global: bool,
    },
    /// Install and run privacy-preserving coding-harness adapters.
    Harness {
        #[command(subcommand)]
        command: HarnessCommand,
    },
    /// Emit a Claude Code checkpoint reminder when the local policy is due.
    #[command(hide = true)]
    CheckpointNudge {
        #[arg(default_value = ".")]
        repo: PathBuf,
    },
    /// Set the repository-local checkpoint turn interval (5 through 100).
    Config {
        #[command(subcommand)]
        command: ConfigCommand,
    },
    /// Merge two projects (interactive: finds similar names)
    Merge {
        #[arg(default_value = ".")]
        repo: PathBuf,
    },
    /// View and manage offline sync queue
    Queue {
        #[command(subcommand)]
        command: QueueCommand,
    },
    /// Check for and install the latest hackai release (release installs only)
    Update {
        /// Skip confirmation prompt and install the update immediately
        #[arg(long)]
        yes: bool,
        /// Only report whether a newer release exists
        #[arg(long, conflicts_with = "yes")]
        check: bool,
    },
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum TranscriptHarness {
    Claude,
    Codex,
    Opencode,
    Gemini,
    Aider,
    QwenCode,
    KimiCode,
    ZCode,
    Copilot,
    Amp,
}

#[derive(Subcommand)]
enum ActivityCommand {
    Start { kind: activity::ActivityKind },
    Stop,
    Status,
}

#[derive(Subcommand)]
enum AcpCommand {
    /// Run an ACP agent through HackAI. Pass the agent command after `--`.
    Proxy {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(last = true, required = true)]
        command: Vec<String>,
    },
}

#[derive(Subcommand)]
enum ConfigCommand {
    CheckpointTurnInterval {
        value: u16,
        #[arg(default_value = ".")]
        repo: PathBuf,
    },
}

#[derive(Subcommand)]
enum QueueCommand {
    /// Show pending sync operations
    List,
    /// Merge repeated snapshots for the same project and account
    Compact {
        /// Report what would change without rewriting the queue
        #[arg(long)]
        dry_run: bool,
    },
    /// Clear the offline queue
    Clear,
    /// Process the queue now
    Process,
}

#[derive(Subcommand)]
enum HarnessCommand {
    /// Install supported project-local harness hooks and MCP adapters.
    Install {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
    },
    /// Internal hook entry point. Reads one harness JSON event from stdin.
    #[command(hide = true)]
    Hook {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(long)]
        harness: String,
        #[arg(long)]
        event: String,
    },
    /// Enable or disable focus tracking for the current tmux pane.
    Focus {
        #[arg(long)]
        disable: bool,
    },
    #[command(hide = true)]
    FocusEvent {
        #[arg(long)]
        repo: PathBuf,
        #[arg(long)]
        pane: String,
        #[arg(long)]
        direction: String,
    },
    /// Run Aider through the local prompt-classification wrapper.
    Aider {
        #[arg(long, default_value = ".")]
        repo: PathBuf,
        #[arg(last = true, required = true)]
        args: Vec<String>,
    },
}

// --- Command implementations ---

fn cmd_untrack(repo: &Path, local_only: bool, dashboard: bool) -> io::Result<()> {
    crate::commands::track::cmd_untrack(repo, local_only, dashboard)
}

fn cmd_status(repo: &Path) -> io::Result<()> {
    crate::commands::track::cmd_status(repo)
}

fn cmd_audit(repo: &Path) -> io::Result<()> {
    crate::commands::track::cmd_audit(repo)
}

fn cmd_export(repo: &Path, preview: bool, upload: bool) -> io::Result<()> {
    crate::commands::export::cmd_export(repo, preview, upload)
}

fn cmd_login(token: Option<String>, api_key: Option<String>, device: bool) -> io::Result<()> {
    crate::commands::auth::cmd_login(token, api_key, device)
}

fn cmd_logout() -> io::Result<()> {
    crate::commands::auth::cmd_logout()
}

fn cmd_whoami() -> io::Result<()> {
    crate::commands::auth::cmd_whoami()
}

fn cmd_sync(
    repo: &Path,
    force: bool,
    background: bool,
    install_background: bool,
    device_worker: bool,
) -> io::Result<()> {
    crate::commands::sync::cmd_sync(repo, force, background, install_background, device_worker)
}

fn cmd_api(repo: &Path, method: String, path: String, body: Option<String>) -> io::Result<()> {
    crate::commands::sync::cmd_api(repo, method, path, body)
}

fn cmd_ingest(
    repo: &Path,
    harness: TranscriptHarness,
    source: &Path,
    session: String,
    session_started_ms: Option<i64>,
) -> io::Result<()> {
    crate::commands::ingest::cmd_ingest(repo, harness, source, session, session_started_ms)
        .map(|_| ())
}

fn cmd_watch(
    repo: &Path,
    harness: TranscriptHarness,
    source: &Path,
    session: String,
    session_started_ms: Option<i64>,
    interval_seconds: u64,
) -> io::Result<()> {
    crate::commands::ingest::cmd_watch(
        repo,
        harness,
        source,
        session,
        session_started_ms,
        interval_seconds,
    )
}

fn cmd_collect(repo: &Path, backfill_amp: bool) -> io::Result<()> {
    crate::commands::collect::cmd_collect(repo, backfill_amp)
}

fn cmd_observe(
    repo: &Path,
    since_ms: Option<i64>,
    interval_seconds: Option<u64>,
) -> io::Result<()> {
    crate::commands::collect::cmd_observe(repo, since_ms, interval_seconds)
}

fn cmd_process(repo: &Path) -> io::Result<()> {
    let root = state::root(repo)?;
    let output = processor::process_and_write(&root)?;
    println!(
        "Derived {} dialogue turn(s) across {} episode(s). Summary: {}",
        output.dialogue_turns.len(),
        output.episodes.len(),
        state::state_dir(&root)
            .join("dialogue-summary.json")
            .display(),
    );
    Ok(())
}

fn cmd_transcript(repo: &Path) -> io::Result<()> {
    let output = processor::process(&state::root(repo)?)?;
    if output.dialogue_turns.is_empty() {
        println!("No dialogue turns found. Run `hackai collect` or `hackai ingest` first.");
    } else {
        print!("{}", format_transcript(&output));
    }
    Ok(())
}

fn format_transcript(output: &processor::ProcessorOutput) -> String {
    let mut rendered = String::new();
    for episode in &output.episodes {
        if episode.dialogue_turn_count == 0 {
            continue;
        }
        rendered.push_str(&format!(
            "Episode {} · {:?} · {} turn(s)\n",
            episode.episode_id, episode.outcome, episode.dialogue_turn_count
        ));
        for turn in output
            .dialogue_turns
            .iter()
            .filter(|turn| turn.episode_id == episode.episode_id)
        {
            rendered.push_str(&format!("  {}\n", processor::user_turn_sentence(turn)));
            rendered.push_str(&format!("  {}\n", processor::agent_turn_sentence(turn)));
            rendered.push('\n');
        }
    }
    rendered
}

fn cmd_mcp() -> io::Result<()> {
    mcp::run_mcp()
}

fn cmd_checkpoint_nudge(repo: &Path) -> io::Result<()> {
    crate::installer::run_checkpoint_nudge(repo)
}

fn cmd_config_checkpoint(repo: &Path, value: u16) -> io::Result<()> {
    crate::installer::set_checkpoint_interval(repo, value)
}

fn cmd_merge(repo: &Path) -> io::Result<()> {
    crate::commands::merge::cmd_merge(repo)
}

fn cmd_queue_list(repo: &Path) -> io::Result<()> {
    crate::commands::queue::cmd_queue_list(repo)
}

fn cmd_queue_compact(repo: &Path, dry_run: bool) -> io::Result<()> {
    crate::commands::queue::cmd_queue_compact(repo, dry_run)
}

fn cmd_queue_clear(repo: &Path) -> io::Result<()> {
    crate::commands::queue::cmd_queue_clear(repo)
}

fn cmd_queue_process(repo: &Path) -> io::Result<()> {
    crate::commands::queue::cmd_queue_process(repo)
}

fn cmd_install(repo: &Path, global: bool) -> io::Result<()> {
    let r = state::root(repo)?;
    let server_url = api::resolve_server_url(&api::read_local_config(&r)?)?;
    let policy = api::fetch_annotation_policy(&server_url)
        .map_err(|error| io::Error::other(format!("could not fetch the server policy: {error}")))?;
    crate::harness::install(
        &r,
        if global {
            crate::harness::InstallScope::Global
        } else {
            crate::harness::InstallScope::Project
        },
        &policy,
    )?;
    Ok(())
}

fn cmd_purge(repo: &Path) -> io::Result<()> {
    crate::commands::track::cmd_untrack(repo, true, false)
}

/// Background workers must never initiate a conversational update flow. They
/// are launched automatically (including at login), so treating them like a
/// person at a terminal produces duplicate update prompts.
fn should_check_for_updates(command: &Command) -> bool {
    !matches!(
        command,
        Command::Update { .. }
            | Command::Mcp
            | Command::Sync {
                background: true,
                ..
            }
            | Command::Sync {
                device_worker: true,
                ..
            }
            | Command::Harness {
                command: HarnessCommand::Hook { .. } | HarnessCommand::FocusEvent { .. }
            }
            | Command::CheckpointNudge { .. }
    )
}

fn main() -> std::process::ExitCode {
    // `hackai status | head` closes the pipe early; that is not a crash.
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if info
            .payload()
            .downcast_ref::<String>()
            .is_some_and(|message| {
                message.contains("failed printing to std")
                    && (message.contains("Broken pipe") || message.contains("pipe is being closed"))
            })
        {
            std::process::exit(0);
        }
        report(info);
    }));
    match run() {
        Ok(code) => code,
        Err(error) => {
            eprintln!("hackai: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

fn run() -> io::Result<std::process::ExitCode> {
    let cli = Cli::parse();
    // Automatic update check for interactive user-facing invocations only.
    // Nonfatal and gated to once per 24 hours.
    if should_check_for_updates(&cli.command) {
        let _ = crate::commands::update::background_check();
    }

    match cli.command {
        Command::Track {
            repo,
            local_only,
            dashboard,
            feedback,
            import_history,
        } => crate::commands::track::cmd_track(
            &repo,
            local_only,
            dashboard,
            feedback,
            import_history,
        )?,
        Command::Untrack {
            repo,
            local_only,
            dashboard,
        } => cmd_untrack(&repo, local_only, dashboard)?,
        Command::Activity { command } => {
            let root = state::root(Path::new("."))?;
            match command {
                ActivityCommand::Start { kind } => activity::start(&root, kind)?,
                ActivityCommand::Stop => activity::stop(&root)?,
                ActivityCommand::Status => activity::status(&root)?,
            }
        }
        Command::Pause { repo, minutes } => {
            state::set_tracking_pause(&state::root(&repo)?, Some(minutes))?;
            println!("Collection paused for {minutes} minutes.");
        }
        Command::Resume { repo } => {
            state::set_tracking_pause(&state::root(&repo)?, None)?;
            println!("Collection resumed.");
        }
        Command::Status { repo } => cmd_status(&repo)?,
        Command::Audit { repo } => cmd_audit(&repo)?,
        Command::Export {
            repo,
            preview,
            upload,
        } => cmd_export(&repo, preview, upload)?,
        Command::Ingest {
            repo,
            harness,
            source,
            session,
            session_started_ms,
        } => cmd_ingest(&repo, harness, &source, session, session_started_ms)?,
        Command::Watch {
            repo,
            harness,
            source,
            session,
            session_started_ms,
            interval_seconds,
        } => cmd_watch(
            &repo,
            harness,
            &source,
            session,
            session_started_ms,
            interval_seconds,
        )?,
        Command::Collect { repo, backfill } => cmd_collect(&repo, backfill)?,
        Command::Observe {
            repo,
            since_ms,
            interval_seconds,
        } => cmd_observe(&repo, since_ms, interval_seconds)?,
        Command::Process { repo } => cmd_process(&repo)?,
        Command::Transcript { repo } => cmd_transcript(&repo)?,
        Command::Dash { repo, online } => tui::run(&repo, online)?,
        Command::Login {
            token,
            api_key,
            device,
        } => cmd_login(token, api_key, device)?,
        Command::Logout => cmd_logout()?,
        Command::Whoami => cmd_whoami()?,
        Command::Sync {
            repo,
            force,
            background,
            install_background,
            device_worker,
        } => cmd_sync(&repo, force, background, install_background, device_worker)?,
        Command::Api {
            repo,
            method,
            path,
            body,
        } => cmd_api(&repo, method, path, body)?,
        Command::Mcp => cmd_mcp()?,
        Command::Acp { command } => match command {
            AcpCommand::Proxy { repo, command } => acp::run_proxy(&repo, &command)?,
        },
        Command::Harness { command } => match command {
            HarnessCommand::Install { repo } => cmd_install(&repo, false)?,
            HarnessCommand::Hook {
                repo,
                harness,
                event,
            } => {
                let blocked = harness::handle_hook(&repo, &harness, &event)?;
                if blocked && harness == "windsurf" {
                    return Ok(std::process::ExitCode::from(2));
                }
            }
            HarnessCommand::Focus { disable } => harness::configure_tmux_focus(disable)?,
            HarnessCommand::FocusEvent {
                repo,
                pane,
                direction,
            } => harness::record_tmux_focus(&repo, &pane, &direction)?,
            HarnessCommand::Aider { repo, args } => harness::run_aider(&repo, &args)?,
        },
        Command::CheckpointNudge { repo } => cmd_checkpoint_nudge(&repo)?,
        Command::Config { command } => match command {
            ConfigCommand::CheckpointTurnInterval { repo, value } => {
                cmd_config_checkpoint(&repo, value)?
            }
        },
        Command::Merge { repo } => cmd_merge(&repo)?,
        Command::Queue { command } => {
            let repo = Path::new(".");
            match command {
                QueueCommand::List => cmd_queue_list(repo)?,
                QueueCommand::Compact { dry_run } => cmd_queue_compact(repo, dry_run)?,
                QueueCommand::Clear => cmd_queue_clear(repo)?,
                QueueCommand::Process => cmd_queue_process(repo)?,
            }
        }
        Command::Purge { repo } | Command::Uninstall { repo } => cmd_purge(&repo)?,
        Command::Install { repo, global } => cmd_install(&repo, global)?,
        Command::Update { check: true, .. } => crate::commands::update::cmd_check()?,
        Command::Update { yes, .. } => crate::commands::update::cmd_update(yes)?,
    };
    Ok(std::process::ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests {
    use super::{Command, should_check_for_updates};
    use crate::processor::{EpisodeSummary, Outcome, ProcessorOutput};
    use crate::state::safe_terminal;
    use hackai_schema::{
        AgentState, DialogueTurn, EventId, FailureContext, InformationBucket, UserAct,
        VerificationState,
    };
    use std::path::PathBuf;

    #[test]
    fn background_sync_never_checks_for_updates() {
        let command = Command::Sync {
            repo: PathBuf::from("."),
            force: false,
            background: true,
            install_background: false,
            device_worker: false,
        };

        assert!(!should_check_for_updates(&command));
    }

    #[test]
    fn strips_controls_and_ansi() {
        assert_eq!(safe_terminal("ok\u{1b}[31mred\u{1b}[0m\nnext"), "okrednext");
    }

    #[test]
    fn transcript_shows_classified_user_agent_trace() {
        let output = ProcessorOutput {
            processor_version: "test",
            formula_version: 1,
            generated_at_unix_ms: 0,
            event_count: 1,
            dialogue_turns: vec![DialogueTurn {
                event_id: EventId("event".into()),
                reply_to: None,
                episode_id: "episode".into(),
                rule_version: 1,
                user_act: UserAct::ReportFailure,
                act_confidence_permille: 800,
                context: FailureContext::default(),
                new_information: InformationBucket::High,
                prompt_length_bucket: 2,
                fullcaps: false,
                answers_question: false,
                latency_bucket: 1,
                agent_state: AgentState::EditedRed,
                verification: VerificationState::Red,
                files_changed_bucket: 2,
                tool_errors: 1,
                reason_codes: vec!["VERIFICATION_RED".into()],
            }],
            episodes: vec![EpisodeSummary {
                session_group: "test-session".to_owned(),
                episode_id: "episode".into(),
                started_at_unix_ms: 0,
                ended_at_unix_ms: 0,
                event_count: 1,
                dialogue_turn_count: 1,
                attempts: 1,
                agent_name: "Codex".into(),
                session_titles: Vec::new(),
                process_delta: 0,
                pesdo_score_permille: 0,
                outcome: Outcome::EndedRed,
                resolved: false,
                response_to_prompt_millis: 0,
                activity_seconds: Default::default(),
                human_active_millis: 0,
                attended_agent_millis: 0,
                union_millis: 0,
                credited_millis: 0,
                credit_timeline: Vec::new(),
            }],
        };
        let rendered = crate::format_transcript(&output);
        assert!(rendered.contains("classifier confidence 80%"));
        assert!(rendered.contains("The agent's result failed a recorded check"));
        assert!(rendered.contains("the trace recorded 2 write actions and 1 tool errors"));
    }
}
