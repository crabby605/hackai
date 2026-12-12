use crate::state;
use rusqlite::{Connection, OptionalExtension};
use std::{io, path::Path};

pub const ATTACH_MARGIN_MS: i64 = 300_000;

#[derive(Clone, Copy, clap::ValueEnum)]
pub enum ActivityKind {
    Writing,
    Reading,
    Waiting,
}

impl ActivityKind {
    fn name(self) -> &'static str {
        match self {
            Self::Writing => "writing",
            Self::Reading => "reading",
            Self::Waiting => "waiting",
        }
    }
}

fn path(root: &Path) -> std::path::PathBuf {
    state::state_dir(root).join("activity.sqlite")
}

fn open(root: &Path) -> io::Result<Connection> {
    let db = state::open_state_database(root, "activity.sqlite", true)?
        .ok_or_else(|| io::Error::other("activity database could not be created"))?;
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS activity (
            id INTEGER PRIMARY KEY,
            kind TEXT NOT NULL,
            started_ms INTEGER NOT NULL,
            ended_ms INTEGER
        );
        CREATE UNIQUE INDEX IF NOT EXISTS one_active_timer
        ON activity ((1)) WHERE ended_ms IS NULL;",
    )
    .map_err(io::Error::other)?;
    Ok(db)
}

pub fn start(root: &Path, kind: ActivityKind) -> io::Result<()> {
    if !state::state_dir(root).join("tracked").is_file() || state::tracking_paused(root)? {
        return Err(io::Error::other(
            "start a timer in an actively tracked project",
        ));
    }
    let db = open(root)?;
    let changed = db
        .execute(
            "INSERT OR IGNORE INTO activity (kind, started_ms) VALUES (?1, ?2)",
            rusqlite::params![kind.name(), state::clock_millis()?],
        )
        .map_err(io::Error::other)?;
    if changed == 0 {
        return Err(io::Error::other(
            "a timer is running; run hackai activity stop first",
        ));
    }
    println!("{} timer started.", kind.name());
    Ok(())
}

pub fn stop(root: &Path) -> io::Result<()> {
    if !path(root).is_file() {
        return Err(io::Error::other("no activity timer is running"));
    }
    let db = open(root)?;
    let stopped: Option<(String, i64)> = db
        .query_row(
            "UPDATE activity SET ended_ms = max(started_ms, ?1) WHERE ended_ms IS NULL
         RETURNING kind, ended_ms - started_ms",
            [state::clock_millis()?],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
        .map_err(io::Error::other)?;
    let (kind, elapsed) =
        stopped.ok_or_else(|| io::Error::other("no activity timer is running"))?;
    println!("{kind} timer stopped after {}s.", elapsed / 1_000);
    crate::processor::process_and_write(root)?;
    Ok(())
}

pub fn status(root: &Path) -> io::Result<()> {
    if path(root).is_file() {
        let db = open(root)?;
        let active: Option<(String, i64)> = db
            .query_row(
                "SELECT kind, started_ms FROM activity WHERE ended_ms IS NULL",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(io::Error::other)?;
        if let Some((kind, start)) = active {
            println!(
                "{kind} timer running for {}s.",
                (state::clock_millis()?.saturating_sub(start)).max(0) / 1_000
            );
            return Ok(());
        }
    }
    println!("No activity timer is running.");
    Ok(())
}

pub fn completed(root: &Path) -> io::Result<Vec<(String, i64, i64)>> {
    let Some(db) = state::open_state_database(root, "activity.sqlite", false)? else {
        return Ok(Vec::new());
    };
    let mut statement = db.prepare(
        "SELECT kind, started_ms, ended_ms FROM activity WHERE ended_ms IS NOT NULL ORDER BY started_ms",
    ).map_err(io::Error::other)?;
    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .map_err(io::Error::other)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(io::Error::other)
}
