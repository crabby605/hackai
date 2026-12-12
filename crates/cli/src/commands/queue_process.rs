//! Shared queue processing logic.

use crate::{api, state};
use std::{io, path::Path};

// Bound lock ownership when the queue contains many offline snapshots. The
// remaining snapshots stay in place for the next manual or background pass.
const MAX_QUEUE_ITEMS_PER_SYNC: usize = 10;

fn queue_item_belongs_to_root(item_root: &str, active_root: &Path) -> bool {
    Path::new(item_root)
        .canonicalize()
        .is_ok_and(|path| path == active_root)
}

fn backoff_seconds(attempts: u32) -> u64 {
    let shift = attempts.saturating_sub(1).min(6);
    60_u64.saturating_mul(1_u64 << shift).min(3_600)
}

pub fn process_queue(root: &Path, api_token: &str, server_url: &str) -> io::Result<()> {
    let active_root = root.canonicalize()?;
    let destination = state::queue_destination(server_url, api_token);
    let bound = state::bind_unbound_queue(root, &destination)?;
    if bound > 0 {
        println!("Bound {bound} offline snapshot(s) to the signed-in account for upload.");
    }
    let queue = state::read_queue(root)?;
    if queue.is_empty() {
        println!("Queue is empty.");
        return Ok(());
    }
    let mut results = std::collections::HashMap::new();
    let mut skipped_scope = 0;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs();
    let mut attempted = 0;
    for item in queue {
        if item.destination.as_deref() != Some(destination.as_str()) {
            continue;
        }
        if now < item.next_attempt_at {
            continue;
        }
        if !queue_item_belongs_to_root(&item.repo_root, &active_root) {
            skipped_scope += 1;
            continue;
        }
        let item_root = active_root.as_path();
        if !state::server_upload_consented(item_root) {
            continue;
        }
        if attempted >= MAX_QUEUE_ITEMS_PER_SYNC {
            continue;
        }
        attempted += 1;
        // The batch ID identifies this exact snapshot, even if local work
        // changed after a response was lost. New work gets a new batch.
        let uploaded = match api::sync_to_server(server_url, api_token, item.payload.clone()) {
            Ok(body) => {
                println!(
                    "Synced {} · {} episode(s)",
                    body.get("project_id")
                        .and_then(|v| v.as_i64())
                        .map_or_else(|| "-".to_owned(), |id| id.to_string()),
                    body.get("episodes_synced")
                        .and_then(|v| v.as_i64())
                        .unwrap_or(0),
                );
                state::audit(item_root, "sync")?;
                if body
                    .get("episodes_deferred")
                    .and_then(|value| value.as_u64())
                    .unwrap_or(0)
                    > 0
                {
                    eprintln!("Oversized sessions in this snapshot remain in the local queue.");
                    false
                } else {
                    true
                }
            }
            Err(error) => {
                eprintln!(
                    "Sync failed for {}: {error}",
                    state::safe_terminal(&item.project_name)
                );
                false
            }
        };
        let result = if uploaded {
            state::QueueResult::Uploaded
        } else {
            let attempts = item.attempts.saturating_add(1);
            state::QueueResult::Retry {
                attempts,
                next_attempt_at: now.saturating_add(backoff_seconds(attempts)),
            }
        };
        results.insert(item.id, result);
    }
    let remaining = state::apply_queue_results(root, &results)?;
    if skipped_scope > 0 {
        eprintln!(
            "Held {skipped_scope} queued snapshot(s) whose saved project path does not match this folder."
        );
    }
    let held = remaining
        .iter()
        .filter(|item| item.destination.as_deref() != Some(destination.as_str()))
        .count();
    if held > 0 {
        println!(
            "{held} queued snapshot(s) held because they belong to a different server or key than the active configuration."
        );
    }
    if remaining.len() > held {
        println!(
            "{} item(s) remain in queue (will retry on next sync).",
            remaining.len() - held
        );
    }
    if attempted == MAX_QUEUE_ITEMS_PER_SYNC && !remaining.is_empty() {
        println!("Processed one queue batch; run sync again to continue draining older snapshots.");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{backoff_seconds, queue_item_belongs_to_root};
    use std::fs;

    #[test]
    fn retries_back_off_and_cap_without_discarding_work() {
        assert_eq!(backoff_seconds(1), 60);
        assert_eq!(backoff_seconds(2), 120);
        assert_eq!(backoff_seconds(7), 3_600);
        assert_eq!(backoff_seconds(100), 3_600);
    }

    #[test]
    fn queued_project_path_must_match_the_active_project() -> std::io::Result<()> {
        let base =
            std::env::temp_dir().join(format!("hackai-queue-scope-{}", uuid::Uuid::new_v4()));
        let active = base.join("active");
        let other = base.join("other");
        fs::create_dir_all(&active)?;
        fs::create_dir_all(&other)?;
        let active = active.canonicalize()?;
        assert!(queue_item_belongs_to_root(
            &active.display().to_string(),
            &active
        ));
        assert!(!queue_item_belongs_to_root(
            &other.display().to_string(),
            &active
        ));
        assert!(!queue_item_belongs_to_root(
            "/missing/hackai/project",
            &active
        ));
        fs::remove_dir_all(base)?;
        Ok(())
    }
}
