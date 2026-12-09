use crate::commands::queue_process::process_queue;
use crate::{api, evidence_export, state};
use sha2::Digest;
use std::{env, fs, io, path::Path, process::Command, time::Duration};

const BACKGROUND_INTERVAL_SECONDS: u64 = 300;

pub fn cmd_sync(
    repo: &Path,
    force: bool,
    background: bool,
    install_background: bool,
) -> io::Result<()> {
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
        while state::is_tracked(&r) && state::server_upload_consented(&r) {
            if api::resolve_credentials(&r).is_ok()
                && state::server_upload_consented(&r)
                && let Err(error) = sync_once(&r, force)
                && error.kind() != io::ErrorKind::WouldBlock
            {
                eprintln!("Background sync failed: {error}");
            }
            std::thread::sleep(Duration::from_secs(BACKGROUND_INTERVAL_SECONDS));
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

    let (payload, new_cursors) = match api::build_sync_payload(r) {
        Err(error)
            if error.kind() == io::ErrorKind::NotFound
                && env::var_os("HACKAI_POLICY_PATH").is_none() =>
        {
            let policy = api::fetch_annotation_policy(&server_url)?;
            crate::harness::install_skill(r, crate::harness::InstallScope::Project, &policy)?;
            api::build_sync_payload(r)?
        }
        result => result?,
    };

    let queue = state::read_queue(r)?;
    if !queue.is_empty() {
        println!("Processing {} queued sync(s)...", queue.len());
        process_queue(r, &token, &server_url)?;
    }
    match api::sync_to_server(&server_url, &token, payload.clone()) {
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

            // The main upload is acknowledged independently from evidence.
            let account = body.get("user_id").and_then(|value| value.as_i64());
            sync_evidence(r, &server_url, &token, account).map_err(|error| {
                io::Error::other(format!(
                    "Sessions synced. Evidence upload will retry: {error}"
                ))
            })?;
            let deferred = body
                .get("episodes_deferred")
                .and_then(|value| value.as_u64())
                .unwrap_or(0);
            if deferred > 0 {
                return Err(io::Error::other(format!(
                    "{deferred} oversized session(s) remain local. Other records synced successfully."
                )));
            }
            Ok(())
        }
        Err(e) => {
            eprintln!("Sync failed: {e}");
            state::enqueue_sync(
                r,
                r,
                payload,
                Some(state::queue_destination(&server_url, &token)),
            )?;
            println!("Sync queued locally (will retry on next successful sync).");
            Err(io::Error::other("sync failed, queued for retry"))
        }
    }
}

