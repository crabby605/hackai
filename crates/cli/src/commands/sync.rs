use crate::commands::queue_process::process_queue;
use crate::{api, evidence_export, state};
use sha2::Digest;
use std::{
    collections::HashMap,
    env, fs, io,
    io::Write,
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

const BACKGROUND_INTERVAL_SECONDS: u64 = 300;
const BACKGROUND_POLL_SECONDS: u64 = 1;
const DEVICE_WORKER_ARGUMENTS: &str = "sync --device-worker";
const UPDATE_CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_QUEUED_EVIDENCE_BYTES: u64 = 64 * 1024 * 1024;

pub fn cmd_sync(
    repo: &Path,
    force: bool,
    background: bool,
    install_background: bool,
    device_worker: bool,
) -> io::Result<()> {
    if device_worker {
        let mut last_sync = HashMap::<std::path::PathBuf, Instant>::new();
        let binary = env::current_exe()?;
        let installed = fs::metadata(&binary)?.modified()?;
        let mut update_check = None::<Instant>;
        loop {
            // The service manager restarts the worker after a failure, which
            // puts a newly installed version to work without a new login.
            if fs::metadata(&binary)
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|modified| modified != installed)
            {
                return Err(io::Error::other(
                    "hackai was updated; restarting the worker",
                ));
            }
            if update_check.is_none_or(|last| last.elapsed() >= UPDATE_CHECK_INTERVAL) {
                update_check = Some(Instant::now());
                if let Err(error) = crate::commands::update::notify_about_update() {
                    eprintln!("Update check failed: {error}");
                }
            }
            let projects = state::background_projects()?;
            for project in projects {
                state::adopt_standalone_state(&project);
                if state::is_definitely_untracked(&project) {
                    let _ = state::unregister_background_project(&project);
                    continue;
                }
                // Also covers a drive that is unplugged for now.
                if !state::is_tracked(&project) || !state::server_upload_consented(&project) {
                    continue;
                }
                if api::resolve_credentials(&project)
                    .is_err_and(|error| error.kind() == io::ErrorKind::NotFound)
                {
                    continue;
                }
                let requested = match state::take_background_sync_request(&project) {
                    Ok(requested) => requested,
                    Err(error) => {
                        eprintln!("Could not read sync request: {error}");
                        false
                    }
                };
                let due = last_sync.get(&project).is_none_or(|last| {
                    last.elapsed() >= Duration::from_secs(BACKGROUND_INTERVAL_SECONDS)
                });
                if !requested && !due {
                    continue;
                }
                last_sync.insert(project.clone(), Instant::now());
                if let Err(error) = sync_once(&project, false)
                    && error.kind() != io::ErrorKind::WouldBlock
                {
                    eprintln!(
                        "Background sync failed for {}: {error}",
                        state::safe_terminal(&project.display().to_string())
                    );
                }
            }
            std::thread::sleep(Duration::from_secs(BACKGROUND_POLL_SECONDS));
        }
    }
    let r = state::root(repo)?;
    if !state::is_tracked(&r) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "this directory is not tracked; run `hackai track` to choose whether to sync it",
        ));
    }
    if install_background {
        return install_background_worker(&r);
    }
    if background {
        let mut last_sync = None;
        while state::is_tracked(&r) && state::server_upload_consented(&r) {
            if api::resolve_credentials(&r).is_ok() {
                let requested = state::take_background_sync_request(&r)?;
                let due = last_sync.is_none_or(|last: Instant| {
                    last.elapsed() >= Duration::from_secs(BACKGROUND_INTERVAL_SECONDS)
                });
                if (requested || due) && state::server_upload_consented(&r) {
                    last_sync = Some(Instant::now());
                    if let Err(error) = sync_once(&r, force)
                        && error.kind() != io::ErrorKind::WouldBlock
                    {
                        eprintln!("Background sync failed: {error}");
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(BACKGROUND_POLL_SECONDS));
        }
        return Ok(());
    }
    sync_once(&r, force)
}

fn sync_once(r: &Path, force: bool) -> io::Result<()> {
    let _sync_lock = state::acquire_sync_lock(r)?;
    if !state::server_upload_consented(r) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "server upload is disabled for this project; run `hackai track --dashboard` to opt in",
        ));
    }

    println!("Processing…");
    if let Err(error) = crate::commands::collect::cmd_collect(r, false) {
        eprintln!("Collection could not finish. Syncing available local records: {error}");
    }
    crate::processor::process_and_write(r)?;

    // Try to resolve credentials. If unavailable and force, queue locally.
    let (server_url, token) = match api::resolve_credentials(r) {
        Ok(c) => c,
        Err(error) => {
            if force {
                let (payload, _) = api::build_sync_payload(r)?;
                state::enqueue_sync(r, r, payload, None)?;
                println!(
                    "Saved an unbound snapshot locally. Sign in and run sync to upload current project data."
                );
                return Ok(());
            }
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, error));
        }
    };
    // An API token may remain valid while the server has no upload key for this
    // install (for example after signing-policy migrations). Re-enroll the
    // existing local public key on every sync; this never rotates the account
    // token and is idempotent for the server.
    let signing_key = api::ensure_upload_key(&server_url, &token)?;
    crate::tokio_rt()?
        .block_on(api::api_cli_enroll_upload_key(
            &server_url,
            &token,
            &signing_key,
        ))
        .map_err(|error| {
            io::Error::new(
                error.kind(),
                format!("could not restore this device's upload signing key: {error}"),
            )
        })?;

    let use_codes = env::var_os("HACKAI_TRANSCRIPT_LABELS").is_none()
        && state::transcript_codes_enabled(r, &server_url)?;
    let build = |compact_codes: bool| -> io::Result<(api::SyncPayload, state::EventLogCursors)> {
        match api::build_sync_payload_with(r, compact_codes) {
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    && env::var_os("HACKAI_POLICY_PATH").is_none() =>
            {
                let policy = api::fetch_annotation_policy(&server_url)?;
                crate::harness::install_skill(r, crate::harness::InstallScope::Project, &policy)?;
                api::build_sync_payload_with(r, compact_codes)
            }
            result => result,
        }
    };
    let (mut payload, new_cursors) = build(use_codes)?;
    match state::compact_queue_for_upload(r) {
        Ok(compaction) if compaction.items_before > compaction.items_after => println!(
            "Coalesced {} queued snapshots into {} for this upload ({} → {} bytes).",
            compaction.items_before,
            compaction.items_after,
            compaction.bytes_before,
            compaction.bytes_after
        ),
        Ok(_) => {}
        Err(error) => eprintln!(
            "Existing retry snapshots were left untouched; continuing the current upload: {error}"
        ),
    }
    let mut upload = api::sync_to_server(&server_url, &token, payload.clone());
    if use_codes && matches!(&upload, Err(error) if error.kind() == io::ErrorKind::InvalidData) {
        eprintln!("Server rejected numeric transcript codes; retrying once with text labels.");
        if let Ok((label_payload, _)) = build(false) {
            payload = label_payload;
            upload = api::sync_to_server(&server_url, &token, payload.clone());
            if !matches!(&upload, Err(error) if error.kind() == io::ErrorKind::InvalidData) {
                let _ = state::set_transcript_codes_enabled(r, &server_url, false);
            }
        }
    }

    match upload {
        Ok(body) => {
            println!(
                "Synced project {} · {} episode(s) and {} derived turns",
                body.get("project_id")
                    .and_then(|v| v.as_i64())
                    .map_or_else(|| "-".to_owned(), |id| id.to_string()),
                body.get("episodes_synced")
                    .and_then(|v| v.as_i64())
                    .unwrap_or(0),
                body.get("transcript_turns_synced")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(0),
            );
            if body
                .get("hardware_review_required")
                .and_then(|value| value.as_bool())
                == Some(true)
            {
                eprintln!("This device was flagged for admin review; sync completed.");
            }
            if let Some(url) = body.get("github_url").and_then(|v| v.as_str()) {
                println!("Git origin: {url}");
            }
            state::audit(r, "sync")?;

            state::write_event_log_cursors(r, &new_cursors)?;

            let deferred = body
                .get("episodes_deferred")
                .and_then(|value| value.as_u64())
                .unwrap_or(0);
            if deferred == 0
                && let Err(error) = state::prune_uploaded_snapshots(
                    r,
                    &state::queue_destination(&server_url, &token),
                    &payload,
                )
            {
                eprintln!("Current activity synced. Could not prune older retries: {error}");
            }

            // The session upload is acknowledged independently from evidence.
            // Process old retries now so an evidence-schema error cannot keep
            // an oversized queue from being recovered during this upload.
            process_retry_queue_after_sync(r, &token, &server_url);
            let account = body.get("user_id").and_then(|value| value.as_i64());
            sync_evidence(r, &server_url, &token, account).map_err(|error| {
                io::Error::other(format!(
                    "Sessions synced. Evidence upload will retry: {error}"
                ))
            })?;
            if deferred > 0 {
                return Err(io::Error::other(format!(
                    "{deferred} oversized session(s) remain local. Other records synced successfully."
                )));
            }
            Ok(())
        }
        Err(e) => {
            eprintln!("Sync failed: {e}");
            if !should_queue_sync_failure(&e) {
                if e.kind() == io::ErrorKind::PermissionDenied {
                    eprintln!(
                        "The server rejected this API key. HackAI left the saved key and local records untouched. Check the account and server in Settings; sign in again only if you intentionally replaced the key."
                    );
                } else {
                    eprintln!(
                        "This request cannot succeed unchanged, so it was not added to the retry queue. Local records remain available."
                    );
                }
                return Err(e);
            }
            if let Err(queue_error) = state::enqueue_sync(
                r,
                r,
                payload,
                Some(state::queue_destination(&server_url, &token)),
            ) {
                let retry_note = if e.to_string().contains("503") {
                    " The server may have committed this batch before receipt signing failed; retries use batch IDs to avoid duplicate credit."
                } else {
                    ""
                };
                return Err(io::Error::other(format!(
                    "sync failed ({e}); the offline queue could not accept this snapshot ({queue_error}). Current activity remains in local event files and will be retried after the queue is recovered. Existing queued snapshots were left untouched.{retry_note}"
                )));
            }
            println!("Sync queued locally (will retry on next successful sync).");
            Err(io::Error::other("sync failed, queued for retry"))
        }
    }
}

