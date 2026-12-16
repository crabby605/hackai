use crate::{api, harness, state, tokio_rt};
use dialoguer::Confirm;
use std::{
    fs,
    io::{self, IsTerminal},
    path::Path,
};

pub fn cmd_track(
    repo: &Path,
    local_only: bool,
    dashboard: bool,
    feedback_opt_in: bool,
    import_history: bool,
) -> io::Result<()> {
    let r = state::tracking_root(repo)?;
    let first_setup = !state::is_tracked(&r);
    let interactive = io::stdin().is_terminal() && io::stderr().is_terminal();
    let confirm = |prompt: &str| {
        Confirm::new()
            .with_prompt(prompt)
            .default(true)
            .interact()
            .map_err(io::Error::other)
    };
    let include_dashboard = dashboard_upload_enabled(interactive, local_only, dashboard);
    let project_name = r
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("project");
    println!(
        "Selected {} ({})",
        state::safe_terminal(project_name),
        state::tracking_scope(&r)
    );
    let track_prompt = if include_dashboard {
        "Track this folder and sync to the dashboard?"
    } else {
        "Track this folder locally?"
    };
    if interactive && !confirm(track_prompt)? {
        return Ok(());
    }
    if !interactive && !dashboard && !local_only {
        println!("Non-interactive tracking is local-only. Pass --dashboard to enable uploads.");
    }
    let feedback = if interactive {
        confirm("Enable constructive feedback on how you collaborate with the AI?")?
    } else {
        noninteractive_feedback_enabled(first_setup, feedback_opt_in, state::feedback_enabled(&r))
    };
    let parse_history = if interactive {
        confirm("Parse previous harness sessions in this folder?")?
    } else {
        import_history
    };
    if !interactive && feedback_opt_in {
        println!("Constructive collaboration feedback is enabled.");
    }

    // Finish adapter setup before persisting a new tracking enrollment.
    let adapter_report = harness::install_adapters(&r)?;
    let annotation_policy_path = r.join("annotations/SKILL.md");
    let bundled_policy = include_str!("../../../../annotations/SKILL.md");
    let (annotation_policy_missing, existing_policy) =
        match fs::read_to_string(&annotation_policy_path) {
            Ok(policy) => (false, Some(policy)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (true, None),
            Err(error) => return Err(error),
        };
    harness::install_skill(
        &r,
        harness::InstallScope::Project,
        existing_policy.as_deref().unwrap_or(bundled_policy),
    )?;
    if let Err(error) = state::exclude_local_config(&r) {
        eprintln!("Could not exclude .hackai.cfg from Git: {error}");
    }
    println!("Installed project-local harness hooks and MCP configuration where supported.");
    if let Some(error) = adapter_report.t3_mcp_setup_error {
        eprintln!("T3 Code MCP setup deferred: {error}");
        println!(
            "T3 Code is not configured yet; new T3 Code sessions will not see HackAI tools until setup succeeds."
        );
    } else {
        println!("T3 Code MCP is configured in your user settings.");
        println!("T3 Code is ready; HackAI tools will appear in new agent sessions.");
    }
    println!("Codex may ask you to trust this project before running its hooks.");
    let s = state::ensure_state_directory(&r)?;
    if !feedback {
        state::write_state_file(&r, "feedback-disabled", b"")?;
    } else {
        let feedback_marker = s.join("feedback-disabled");
        if feedback_marker.exists() {
            fs::remove_file(feedback_marker)?;
        }
    }
    let history_cutoff = s.join("history-cutoff-ms");
    if parse_history && history_cutoff.exists() {
        fs::remove_file(&history_cutoff)?;
    }
    if first_setup && !parse_history {
        state::write_state_file(
            &r,
            "history-cutoff-ms",
            state::clock_millis()?.to_string().as_bytes(),
        )?;
    }
    state::write_state_file(&r, "tracked", b"v1\n")?;
    state::write_server_upload_consent(&r, include_dashboard)?;
    state::audit(&r, "track")?;

    if include_dashboard && annotation_policy_missing {
        let installed = api::read_account_config(&r)
            .and_then(|config| api::resolve_server_url(&config))
            .and_then(|server| api::fetch_annotation_policy(&server))
            .and_then(|policy| harness::install_skill(&r, harness::InstallScope::Project, &policy));
        if let Err(error) = installed {
            eprintln!("Annotation setup deferred: {error}");
        }
    }
    if parse_history && let Err(error) = crate::commands::collect::cmd_collect(&r, true) {
        eprintln!("Initial collection deferred: {error}");
    }

    if include_dashboard {
        if cfg!(any(
            target_os = "macos",
            target_os = "linux",
            target_os = "windows"
        )) {
            match crate::commands::sync::install_background_worker(&r) {
                Ok(()) => println!("Background sync is ready."),
                Err(error) => eprintln!(
                    "Tracking is enabled. Background sync could not start: {error}. Use `hackai sync` to upload manually."
                ),
            }
        } else {
            println!("Dashboard tracking is ready.");
        }
        let credentials = api::resolve_credentials(&r);
        if let Err(error) = credentials {
            if error.kind() != io::ErrorKind::NotFound {
                eprintln!("Tracking is enabled. Check your dashboard configuration: {error}");
                return Ok(());
            }
            if interactive {
                println!("Connect your account to finish dashboard setup.");
                if let Err(error) = crate::commands::auth::cmd_login_for(&r, None, None, false) {
                    eprintln!("Tracking is set up; sign-in can be completed later: {error}");
                    eprintln!("Run `hackai login`, then `hackai sync` to upload activity.");
                    return Ok(());
                }
            } else {
                println!("Next: run `hackai login`, then `hackai sync` to upload activity.");
                return Ok(());
            }
        }
        if let Err(error) = crate::commands::sync::cmd_sync(&r, false, false, false, false) {
            eprintln!("Tracking is set up, but the first sync did not finish: {error}");
            eprintln!("Run `hackai sync` to retry.");
        }
    } else {
        if let Err(error) = crate::commands::sync::remove_background_worker(&r) {
            eprintln!("Upload consent is off. Could not remove the background worker: {error}");
        }
        if interactive {
            println!("Tracking was not enabled for server upload.");
        } else {
            println!("Tracking is local-only. Run `hackai track --dashboard` to enable uploads.");
        }
    }
    Ok(())
}

fn dashboard_upload_enabled(interactive: bool, local_only: bool, explicit_opt_in: bool) -> bool {
    explicit_opt_in || (!local_only && interactive)
}

fn noninteractive_feedback_enabled(
    first_setup: bool,
    explicit_opt_in: bool,
    previously_enabled: bool,
) -> bool {
    if first_setup || explicit_opt_in {
        explicit_opt_in
    } else {
        previously_enabled
    }
}

pub fn cmd_untrack(repo: &Path, local_only: bool, dashboard: bool) -> io::Result<()> {
    let r = state::root(repo)?;
    let s = state::state_dir(&r);

    if !s.exists() {
        println!("Not tracking this folder.");
        return Ok(());
    }

    let delete_from_dashboard = if local_only {
        false
    } else if dashboard {
        true
    } else {
        Confirm::new()
            .with_prompt("Also delete this project from your dashboard?")
            .default(false)
            .interact()
            .map_err(io::Error::other)?
    };

    // Keep local state when this fails, so the delete can be retried.
    if delete_from_dashboard {
        delete_dashboard_project(&r)?;
    }

    state::write_server_upload_consent(&r, false)?;
    if let Err(error) = crate::commands::sync::remove_background_worker(&r) {
        eprintln!("Could not remove the background worker: {error}");
    }
    fs::remove_dir_all(&s)?;
    println!("Local HackAI state removed; existing git hooks were not changed.");
    Ok(())
}

fn delete_dashboard_project(root: &Path) -> io::Result<()> {
    let (server_url, token) = api::resolve_credentials(root)?;
    // The server names a project after its GitHub repository, not its folder.
    let remote = crate::git::git_remote_url(root).unwrap_or_default();
    let project_name = crate::git::github_repo_name(&remote)
        .or_else(|| root.file_name().and_then(|name| name.to_str()))
        .unwrap_or("")
        .trim();
    let rt = tokio_rt()?;
    let projects = rt.block_on(api::api_get_projects(&server_url, &token))?;
    if let Some(project) = projects
        .iter()
        .find(|project| project["name"].as_str() == Some(project_name))
    {
        let id = project["id"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| project["id"].as_i64().map(|id| id.to_string()))
            .ok_or_else(|| io::Error::other("dashboard project response has no ID"))?;
        rt.block_on(api::api_delete_project(&server_url, &token, &id))?;
        println!(
            "Deleted {} from the dashboard.",
            state::safe_terminal(project_name)
        );
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!(
                "no dashboard project named {}; nothing was removed. Run `hackai untrack --local-only` to remove only the local data",
                state::safe_terminal(project_name)
            ),
        ))
    }
}

