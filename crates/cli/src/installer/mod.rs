//! Installation and integration setup for various coding harnesses.

use crate::state;
use std::{io, path::Path};

pub fn run_checkpoint_nudge(repo: &Path) -> io::Result<()> {
    if let Some(message) = checkpoint_message(repo)? {
        println!("{message}");
    }
    Ok(())
}

pub fn checkpoint_message(repo: &Path) -> io::Result<Option<&'static str>> {
    let r = state::root(repo)?;
    if !state::feedback_enabled(&r) {
        return Ok(None);
    }
    let config = state::tracker_config(&r)?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs();
    let mut checkpoint = state::read_checkpoint_state(&r)?;
    checkpoint.turns_since_nudge = checkpoint.turns_since_nudge.saturating_add(1);
    let turn_floor_reached = checkpoint.turns_since_nudge >= config.checkpoint_turn_interval;
    let cooldown_elapsed = checkpoint.last_nudge_unix == 0
        || now.saturating_sub(checkpoint.last_nudge_unix) >= 20 * 60;
    let due = turn_floor_reached && cooldown_elapsed;
    if due {
        checkpoint.turns_since_nudge = 0;
        checkpoint.last_nudge_unix = now;
    }
    state::write_checkpoint_state(&r, &checkpoint)?;
    state::audit(&r, "checkpoint_nudge")?;
    Ok(due.then_some("Checkpoint due: in 50 words or fewer, give constructive feedback on the user's collaboration in this task. Then call the HackAI MCP `annotate` tool with the feedback field. Include annotation fields in that same call only if you have valid evidence for the work window. Do not include prompt excerpts, secrets, code, paths, or award time."))
}

pub fn set_checkpoint_interval(repo: &Path, value: u16) -> io::Result<()> {
    if !(5..=100).contains(&value) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "checkpoint turn interval must be between 5 and 100",
        ));
    }
    let r = state::root(repo)?;
    state::write_config(
        &r,
        &state::TrackerConfig {
            checkpoint_turn_interval: value,
        },
    )?;
    state::audit(&r, "config_checkpoint_turn_interval")?;
    println!("Checkpoint turn interval set to {value}.");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::checkpoint_message;
    use crate::state::{self, CheckpointState, TrackerConfig};
    use std::{fs, io, time::SystemTime};

    #[test]
    fn checkpoints_share_five_turn_floor_and_twenty_minute_cooldown() -> io::Result<()> {
        let root =
            std::env::temp_dir().join(format!("hackai-checkpoints-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(root.join(".git"))?;
        state::write_config(&root, &TrackerConfig::default())?;

        for _ in 0..4 {
            assert!(checkpoint_message(&root)?.is_none());
        }
        assert!(checkpoint_message(&root)?.is_some());
        for _ in 0..5 {
            assert!(checkpoint_message(&root)?.is_none());
        }
        assert_eq!(state::read_checkpoint_state(&root)?.turns_since_nudge, 5);

        let elapsed = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_secs()
            .saturating_sub(20 * 60);
        state::write_checkpoint_state(
            &root,
            &CheckpointState {
                turns_since_nudge: 5,
                last_nudge_unix: elapsed,
            },
        )?;
        assert!(checkpoint_message(&root)?.is_some());
        assert_eq!(state::read_checkpoint_state(&root)?.turns_since_nudge, 0);

        fs::remove_dir_all(root)?;
        Ok(())
    }
}