/// Older offline data must never block the current snapshot that already synced.
fn process_retry_queue_after_sync(root: &Path, token: &str, server_url: &str) {
    match state::compact_queue_for_upload(root) {
        Ok(compaction) if compaction.items_before > compaction.items_after => println!(
            "Coalesced {} queued snapshots into {} before retry upload ({} → {} bytes).",
            compaction.items_before,
            compaction.items_after,
            compaction.bytes_before,
            compaction.bytes_after
        ),
        Ok(_) => {}
        Err(error) => eprintln!(
            "Current activity synced. Older queued snapshots were left untouched: {error}"
        ),
    }
    match state::read_queue(root) {
        Ok(queue) if !queue.is_empty() => {
            println!("Processing {} queued sync(s)...", queue.len());
            if let Err(error) = process_queue(root, token, server_url) {
                eprintln!(
                    "Current activity synced. Older queued snapshots remain local and could not be processed: {error}"
                );
            }
        }
        Ok(_) => {}
        Err(error)
            if error.kind() == io::ErrorKind::InvalidData
                && error.to_string().contains("exceeds the size limit") =>
        {
            eprintln!(
                "Current activity synced. The oversized main retry queue remains local: {error}"
            );
        }
        Err(error) => eprintln!(
            "Current activity synced. Older queued snapshots remain local and could not be read: {error}"
        ),
    }
    match state::read_overflow_queue(root) {
        Ok(queue) if !queue.is_empty() => {
            println!(
                "Processing {} separately saved retry snapshot(s)...",
                queue.len()
            );
            if let Err(error) = process_queue(root, token, server_url) {
                eprintln!(
                    "Current activity synced. Separately saved retries remain local: {error}"
                );
            }
        }
        Ok(_) => {}
        Err(error) => eprintln!(
            "Current activity synced. Separately saved retries could not be read: {error}"
        ),
    }
}