fn sync_evidence(repo: &Path, server: &str, token: &str, account: Option<i64>) -> io::Result<()> {
    let scope = account.map_or_else(
        || format!("key:{:x}", sha2::Sha256::digest(token.as_bytes())),
        |user_id| format!("user:{user_id}"),
    );
    let directory = state::state_dir(repo).join("evidence-queue").join(format!(
        "{:x}",
        sha2::Sha256::digest(format!("{server}\n{scope}").as_bytes()),
    ));
    match evidence_export::build(repo) {
        Ok(bundles) => {
            fs::create_dir_all(&directory)?;
            for bundle in bundles {
                let id = bundle.value["bundle_id"]
                    .as_str()
                    .ok_or_else(|| io::Error::other("evidence bundle missing ID"))?;
                let file =
                    directory.join(format!("{:x}.json", sha2::Sha256::digest(id.as_bytes())));
                if file.with_extension("uploaded").exists() {
                    continue;
                }
                let temp = directory.join(format!("{}.tmp", uuid::Uuid::new_v4()));
                let bytes = serde_json::to_vec(&bundle.value).map_err(io::Error::other)?;
                if let Err(error) =
                    fs::write(&temp, bytes).and_then(|()| state::replace_file(&temp, &file))
                {
                    let _ = fs::remove_file(temp);
                    return Err(error);
                }
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    if !directory.is_dir() {
        return Ok(());
    }
    for entry in fs::read_dir(directory)? {
        let file = entry?.path();
        if file.extension().and_then(|extension| extension.to_str()) != Some("json") {
            continue;
        }
        let bytes = match fs::read(&file) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        let bundle = serde_json::from_slice(&bytes).map_err(io::Error::other)?;
        let response = api::upload_evidence_bundle(server, token, bundle)?;
        fs::write(file.with_extension("uploaded"), [])?;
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
    let project_hash = &background_project_hash(repo);
    match env::consts::OS {
        "macos" => install_launch_agent(repo, &executable, project_hash)?,
        "linux" => install_systemd_user_service(repo, &executable, project_hash)?,
        "windows" => install_windows_task(repo, &executable, project_hash)?,
        _ => {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "automatic background sync is available on macOS, Linux, and Windows",
            ));
        }
    }
    println!("Background sync installed. Sync runs every {BACKGROUND_INTERVAL_SECONDS} seconds.");
    Ok(())
}

fn background_project_hash(repo: &Path) -> String {
    format!(
        "{:x}",
        sha2::Sha256::digest(repo.as_os_str().as_encoded_bytes())
    )[..16]
        .to_owned()
}

fn launch_agent_path(project_hash: &str) -> io::Result<std::path::PathBuf> {
    let home = dirs::home_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "home directory not found"))?;
    Ok(home
        .join("Library/LaunchAgents")
        .join(format!("app.hackclub.hackai.{project_hash}.plist")))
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
    let project_hash = background_project_hash(repo);
    match env::consts::OS {
        "macos" => {
            let file = launch_agent_path(&project_hash)?;
            if !file.try_exists()? {
                return Ok(());
            }
            let target = format!("gui/{}", current_uid()?);
            let stopped = Command::new("launchctl")
                .args(["bootout", &target])
                .arg(&file)
                .output()?;
            if !stopped.status.success() {
                let service = format!("{target}/app.hackclub.hackai.{project_hash}");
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
            let service = format!("hackai-{project_hash}.service");
            let file = systemd_directory()?.join(&service);
            if !file.try_exists()? {
                return Ok(());
            }
            systemctl_user(&["disable", "--now", &service])?;
            fs::remove_file(file)?;
            systemctl_user(&["daemon-reload"])?;
        }
        "windows" => run_windows_task(&project_hash, WINDOWS_REMOVE_TASK, None)?,
        _ => {}
    }
    Ok(())
}

fn install_launch_agent(repo: &Path, executable: &Path, project_hash: &str) -> io::Result<()> {
    let label = format!("app.hackclub.hackai.{project_hash}");
    let plist = launch_agent_path(project_hash)?;
    if let Some(directory) = plist.parent() {
        fs::create_dir_all(directory)?;
    }
    let logs = state::state_dir(repo);
    fs::create_dir_all(&logs)?;
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>{label}</string><key>ProgramArguments</key><array><string>{}</string><string>sync</string><string>{}</string><string>--background</string></array><key>RunAtLoad</key><true/><key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict><key>StandardOutPath</key><string>{}</string><key>StandardErrorPath</key><string>{}</string></dict></plist>\n",
        xml_escape(&executable.to_string_lossy()),
        xml_escape(&repo.to_string_lossy()),
        xml_escape(&logs.join("background-sync.log").to_string_lossy()),
        xml_escape(&logs.join("background-sync-error.log").to_string_lossy()),
    );
    fs::write(&plist, xml)?;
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

fn systemd_unit(repo: &Path, executable: &Path) -> io::Result<String> {
    let executable = systemd_argument(executable)?;
    let project = systemd_argument(repo)?;
    Ok(format!(
        "[Unit]\nDescription=HackAI background sync\n\n[Service]\nExecStart=:{executable} sync {project} --background\nRestart=on-failure\nRestartSec=30s\n\n[Install]\nWantedBy=default.target\n"
    ))
}

fn install_systemd_user_service(
    repo: &Path,
    executable: &Path,
    project_hash: &str,
) -> io::Result<()> {
    let directory = systemd_directory()?;
    let service = format!("hackai-{project_hash}.service");
    let unit = systemd_unit(repo, executable)?;
    fs::create_dir_all(&directory)?;
    fs::write(directory.join(&service), unit)?;
    systemctl_user(&["daemon-reload"])?;
    systemctl_user(&["enable", &service])?;
    systemctl_user(&["restart", &service])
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
$name = $env:HACKAI_TASK_NAME + '-' + $sid
$existing = Get-ScheduledTask -TaskName $name -TaskPath '\' -ErrorAction SilentlyContinue
if ($existing) {
  if ($existing.State -eq 'Running') { Stop-ScheduledTask -InputObject $existing }
  Unregister-ScheduledTask -InputObject $existing -Confirm:$false
}
"#;

fn windows_worker_arguments(repo: &Path) -> io::Result<String> {
    let path = repo
        .to_str()
        .filter(|path| !path.contains('"') && !path.chars().any(char::is_control))
        .ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "invalid Windows project path")
        })?;
    let trailing = path.len() - path.trim_end_matches('\\').len();
    Ok(format!(
        "sync \"{path}{}\" --background",
        "\\".repeat(trailing)
    ))
}

fn install_windows_task(repo: &Path, executable: &Path, project_hash: &str) -> io::Result<()> {
    let arguments = windows_worker_arguments(repo)?;
    run_windows_task(
        project_hash,
        WINDOWS_INSTALL_TASK,
        Some((executable, &arguments)),
    )
}

fn run_windows_task(
    project_hash: &str,
    script: &str,
    action: Option<(&Path, &str)>,
) -> io::Result<()> {
    let mut command = Command::new("powershell.exe");
    command
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .env("HACKAI_TASK_NAME", format!("HackAI-{project_hash}"));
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
    fn windows_worker_preserves_spaces_and_trailing_separator() -> io::Result<()> {
        assert_eq!(
            windows_worker_arguments(Path::new(r"C:\Workspace with spaces\"))?,
            r#"sync "C:\Workspace with spaces\\" --background"#
        );
        assert!(windows_worker_arguments(Path::new("invalid\"path")).is_err());
        Ok(())
    }

    #[test]
    fn systemd_worker_keeps_paths_literal() -> io::Result<()> {
        let unit = systemd_unit(
            Path::new("/tmp/Project %n $HOME"),
            Path::new("/opt/HackAI bin/hackai"),
        )?;
        assert!(unit.contains(
            "ExecStart=:\"/opt/HackAI bin/hackai\" sync \"/tmp/Project %%n $HOME\" --background"
        ));
        assert!(systemd_argument(Path::new("/tmp/one\ntwo")).is_err());
        assert!(unit.contains("Restart=on-failure"));
        Ok(())
    }
}
