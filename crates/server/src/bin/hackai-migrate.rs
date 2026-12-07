#![forbid(unsafe_code)]

// Keep Cargo's dependency graph aware of the newest embedded SQLx migration.
const _: &str = include_str!("../../migrations/0052_human_only_credit.sql");
const _: &str = include_str!("../../migrations/0053_credit_cannot_exceed_human_time.sql");
const _: &str = include_str!("../../migrations/0054_pre_initialization_review.sql");

use sqlx::postgres::PgPoolOptions;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let _ = dotenvy::dotenv();
    let database_url = std::env::var("DATABASE_URL")?;
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&database_url)
        .await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    Ok(())
}