fn should_queue_sync_failure(error: &io::Error) -> bool {
    !matches!(
        error.kind(),
        io::ErrorKind::PermissionDenied | io::ErrorKind::InvalidData
    )
}

fn evidence_event_ids(bundle: &serde_json::Value) -> Vec<String> {
    bundle["events"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|event| event["event_id"].as_str().map(str::to_owned))
        .collect()
}

fn sync_evidence(repo: &Path, server: &str, token: &str, account: Option<i64>) -> io::Result<()> {
    let scope = account.map_or_else(
        || {
            format!(
                "key:{}",
                hex::encode(sha2::Sha256::digest(token.as_bytes()))
            )
        },
        |user_id| format!("user:{user_id}"),
    );
    let account_directory = hex::encode(sha2::Sha256::digest(
        format!("{server}\n{scope}").as_bytes(),
    ));
    let directory =
        state::ensure_state_subdirectory(repo, &["evidence-queue", account_directory.as_str()])?;
    // Uploads used to repeat the whole history whenever one event was added.
    let sent_path = directory.join("sent-events.txt");
    let mut sent = match state::read_regular_file_limited(
        &sent_path,
        MAX_QUEUED_EVIDENCE_BYTES,
        "uploaded evidence list",
    ) {
        Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error),
    };
    let mut known: std::collections::HashSet<String> = sent.lines().map(str::to_owned).collect();
    for entry in fs::read_dir(&directory)? {
        let file = entry?.path();
        if file
            .extension()
            .is_some_and(|extension| extension == "json")
            && let Ok(bytes) = state::read_regular_file_limited(
                &file,
                MAX_QUEUED_EVIDENCE_BYTES,
                "queued evidence bundle",
            )
            && let Ok(bundle) = serde_json::from_slice::<serde_json::Value>(&bytes)
        {
            // Rebuild bundles left by another version, so a fix also reaches
            // events that the server rejected before.
            if bundle["client_version"] != env!("CARGO_PKG_VERSION") {
                fs::remove_file(&file)?;
                continue;
            }
            known.extend(evidence_event_ids(&bundle));
        }
    }
    match evidence_export::build(repo, &known) {
        Ok(bundles) => {
            for bundle in bundles {
                let id = bundle.value["bundle_id"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("evidence bundle missing ID"))?;
                let file = directory.join(format!(
                    "{}.json",
                    hex::encode(sha2::Sha256::digest(id.as_bytes()))
                ));
                match state::read_regular_file_limited(
                    &file.with_extension("uploaded"),
                    0,
                    "evidence upload marker",
                ) {
                    Ok(_) => continue,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
                let bytes = serde_json::to_vec(&bundle.value).map_err(io::Error::other)?;
                state::write_private_file(&directory, &file, &bytes)?;
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    for entry in fs::read_dir(&directory)? {
        let file = entry?.path();
        if file.extension().and_then(|extension| extension.to_str()) != Some("json") {
            continue;
        }
        let bytes = match state::read_regular_file_limited(
            &file,
            MAX_QUEUED_EVIDENCE_BYTES,
            "queued evidence bundle",
        ) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let bundle: serde_json::Value = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        let ids = evidence_event_ids(&bundle);
        let response = match api::upload_evidence_bundle(server, token, bundle) {
            Ok(response) => response,
            // Leave a rejected bundle queued, but do not let it block the rest.
            Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                eprintln!("The server rejected an evidence bundle: {error}");
                continue;
            }
            Err(error) => return Err(error),
        };
        for id in ids {
            sent.push_str(&id);
            sent.push('\n');
        }
        state::write_private_file(&directory, &sent_path, sent.as_bytes())?;
        state::write_private_file(&directory, &file.with_extension("uploaded"), &[])?;
        if let Err(error) = fs::remove_file(file)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
        println!(
            "Synced redacted evidence · {} new event(s)",
            response
                .get("events_stored")
                .and_then(|value| value.as_u64())
                .unwrap_or(0)
        );
    }
    Ok(())
}

pub fn install_background_worker(repo: &Path) -> io::Result<()> {
    let executable = env::current_exe()?;
    if !matches!(env::consts::OS, "macos" | "linux" | "windows") {
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "automatic background sync is available on macOS, Linux, and Windows",
        ));
    }
    let added_project = state::register_background_project(repo)?;
    let install = if env::consts::OS == "macos" {
        install_launch_agent(&executable)
    } else if env::consts::OS == "linux" {
        install_systemd_user_service(&executable)
    } else {
        install_windows_task(&executable)
    };
    if let Err(error) = install {
        if added_project {
            let _ = remove_background_worker(repo);
        }
        return Err(error);
    }
    println!("Background sync installed. Sync runs every {BACKGROUND_INTERVAL_SECONDS} seconds.");
    Ok(())
}

