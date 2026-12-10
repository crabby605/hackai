use crate::{api, clear_stored_token, state, tokio_rt};
use std::io::{IsTerminal, Write};
use std::{io, path::Path, thread, time::Duration};

pub fn cmd_login(token: Option<String>, api_key: Option<String>, _device: bool) -> io::Result<()> {
    cmd_login_for(Path::new("."), token, api_key, _device)
}

pub fn cmd_login_for(
    repo: &Path,
    token: Option<String>,
    api_key: Option<String>,
    device: bool,
) -> io::Result<()> {
    let r = state::root(repo)?;
    let server_url = api::resolve_server_url(&api::read_local_config(&r)?)?;
    let rt = tokio_rt()?;

    if let Some(token) = api_key
        .or(token)
        .or_else(|| std::env::var("HACKAI_API_KEY").ok())
    {
        let token = token.trim();
        if token.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "api token must not be empty",
            ));
        }
        rt.block_on(api::api_get_me(&server_url, token))?;
        api::write_local_api_key(&r, token, &server_url)?;
        state::mark_server_upload_authorized(&r)?;
        println!("API token stored in .hackai.cfg. Run `hackai sync` to sync.");
        return Ok(());
    }

    println!("Connecting to {server_url}…");
    let pair = rt.block_on(api::api_cli_pair(&server_url))?;

    let device_code = pair
        .get("device_code")
        .and_then(|v| v.as_str())
        .ok_or_else(|| io::Error::other("pairing response missing device_code"))?;
    let user_code = pair
        .get("user_code")
        .and_then(|v| v.as_str())
        .ok_or_else(|| io::Error::other("pairing response missing user_code"))?;
    let verification_uri = pair
        .get("verification_uri")
        .and_then(|v| v.as_str())
        .ok_or_else(|| io::Error::other("pairing response missing verification_uri"))?;
    let expires_in = pair
        .get("expires_in")
        .and_then(|v| v.as_u64())
        .unwrap_or(600);

    println!("\nPlease authorize the CLI in your browser:");
    println!("  Code: {}", user_code);
    println!("  URL:  {}", verification_uri);
    println!("  Expires in: {} seconds", expires_in);

    let start = std::time::Instant::now();
    if !device && io::stdin().is_terminal() && io::stderr().is_terminal() {
        eprint!(
            "Press Enter to open your browser, or type anything and press Enter to continue manually: "
        );
        io::stderr().flush()?;
        let mut input = String::new();
        if io::stdin().read_line(&mut input)? != 0
            && input.trim_end_matches(['\r', '\n']).is_empty()
            && start.elapsed() < Duration::from_secs(expires_in)
        {
            open_pairing_page(verification_uri);
        }
    }
    let timeout = Duration::from_secs(expires_in);
    let mut poll_error = None;
    println!("Waiting for authorization...");
    while let Some(remaining) = timeout.checked_sub(start.elapsed()) {
        let status = match rt.block_on(async {
            tokio::time::timeout(
                remaining,
                api::api_cli_pair_status(&server_url, device_code),
            )
            .await
        }) {
            Ok(Ok(status)) => {
                poll_error = None;
                status
            }
            Ok(Err(error)) if error.kind() == io::ErrorKind::Other => {
                if poll_error.is_none() {
                    eprintln!("Could not check authorization. Retrying: {error}");
                }
                poll_error = Some(error);
                thread::sleep(Duration::from_secs(2).min(timeout.saturating_sub(start.elapsed())));
                continue;
            }
            Ok(Err(error)) => return Err(error),
            Err(_) => break,
        };
        let status_str = status
            .get("status")
            .and_then(|v| v.as_str())
            .ok_or_else(|| io::Error::other("pairing response missing status"))?;
        match status_str {
            "approved" => {
                let token = status
                    .get("token")
                    .and_then(|v| v.as_str())
                    .ok_or_else(|| io::Error::other("pairing response missing token"))?;
                api::write_local_api_key(&r, token, &server_url)?;
                if status.get("ack_required").and_then(|value| value.as_bool()) == Some(true)
                    && let Err(error) =
                        rt.block_on(api::acknowledge_pairing(&server_url, device_code, token))
                {
                    eprintln!("Key saved. Server could not confirm pairing cleanup: {error}");
                }
                state::mark_server_upload_authorized(&r)?;
                println!("\n✓ Authorized! API token stored in .hackai.cfg.");
                println!("Run `hackai sync` to sync your data.");
                return Ok(());
            }
            "pending" => {
                thread::sleep(Duration::from_secs(2).min(timeout.saturating_sub(start.elapsed())))
            }
            _ => {
                return Err(io::Error::other(format!(
                    "authorization failed: {}",
                    status_str
                )));
            }
        }
    }
    Err(io::Error::new(
        io::ErrorKind::TimedOut,
        poll_error.map_or_else(
            || "authorization timed out; run `hackai login` to try again".to_owned(),
            |error| format!("authorization timed out after a polling error: {error}"),
        ),
    ))
}

fn open_pairing_page(url: &str) {
    let Ok(url) = reqwest::Url::parse(url) else {
        return;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return;
    }
    let mut command = if cfg!(target_os = "macos") {
        std::process::Command::new("open")
    } else if cfg!(target_os = "windows") {
        let mut command = std::process::Command::new("rundll32.exe");
        command.arg("url.dll,FileProtocolHandler");
        command
    } else {
        std::process::Command::new("xdg-open")
    };
    if let Ok(mut child) = command.arg(url.as_str()).spawn() {
        thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

pub fn cmd_logout() -> io::Result<()> {
    let r = state::root(Path::new("."))?;
    clear_stored_token(&r)?;
    state::clear_server_upload_authorization(&r)?;
    println!("Logged out. Local API token removed from .hackai.cfg.");
    Ok(())
}

pub fn cmd_whoami() -> io::Result<()> {
    let r = state::root(Path::new("."))?;
    let (server_url, token) = api::resolve_credentials(&r)?;

    let rt = tokio_rt()?;
    let user = rt.block_on(api::api_get_me(&server_url, &token))?;

    println!("Authenticated as:");
    println!(
        "  Username: {}",
        user.get("username").and_then(|v| v.as_str()).unwrap_or("-")
    );
    println!(
        "  Display name: {}",
        user.get("display_name")
            .and_then(|v| v.as_str())
            .unwrap_or("-")
    );
    println!(
        "  Profile public: {}",
        user.get("profile_public")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    );
    println!(
        "  Leaderboard opt-out: {}",
        user.get("leaderboard_opt_out")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    );
    println!(
        "  Admin: {}",
        user.get("is_admin")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    );
    println!(
        "  Country: {}",
        user.get("country_code")
            .and_then(|v| v.as_str())
            .unwrap_or("-")
    );

    Ok(())
}
