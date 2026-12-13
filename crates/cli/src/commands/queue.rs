use crate::commands::queue_process::process_queue;
use crate::{api, state};
use std::{io, path::Path};

pub fn cmd_queue_list(repo: &Path) -> io::Result<()> {
    let r = state::root(repo)?;
    let queue = match state::read_queue(&r) {
        Ok(queue) => queue,
        Err(error)
            if error.kind() == io::ErrorKind::InvalidData
                && error.to_string().contains("exceeds the size limit") =>
        {
            eprintln!("The older queue file exceeds its safe read limit and remains untouched.");
            Vec::new()
        }
        Err(error) => return Err(error),
    };
    let mut queue = queue;
    queue.extend(state::read_overflow_queue(&r)?);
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

pub fn cmd_queue_compact(repo: &Path, dry_run: bool) -> io::Result<()> {
    let r = state::root(repo)?;
    let report = state::compact_queue(&r, dry_run)?;
    println!(
        "Queue snapshots: {} -> {}; {:.2} MiB -> {:.2} MiB",
        report.items_before,
        report.items_after,
        report.bytes_before as f64 / 1_048_576.0,
        report.bytes_after as f64 / 1_048_576.0
    );
    if dry_run {
        println!("Dry run: no files were changed.");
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