const DEVICE_WORKER_ID: &str = "app.hackclub.hackai.background";

fn launch_agent_path() -> io::Result<std::path::PathBuf> {
    let home = dirs::home_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "home directory not found"))?;
    Ok(home
        .join("Library/LaunchAgents")
        .join("app.hackclub.hackai.background.plist"))
}

fn systemd_directory() -> io::Result<std::path::PathBuf> {
    dirs::config_dir()
        .map(|directory| directory.join("systemd/user"))
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::NotFound,
                "user configuration directory not found",
            )
        })
}

pub fn remove_background_worker(repo: &Path) -> io::Result<()> {
    if !state::unregister_background_project(repo)?.is_empty() {
        return Ok(());
    }
    match env::consts::OS {
        "macos" => {
            let file = launch_agent_path()?;
            if !file.try_exists()? {
                return Ok(());
            }
            let target = format!("gui/{}", current_uid()?);
            let stopped = Command::new("launchctl")
                .args(["bootout", &target])
                .arg(&file)
                .output()?;
            if !stopped.status.success() {
                let service = format!("{target}/{DEVICE_WORKER_ID}");
                let active = Command::new("launchctl")
                    .args(["print", &service])
                    .output()?;
                if active.status.success() {
                    return Err(io::Error::other(
                        "launchctl could not stop the background sync worker",
                    ));
                }
            }
            fs::remove_file(file)?;
        }
        "linux" => {
            let service = "hackai-background.service";
            let file = systemd_directory()?.join(service);
            if !file.try_exists()? {
                return Ok(());
            }
            systemctl_user(&["disable", "--now", service])?;
            fs::remove_file(file)?;
            systemctl_user(&["daemon-reload"])?;
        }
        "windows" => run_windows_task(WINDOWS_REMOVE_TASK, None)?,
        _ => {}
    }
    Ok(())
}

