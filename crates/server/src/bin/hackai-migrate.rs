#![forbid(unsafe_code)]

// Keep Cargo's dependency graph aware of the newest embedded SQLx migration.
const _: &str = include_str!("../../migrations/0052_human_only_credit.sql");
const _: &str = include_str!("../../migrations/0053_credit_cannot_exceed_human_time.sql");
const _: &str = include_str!("../../migrations/0054_pre_initialization_review.sql");
const _: &str = include_str!("../../migrations/0070_project_sync_names.sql");
const _: &str = include_str!("../../migrations/0071_server_credit.sql");
const _: &str = include_str!("../../migrations/0072_hackatime_credit.sql");
const _: &str = include_str!("../../migrations/0073_timeline_fingerprint.sql");
const _: &str = include_str!("../../migrations/0074_session_overlap.sql");

use sqlx::postgres::PgPoolOptions;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = dotenvy::dotenv();
    let database_url = std::env::var("DATABASE_URL")?;
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&database_url)
        .await?;
    let migrator = sqlx::migrate!("./migrations");
    let mut args = std::env::args().skip(1);
    match (args.next().as_deref(), args.next(), args.next()) {
        (None, ..) => migrator.run(&pool).await?,
        (Some("--undo-to"), Some(target), None) => {
            let target: i64 = target.parse()?;
            // sqlx silently skips migrations that have no `.down.sql`, so check
            // first that every one of them can be undone.
            let applied: Vec<i64> =
                sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE version > $1")
                    .bind(target)
                    .fetch_all(&pool)
                    .await?;
            for version in applied {
                if !migrator
                    .iter()
                    .any(|m| m.version == version && m.migration_type.is_down_migration())
                {
                    return Err(format!("migration {version} cannot be undone").into());
                }
            }
            migrator.undo(&pool, target).await?;
        }
        _ => return Err("usage: hackai-migrate [--undo-to <version>]".into()),
    }
    Ok(())
}
