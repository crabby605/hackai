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
    import_history: bool,
) -> io::Result<()> {
    let r = state::tracking_root(repo)?;
    let s = state::state_dir(&r);
    let first_setup = !state::is_tracked(&r);
    let interactive = io::stdin().is_terminal() && io::stderr().is_terminal();
    let confirm = |prompt: &str| {
        Confirm::new()
            .with_prompt(prompt)
            .default(true)
            .interact()
            .map_err(io::Error::other)
    };
    let include_dashboard = dashboard || !local_only;
    let project_name = r
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or("project");
    println!("Tracking {} ({})", project_name, state::tracking_scope(&r));
    let track_prompt = if include_dashboard {
        "Track this folder and sync to the dashboard?"
    } else {
        "Track this folder locally?"
    };
    if interactive && !confirm(track_prompt)? {
        return Ok(());
    }
    let feedback = if interactive {
        confirm("Enable constructive feedback on how you collaborate with the AI?")?
    } else {
        !s.join("feedback-disabled").exists()
    };
    let parse_history = if interactive {
        confirm("Parse previous harness sessions in this folder?")?
    } else {
        import_history
    };

    // Finish adapter setup before persisting a new tracking enrollment.
    harness::install_adapters(&r)?;
    if let Err(error) = state::exclude_local_config(&r) {
        eprintln!("Could not exclude .hackai.cfg from Git: {error}");
    }
    println!("Installed harness hooks and MCP adapters for this folder.");
    println!("T3 Code is ready; HackAI tools will appear in new agent sessions.");
    println!("Codex may ask you to trust this project before running its hooks.");
    fs::create_dir_all(&s)?;
    let feedback_marker = s.join("feedback-disabled");
    if !feedback {
        fs::write(&feedback_marker, b"")?;
    } else if feedback_marker.exists() {
        fs::remove_file(&feedback_marker)?;
    }
    let history_cutoff = s.join("history-cutoff-ms");
    if parse_history && history_cutoff.exists() {
        fs::remove_file(&history_cutoff)?;
    }
    if first_setup && !parse_history {
        fs::write(history_cutoff, state::clock_millis()?.to_string())?;
    }
    fs::write(s.join("tracked"), b"v1\n")?;
    state::write_server_upload_consent(&r, include_dashboard)?;
    state::audit(&r, "track")?;

    if include_dashboard && !r.join("annotations/SKILL.md").is_file() {
        let installed = api::read_local_config(&r)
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
        if !api::has_configured_api_key(&r)? {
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
        println!(
            "Tracking was not enabled for server upload. Run `hackai track` to enable dashboard sync."
        );
    }
    Ok(())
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

    let dashboard_result = if delete_from_dashboard {
        delete_dashboard_project(&r)
    } else {
        Ok(())
    };

    state::write_server_upload_consent(&r, false)?;
    if let Err(error) = crate::commands::sync::remove_background_worker(&r) {
        eprintln!("Could not remove the background worker: {error}");
    }
    fs::remove_dir_all(&s)?;
    println!("Local HackAI state removed; existing git hooks were not changed.");
    dashboard_result
}

fn delete_dashboard_project(root: &Path) -> io::Result<()> {
    let (server_url, token) = api::resolve_credentials(root)?;
    let project_name = root
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("");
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
        println!("Project deleted from dashboard.");
    } else {
        println!("No dashboard project found with the name {project_name}.");
    }
    Ok(())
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
        println!("Queued uploads: {}", state::read_queue(&r)?.len());
    }
    let claude = state::discover_claude_transcripts(&r).unwrap_or_default();
    let codex = state::discover_codex_rollouts().unwrap_or_default();
    let opencode = state::discover_opencode_database();
    println!(
        "Available collectors: Claude Code {} transcript(s), Codex {} rollout(s), OpenCode {}",
        claude.len(),
        codex.len(),
        if opencode.is_some() {
            "database found"
        } else {
            "not found"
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