fn install_launch_agent(executable: &Path) -> io::Result<()> {
    let label = DEVICE_WORKER_ID;
    let plist = launch_agent_path()?;
    if let Some(directory) = plist.parent() {
        ensure_worker_directory(directory)?;
    }
    remove_legacy_launch_agents(&plist)?;
    let logs = dirs::data_local_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "user data directory not found"))?
        .join("hackai");
    ensure_worker_directory(&logs)?;
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>{label}</string><key>ProgramArguments</key><array><string>{}</string><string>sync</string><string>--device-worker</string></array><key>RunAtLoad</key><true/><key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict><key>StandardOutPath</key><string>{}</string><key>StandardErrorPath</key><string>{}</string></dict></plist>\n",
        xml_escape(&executable.to_string_lossy()),
        xml_escape(&logs.join("background-sync.log").to_string_lossy()),
        xml_escape(&logs.join("background-sync-error.log").to_string_lossy()),
    );
    ensure_worker_log(&logs.join("background-sync.log"))?;
    ensure_worker_log(&logs.join("background-sync-error.log"))?;
    write_worker_file(&plist, xml.as_bytes())?;
    let uid = current_uid()?;
    let target = format!("gui/{uid}");
    let _ = Command::new("launchctl")
        .args(["bootout", &target, &plist.to_string_lossy()])
        .status();
    let status = Command::new("launchctl")
        .args(["bootstrap", &target, &plist.to_string_lossy()])
        .status()?;
    if !status.success() {
        return Err(io::Error::other(
            "launchctl could not install the background sync worker",
        ));
    }
    Ok(())
}

fn remove_legacy_launch_agents(current: &Path) -> io::Result<()> {
    let directory = current
        .parent()
        .ok_or_else(|| io::Error::other("LaunchAgents directory is missing"))?;
    let entries = match fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let target = format!("gui/{}", current_uid()?);
    for entry in entries {
        let file = entry?.path();
        let Some(name) = file.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if file == current || !is_legacy_launch_agent_name(name) {
            continue;
        }
        let Ok(xml) = state::read_regular_file_limited(&file, 1_048_576, "legacy launch agent")
            .and_then(|bytes| String::from_utf8(bytes).map_err(io::Error::other))
        else {
            continue;
        };
        let Some(project) = plist_project_path(&xml) else {
            continue;
        };
        let project = Path::new(&project);
        if state::is_tracked(project) && state::server_upload_consented(project) {
            state::register_background_project(project)?;
        }
        let _ = Command::new("launchctl")
            .args(["bootout", &target])
            .arg(&file)
            .status();
        fs::remove_file(file)?;
    }
    Ok(())
}

fn is_legacy_launch_agent_name(name: &str) -> bool {
    name.strip_prefix("app.hackclub.hackai.")
        .and_then(|value| value.strip_suffix(".plist"))
        .is_some_and(is_legacy_project_hash)
}

fn is_legacy_systemd_service_name(name: &str) -> bool {
    name.strip_prefix("hackai-")
        .and_then(|value| value.strip_suffix(".service"))
        .is_some_and(is_legacy_project_hash)
}

fn is_legacy_project_hash(value: &str) -> bool {
    value.len() == 16
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn plist_project_path(xml: &str) -> Option<String> {
    let args = xml.split("<key>ProgramArguments</key><array>").nth(1)?;
    let mut values = args.split("</array>").next()?.split("<string>").skip(1);
    let decode = |value: &str| {
        value
            .replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
    };
    let executable = decode(values.next()?.split("</string>").next()?);
    if Path::new(&executable).file_name()?.to_str()? != "hackai" {
        return None;
    }
    let command = values.next()?.split("</string>").next()?;
    if command != "sync" {
        return None;
    }
    let path = decode(values.next()?.split("</string>").next()?);
    if values.next()?.split("</string>").next()? != "--background" {
        return None;
    }
    Some(path)
}

fn systemd_argument(path: &Path) -> io::Result<String> {
    let value = path.to_str().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "systemd worker paths must be UTF-8",
        )
    })?;
    if value.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "systemd worker paths cannot contain control characters",
        ));
    }
    let escaped = value
        .replace('\\', "\\\\")
        .replace('"', r#"\""#)
        .replace('%', "%%");
    Ok(format!("\"{escaped}\""))
}

fn systemd_unit(executable: &Path) -> io::Result<String> {
    let executable = systemd_argument(executable)?;
    let worker_arguments = DEVICE_WORKER_ARGUMENTS;
    Ok(format!(
        "[Unit]\nDescription=HackAI background sync\n\n[Service]\nExecStart=:{executable} {worker_arguments}\nRestart=on-failure\nRestartSec=30s\n\n[Install]\nWantedBy=default.target\n"
    ))
}

fn install_systemd_user_service(executable: &Path) -> io::Result<()> {
    let directory = systemd_directory()?;
    let service = "hackai-background.service";
    let unit = systemd_unit(executable)?;
    ensure_worker_directory(&directory)?;
    remove_legacy_systemd_services(&directory, service)?;
    write_worker_file(&directory.join(service), unit.as_bytes())?;
    systemctl_user(&["daemon-reload"])?;
    systemctl_user(&["enable", service])?;
    systemctl_user(&["restart", service])
}

