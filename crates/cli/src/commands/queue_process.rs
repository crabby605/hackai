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

fn partition_queue_results(
    results: std::collections::HashMap<String, state::QueueResult>,
    overflow_ids: &std::collections::HashSet<String>,
) -> (
    std::collections::HashMap<String, state::QueueResult>,
    std::collections::HashMap<String, state::QueueResult>,
) {
    results
        .into_iter()
        .partition(|(id, _)| !overflow_ids.contains(id))
}

pub fn process_queue(root: &Path, api_token: &str, server_url: &str) -> io::Result<()> {
    let active_root = root.canonicalize()?;
    let destination = state::queue_destination(server_url, api_token);
    let (mut queue, overflow_only) = match state::read_queue(root) {
        Ok(_) => {
            let bound = state::bind_unbound_queue(root, &destination)?;
            if bound > 0 {
                println!("Bound {bound} offline snapshot(s) to the signed-in account for upload.");
            }
            (state::read_queue(root)?, false)
        }
        Err(error)
            if error.kind() == io::ErrorKind::InvalidData
                && error.to_string().contains("exceeds the size limit") =>
        {
            eprintln!(
                "The older queue file exceeds its safe read limit and remains untouched; processing separately saved retries."
            );
            (state::read_overflow_queue(root)?, true)
        }
        Err(error) => return Err(error),
    };
    let mut overflow_ids = std::collections::HashSet::new();
    if !overflow_only {
        let overflow_queue = state::read_overflow_queue(root)?;
        overflow_ids.extend(overflow_queue.iter().map(|item| item.id.clone()));
        queue.extend(overflow_queue);
    } else {
        overflow_ids.extend(queue.iter().map(|item| item.id.clone()));
    }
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
    let (primary_results, overflow_results) = partition_queue_results(results, &overflow_ids);
    let mut remaining = if overflow_only {
        Vec::new()
    } else {
        state::apply_queue_results(root, &primary_results)?
    };
    remaining.extend(state::apply_overflow_queue_results(
        root,
        &overflow_results,
    )?);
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
    use super::{backoff_seconds, partition_queue_results, queue_item_belongs_to_root};
    use crate::state::QueueResult;
    use std::collections::{HashMap, HashSet};
    use std::fs;

    #[test]
    fn primary_queue_successes_are_applied_to_the_primary_queue() {
        let results = HashMap::from([
            ("primary".to_owned(), QueueResult::Uploaded),
            ("overflow".to_owned(), QueueResult::Uploaded),
        ]);
        let overflow_ids = HashSet::from(["overflow".to_owned()]);

        let (primary, overflow) = partition_queue_results(results, &overflow_ids);

        assert!(matches!(
            primary.get("primary"),
            Some(QueueResult::Uploaded)
        ));
        assert!(matches!(
            overflow.get("overflow"),
            Some(QueueResult::Uploaded)
        ));
    }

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
