//! Shared queue processing logic.

use crate::{api, state};
use std::{io, path::Path};

// Bound lock ownership when the queue contains many offline snapshots. The
// remaining snapshots stay in place for the next manual or background pass.
const MAX_QUEUE_ITEMS_PER_SYNC: usize = 10;

fn backoff_seconds(attempts: u32) -> u64 {
    let shift = attempts.saturating_sub(1).min(6);
    60_u64.saturating_mul(1_u64 << shift).min(3_600)
}

pub fn process_queue(root: &Path, api_token: &str, server_url: &str) -> io::Result<()> {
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
        let repo_path = Path::new(&item.repo_root);
        if !state::server_upload_consented(repo_path) {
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
                state::audit(repo_path, "sync")?;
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
                eprintln!("Sync failed for {}: {error}", item.project_name);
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
    use super::backoff_seconds;

    #[test]
    fn retries_back_off_and_cap_without_discarding_work() {
        assert_eq!(backoff_seconds(1), 60);
        assert_eq!(backoff_seconds(2), 120);
        assert_eq!(backoff_seconds(7), 3_600);
        assert_eq!(backoff_seconds(100), 3_600);
    }
}
