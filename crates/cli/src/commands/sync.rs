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
    device_worker: bool,
) -> io::Result<()> {
    if device_worker {
        loop {
            let projects = state::background_projects()?;
            for project in projects {
                if !state::is_tracked(&project) || !state::server_upload_consented(&project) {
                    let _ = state::unregister_background_project(&project);
                    continue;
                }
                if let Err(error) = sync_once(&project, false)
                    && error.kind() != io::ErrorKind::WouldBlock
                {
                    eprintln!("Background sync failed for {}: {error}", project.display());
                }
            }
            std::thread::sleep(Duration::from_secs(BACKGROUND_INTERVAL_SECONDS));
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
    state::register_background_project(repo)?;
    let executable = env::current_exe()?;
    match env::consts::OS {
        "macos" => install_launch_agent(&executable)?,
        "linux" => install_systemd_user_service(&executable)?,
        "windows" => install_windows_task(&executable)?,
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
            let file = systemd_directory()?.join(&service);
            if !file.try_exists()? {
                return Ok(());
            }
            systemctl_user(&["disable", "--now", &service])?;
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
        fs::create_dir_all(directory)?;
    }
    remove_legacy_launch_agents(&plist)?;
    let logs = dirs::data_local_dir()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "user data directory not found"))?
        .join("hackai");
    fs::create_dir_all(&logs)?;
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>{label}</string><key>ProgramArguments</key><array><string>{}</string><string>sync</string><string>--device-worker</string></array><key>RunAtLoad</key><true/><key>KeepAlive</key><dict><key>SuccessfulExit</key><false/></dict><key>StandardOutPath</key><string>{}</string><key>StandardErrorPath</key><string>{}</string></dict></plist>\n",
        xml_escape(&executable.to_string_lossy()),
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
        if file == current || !name.starts_with("app.hackclub.hackai.") || !name.ends_with(".plist")
        {
            continue;
        }
        if let Ok(xml) = fs::read_to_string(&file)
            && let Some(project) = plist_project_path(&xml)
        {
            let project = Path::new(&project);
            if state::is_tracked(project) && state::server_upload_consented(project) {
                state::register_background_project(project)?;
            }
        }
        let _ = Command::new("launchctl")
            .args(["bootout", &target])
            .arg(&file)
            .status();
        fs::remove_file(file)?;
    }
    Ok(())
}

fn plist_project_path(xml: &str) -> Option<String> {
    let args = xml.split("<key>ProgramArguments</key><array>").nth(1)?;
    let mut values = args.split("</array>").next()?.split("<string>").skip(1);
    let _executable = values.next()?;
    let command = values.next()?.split("</string>").next()?;
    if command != "sync" {
        return None;
    }
    let path = values.next()?.split("</string>").next()?;
    Some(
        path.replace("&amp;", "&")
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'"),
    )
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
    Ok(format!(
        "[Unit]\nDescription=HackAI background sync\n\n[Service]\nExecStart=:{executable} sync --device-worker\nRestart=on-failure\nRestartSec=30s\n\n[Install]\nWantedBy=default.target\n"
    ))
}

fn install_systemd_user_service(executable: &Path) -> io::Result<()> {
    let directory = systemd_directory()?;
    let service = "hackai-background.service";
    let unit = systemd_unit(executable)?;
    fs::create_dir_all(&directory)?;
    remove_legacy_systemd_services(&directory, service)?;
    fs::write(directory.join(&service), unit)?;
    systemctl_user(&["daemon-reload"])?;
    systemctl_user(&["enable", &service])?;
    systemctl_user(&["restart", &service])
}

fn remove_legacy_systemd_services(directory: &Path, current: &str) -> io::Result<()> {
    let entries = fs::read_dir(directory)?;
    for entry in entries {
        let file = entry?.path();
        let Some(name) = file.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name == current || !name.starts_with("hackai-") || !name.ends_with(".service") {
            continue;
        }
        if let Ok(contents) = fs::read_to_string(&file)
            && let Some(project) = systemd_project_path(&contents)
        {
            let project = Path::new(&project);
            if state::is_tracked(project) && state::server_upload_consented(project) {
                state::register_background_project(project)?;
            }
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
    let args = command.split_once(" sync ")?.1;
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
$legacy = Get-ScheduledTask -TaskPath '\' -ErrorAction SilentlyContinue | Where-Object { $_.TaskName -like 'HackAI-*' -and $_.TaskName -ne $name }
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
foreach ($task in (Get-ScheduledTask -TaskPath '\' -ErrorAction SilentlyContinue | Where-Object { $_.TaskName -like 'HackAI-*' })) {
  if ($task.State -eq 'Running') { Stop-ScheduledTask -InputObject $task }
  Unregister-ScheduledTask -InputObject $task -Confirm:$false
}
"#;

fn install_windows_task(executable: &Path) -> io::Result<()> {
    migrate_windows_projects()?;
    run_windows_task(
        WINDOWS_INSTALL_TASK,
        Some((executable, "sync --device-worker")),
    )
}

fn migrate_windows_projects() -> io::Result<()> {
    let script = r#"
$sid = [System.Security.Principal.WindowsIdentity]::GetCurrent().User.Value
$current = 'HackAI-Background-' + $sid
$paths = @()
foreach ($task in (Get-ScheduledTask -TaskPath '\' -ErrorAction SilentlyContinue | Where-Object { $_.TaskName -like 'HackAI-*' -and $_.TaskName -ne $current })) {
  foreach ($action in $task.Actions) {
    if ($action.Arguments -match 'sync\s+"([^"]+)"\s+--background') { $paths += $Matches[1] }
    elseif ($action.Arguments -match 'sync\s+(\S+)\s+--background') { $paths += $Matches[1] }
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