pub fn cmd_status(repo: &Path) -> io::Result<()> {
    let r = state::root(repo)?;
    let tracked = state::is_tracked(&r);
    let upload_enabled = tracked && state::server_upload_consented(&r);
    println!(
        "{}",
        if !tracked {
            "not tracked"
        } else if state::tracking_paused(&r)? {
            "tracked (collection paused)"
        } else if !upload_enabled {
            "tracked (local-only)"
        } else if api::resolve_credentials(&r).is_err() {
            "tracked (dashboard upload enabled, check API key configuration)"
        } else {
            "tracked (dashboard upload enabled)"
        }
    );
    if upload_enabled {
        if let Err(error) = api::resolve_credentials(&r) {
            eprintln!("Dashboard configuration: {error}");
        }
        match state::read_queue(&r) {
            Ok(queue) => println!("Queued uploads: {}", queue.len()),
            Err(error) => eprintln!(
                "Queued uploads could not be inspected; local snapshots were left untouched: {error}"
            ),
        }
    }
    let claude = state::discover_claude_transcripts(&r, &state::linked_worktrees(&r))?;
    let codex = state::discover_codex_rollouts()?;
    let gemini = state::discover_gemini_sessions()?;
    let opencode = state::discover_opencode_database();
    println!(
        "Available collectors: Claude Code {} transcript(s), Codex {} rollout(s), Gemini CLI {} session(s) on this device, OpenCode {}",
        claude.len(),
        codex.len(),
        gemini.len(),
        if opencode.is_some() {
            "database found"
        } else {
            "not found"
        }
    );
    let antigravity_running = harness::antigravity_process_running();
    let antigravity_hooks = harness::antigravity_hooks_configured(&r);
    println!(
        "Antigravity: {}; project hooks {}. Check `/hooks` in Antigravity to confirm they loaded; history import is not available.",
        if antigravity_running {
            "process running"
        } else {
            "process not detected"
        },
        if antigravity_hooks {
            "configured"
        } else {
            "not configured (run `hackai track` in this project)"
        }
    );
    Ok(())
}

pub fn cmd_audit(repo: &Path) -> io::Result<()> {
    let r = state::root(repo)?;
    state::audit(&r, "audit")?;
    println!(
        "Audit log location: {}",
        state::safe_terminal(
            &state::state_dir(&r)
                .join("audit.jsonl")
                .display()
                .to_string()
        )
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{dashboard_upload_enabled, noninteractive_feedback_enabled};

    #[test]
    fn noninteractive_tracking_needs_explicit_upload_consent() {
        assert!(!dashboard_upload_enabled(false, false, false));
        assert!(!dashboard_upload_enabled(false, true, false));
        assert!(dashboard_upload_enabled(false, false, true));
        assert!(dashboard_upload_enabled(true, false, false));
        assert!(!dashboard_upload_enabled(true, true, false));
    }

    #[test]
    fn noninteractive_feedback_is_opt_in_for_new_tracking() {
        assert!(!noninteractive_feedback_enabled(true, false, false));
        assert!(noninteractive_feedback_enabled(true, true, false));
        assert!(!noninteractive_feedback_enabled(false, false, false));
        assert!(noninteractive_feedback_enabled(false, true, false));
        assert!(noninteractive_feedback_enabled(false, false, true));
    }
}