fn ensure_worker_directory(directory: &Path) -> io::Result<()> {
    fs::create_dir_all(directory)?;
    let metadata = fs::symlink_metadata(directory)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "HackAI background worker path must be a real directory",
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn ensure_worker_log(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "HackAI background log path must be a regular file",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut options = fs::OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            options.open(path)?.sync_all()?;
        }
        Err(error) => return Err(error),
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn write_worker_file(path: &Path, contents: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "worker file has no parent"))?;
    ensure_worker_directory(parent)?;
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_symlink() || !metadata.is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "HackAI background worker file must be a regular file",
            ));
        }
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let temporary = parent.join(format!(".hackai-worker-{}.tmp", uuid::Uuid::new_v4()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    let result = file.write_all(contents).and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = result {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    if let Err(error) = state::replace_file(&temporary, path) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    Ok(())
}

fn remove_legacy_systemd_services(directory: &Path, current: &str) -> io::Result<()> {
    let entries = fs::read_dir(directory)?;
    for entry in entries {
        let file = entry?.path();
        let Some(name) = file.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name == current || !is_legacy_systemd_service_name(name) {
            continue;
        }
        let Ok(contents) =
            state::read_regular_file_limited(&file, 1_048_576, "legacy systemd unit")
                .and_then(|bytes| String::from_utf8(bytes).map_err(io::Error::other))
        else {
            continue;
        };
        let Some(project) = systemd_project_path(&contents) else {
            continue;
        };
        let project = Path::new(&project);
        if state::is_tracked(project) && state::server_upload_consented(project) {
            state::register_background_project(project)?;
        }
        let _ = systemctl_user(&["disable", "--now", name]);
        fs::remove_file(file)?;
    }
    systemctl_user(&["daemon-reload"])
}

fn systemd_project_path(unit: &str) -> Option<String> {
    let command = unit
        .lines()
        .find_map(|line| line.strip_prefix("ExecStart="))?;
    let (executable, args) = command.split_once(" sync ")?;
    let executable = executable
        .strip_prefix(':')
        .unwrap_or(executable)
        .trim_matches('"');
    if Path::new(executable).file_name()?.to_str()? != "hackai" {
        return None;
    }
    let path = args.strip_suffix(" --background")?;
    Some(
        path.trim_matches('"')
            .replace("\\\\", "\\")
            .replace(r#"\\\""#, "\"")
            .replace("%%", "%"),
    )
}

fn systemctl_user(arguments: &[&str]) -> io::Result<()> {
    let output = Command::new("systemctl")
        .arg("--user")
        .args(arguments)
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "systemctl --user {} failed: {}",
            arguments.join(" "),
            state::safe_terminal(String::from_utf8_lossy(&output.stderr).trim()),
        )));
    }
    Ok(())
}

const WINDOWS_INSTALL_TASK: &str = r#"
$ErrorActionPreference = 'Stop'
$identity = [System.Security.Principal.WindowsIdentity]::GetCurrent()
$name = $env:HACKAI_TASK_NAME + '-' + $identity.User.Value
$legacy = @()
foreach ($task in (Get-ScheduledTask -TaskPath '\' -ErrorAction SilentlyContinue)) {
  if ($task.TaskName -notmatch '^HackAI-[a-f0-9]{16}$' -or
      $task.Principal.UserId -notin @($identity.Name, $identity.User.Value)) { continue }
  $oldAction = $task.Actions | Where-Object {
    $_.Execute -match '(?i)(^|[\\/])hackai(?:\.exe)?$' -and
    $_.Arguments -match '^\s*sync\s+".+"\s+--background\s*$'
  }
  if ($oldAction) { $legacy += $task }
}
foreach ($task in $legacy) {
  if ($task.State -eq 'Running') { Stop-ScheduledTask -InputObject $task }
  Unregister-ScheduledTask -InputObject $task -Confirm:$false
}
$user = $identity.Name
$existing = Get-ScheduledTask -TaskName $name -TaskPath '\' -ErrorAction SilentlyContinue
if ($existing -and $existing.State -eq 'Running') { Stop-ScheduledTask -InputObject $existing }
$action = New-ScheduledTaskAction -Execute $env:HACKAI_TASK_EXECUTABLE -Argument $env:HACKAI_TASK_ARGUMENTS
$trigger = New-ScheduledTaskTrigger -AtLogOn -User $user
$principal = New-ScheduledTaskPrincipal -UserId $user -LogonType Interactive -RunLevel Limited
$settings = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries -ExecutionTimeLimit ([TimeSpan]::Zero) -MultipleInstances IgnoreNew -RestartCount 3 -RestartInterval (New-TimeSpan -Minutes 1)
Register-ScheduledTask -TaskName $name -TaskPath '\' -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null
Start-ScheduledTask -TaskName $name -TaskPath '\'
"#;

const WINDOWS_REMOVE_TASK: &str = r#"
$ErrorActionPreference = 'Stop'
$sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$name = 'HackAI-Background-' + $sid
foreach ($task in (Get-ScheduledTask -TaskName $name -TaskPath '\' -ErrorAction SilentlyContinue)) {
  if ($task.State -eq 'Running') { Stop-ScheduledTask -InputObject $task }
  Unregister-ScheduledTask -InputObject $task -Confirm:$false
}
"#;

fn install_windows_task(executable: &Path) -> io::Result<()> {
    migrate_windows_projects()?;
    run_windows_task(
        WINDOWS_INSTALL_TASK,
        Some((executable, DEVICE_WORKER_ARGUMENTS)),
    )
}

fn migrate_windows_projects() -> io::Result<()> {
    let script = r#"
$sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$current = 'HackAI-Background-' + $sid
$paths = @()
foreach ($task in (Get-ScheduledTask -TaskPath '\' -ErrorAction SilentlyContinue | Where-Object {
  $_.TaskName -match '^HackAI-[a-f0-9]{16}$' -and $_.TaskName -ne $current -and
  $_.Principal.UserId -in @([System.Security.Principal.WindowsIdentity]::GetCurrent().Name, $sid)
})) {
  foreach ($action in $task.Actions) {
    if ($action.Execute -notmatch '(?i)(^|[\\/])hackai(?:\.exe)?$') { continue }
    if ($action.Arguments -match '^\s*sync\s+"([^"]+)"\s+--background\s*$') { $paths += $Matches[1] }
  }
}
ConvertTo-Json -Compress -InputObject ([pscustomobject]@{ paths = @($paths) })
"#;
    let output = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "could not inspect existing background sync tasks: {}",
            state::safe_terminal(String::from_utf8_lossy(&output.stderr).trim()),
        )));
    }
    let response: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(io::Error::other)?;
    let paths = response["paths"]
        .as_array()
        .ok_or_else(|| io::Error::other("task migration returned an invalid path list"))?;
    for path in paths.iter().filter_map(serde_json::Value::as_str) {
        let project = Path::new(&path);
        if state::is_tracked(project) && state::server_upload_consented(project) {
            state::register_background_project(project)?;
        }
    }
    Ok(())
}

