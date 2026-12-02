use crate::commands::queue_process::process_queue;
use crate::{api, state};
use std::{io, path::Path};

pub fn cmd_queue_list(repo: &Path) -> io::Result<()> {
    let r = state::root(repo)?;
    let queue = state::read_queue(&r)?;
    if queue.is_empty() {
        println!("Queue is empty.");
    } else {
        println!("Pending sync operations:");
        for (i, item) in queue.iter().enumerate() {
            println!(
                "  {}. {} (attempts: {})",
                i + 1,
                item.project_name,
                item.attempts
            );
        }
    }
    Ok(())
}

pub fn cmd_queue_clear(repo: &Path) -> io::Result<()> {
    let r = state::root(repo)?;
    state::clear_queue(&r)?;
    println!("Queue cleared.");
    Ok(())
}

pub fn cmd_queue_process(repo: &Path) -> io::Result<()> {
    let r = state::root(repo)?;
    let _sync_lock = state::acquire_sync_lock(&r)?;
    let (server_url, token) = api::resolve_credentials(&r)?;
    process_queue(&r, &token, &server_url)
}