fn run_windows_task(script: &str, action: Option<(&Path, &str)>) -> io::Result<()> {
    let mut command = Command::new("powershell.exe");
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("HACKAI_TASK_NAME", "HackAI-Background");
    if let Some((executable, arguments)) = action {
        command
            .env("HACKAI_TASK_EXECUTABLE", executable)
            .env("HACKAI_TASK_ARGUMENTS", arguments);
    }
    let output = command.output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "Task Scheduler could not update background sync: {}",
            state::safe_terminal(String::from_utf8_lossy(&output.stderr).trim()),
        )));
    }
    Ok(())
}

fn current_uid() -> io::Result<String> {
    let output = Command::new("id").arg("-u").output()?;
    if !output.status.success() {
        return Err(io::Error::other("could not determine current user ID"));
    }
    String::from_utf8(output.stdout)
        .map_err(io::Error::other)
        .map(|value| value.trim().to_owned())
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn cmd_api(repo: &Path, method: String, path: String, body: Option<String>) -> io::Result<()> {
    let root = state::root(repo)?;
    let (server_url, token) = api::resolve_credentials(&root)?;
    let body = body
        .map(|value| serde_json::from_str(&value))
        .transpose()
        .map_err(|error| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("invalid JSON body: {error}"),
            )
        })?;
    let response = api::api_request(&server_url, &token, &method, &path, body)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&response).map_err(io::Error::other)?
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_transient_sync_failures_create_retry_snapshots() {
        for kind in [io::ErrorKind::PermissionDenied, io::ErrorKind::InvalidData] {
            assert!(!should_queue_sync_failure(&io::Error::new(
                kind,
                "permanent failure"
            )));
        }
        for kind in [
            io::ErrorKind::Other,
            io::ErrorKind::TimedOut,
            io::ErrorKind::ConnectionReset,
            io::ErrorKind::ConnectionAborted,
            io::ErrorKind::NotConnected,
            io::ErrorKind::UnexpectedEof,
        ] {
            assert!(should_queue_sync_failure(&io::Error::new(
                kind,
                "transient failure"
            )));
        }
    }

    #[test]
    fn damaged_retry_queue_is_preserved_without_blocking_current_sync() -> io::Result<()> {
        let root = env::temp_dir().join(format!("hackai-corrupt-queue-{}", uuid::Uuid::new_v4()));
        state::write_state_file(&root, "sync_queue.json", b"{not valid json")?;
        let queue_path = root.join(".hackai/sync_queue.json");
        let before = fs::read(&queue_path)?;

        process_retry_queue_after_sync(&root, "unused-token", "https://unused.example");

        assert_eq!(fs::read(&queue_path)?, before);
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[test]
    fn concurrent_sync_cannot_take_project_lock() -> io::Result<()> {
        let root = env::temp_dir().join(format!("hackai-sync-{}", uuid::Uuid::new_v4()));
        let first = state::acquire_sync_lock(&root)?;
        let competing = state::acquire_sync_lock(&root);
        drop(first);
        let next = state::acquire_sync_lock(&root)?;
        drop(next);
        fs::remove_dir_all(root)?;
        assert!(matches!(competing, Err(error) if error.kind() == io::ErrorKind::WouldBlock));
        Ok(())
    }

    #[test]
    fn windows_worker_uses_shared_device_worker_arguments() {
        assert_eq!(DEVICE_WORKER_ARGUMENTS, "sync --device-worker");
        assert!(WINDOWS_INSTALL_TASK.contains("$env:HACKAI_TASK_ARGUMENTS"));
        assert!(WINDOWS_INSTALL_TASK.contains("'^HackAI-[a-f0-9]{16}$'"));
        assert!(WINDOWS_INSTALL_TASK.contains("--background\\s*$"));
        assert!(WINDOWS_REMOVE_TASK.contains("$name = 'HackAI-Background-' + $sid"));
        assert!(!WINDOWS_REMOVE_TASK.contains("TaskName -like 'HackAI-*'"));
        assert!(is_legacy_project_hash("0123456789abcdef"));
        assert!(!is_legacy_project_hash("my-helper"));
    }

    #[test]
    fn legacy_worker_cleanup_only_matches_previous_hackai_names() {
        assert!(is_legacy_launch_agent_name(
            "app.hackclub.hackai.0123456789abcdef.plist"
        ));
        assert!(!is_legacy_launch_agent_name(
            "app.hackclub.hackai.user-agent.plist"
        ));
        assert!(is_legacy_systemd_service_name(
            "hackai-0123456789abcdef.service"
        ));
        assert!(!is_legacy_systemd_service_name("hackai-backup.service"));
        assert!(!is_legacy_project_hash("0123456789ABCDEf"));
    }

    #[test]
    fn legacy_launch_agent_parser_requires_hackai_background_command() {
        let valid = r#"<key>ProgramArguments</key><array><string>/Users/me/bin/hackai</string><string>sync</string><string>/Users/me/Repo &amp; Stuff</string><string>--background</string></array>"#;
        assert_eq!(
            plist_project_path(valid).as_deref(),
            Some("/Users/me/Repo & Stuff")
        );
        assert!(plist_project_path(
            "<key>ProgramArguments</key><array><string>/tmp/other</string><string>sync</string><string>/tmp/project</string><string>--background</string></array>"
        )
        .is_none());
        assert!(plist_project_path(
            "<key>ProgramArguments</key><array><string>/tmp/hackai</string><string>sync</string><string>--device-worker</string></array>"
        )
        .is_none());
    }

    #[test]
    fn legacy_systemd_parser_requires_hackai_background_command() {
        let valid = "[Service]\nExecStart=:\"/opt/HackAI bin/hackai\" sync \"/tmp/Project %%n $HOME\" --background\n";
        assert_eq!(
            systemd_project_path(valid).as_deref(),
            Some("/tmp/Project %n $HOME")
        );
        assert!(
            systemd_project_path(
                "[Service]\nExecStart=/opt/other sync /tmp/project --background\n"
            )
            .is_none()
        );
    }

    #[test]
    fn systemd_worker_keeps_executable_path_literal() -> io::Result<()> {
        let unit = systemd_unit(Path::new("/opt/HackAI bin/hackai"))?;
        assert!(unit.contains("ExecStart=:\"/opt/HackAI bin/hackai\" sync --device-worker"));
        assert!(systemd_argument(Path::new("/tmp/one\ntwo")).is_err());
        assert!(unit.contains("Restart=on-failure"));
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn worker_config_writes_replace_links_without_touching_targets() -> io::Result<()> {
        let root = env::temp_dir().join(format!("hackai-worker-path-{}", uuid::Uuid::new_v4()));
        let directory = root.join("config");
        fs::create_dir_all(&directory)?;
        let outside = root.join("outside");
        fs::write(&outside, b"keep")?;
        let config = directory.join("worker.plist");
        std::os::unix::fs::symlink(&outside, &config)?;

        let error = write_worker_file(&config, b"new config")
            .err()
            .ok_or_else(|| io::Error::other("worker config symlink unexpectedly accepted"))?;
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&outside)?, b"keep");

        fs::remove_file(&config)?;
        write_worker_file(&config, b"first")?;
        write_worker_file(&config, b"second")?;
        assert_eq!(fs::read(&config)?, b"second");
        fs::remove_dir_all(root)?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn worker_logs_reject_symbolic_links() -> io::Result<()> {
        let root = env::temp_dir().join(format!("hackai-worker-log-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root)?;
        let outside = root.join("outside");
        fs::write(&outside, b"keep")?;
        let log = root.join("worker.log");
        std::os::unix::fs::symlink(&outside, &log)?;

        let error = ensure_worker_log(&log)
            .err()
            .ok_or_else(|| io::Error::other("worker log symlink unexpectedly accepted"))?;
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(fs::read(&outside)?, b"keep");
        fs::remove_dir_all(root)?;
        Ok(())
    }
}
