//! Counts coding time from Hackatime toward a project's hours.
//!
//! Hackatime looks people up by Slack ID, which HackAI already has from Hack
//! Club sign-in, so there is nothing to connect. Time is never counted twice:
//! `recalculate` removes every moment covered by a HackAI session or by another
//! Hackatime project, and runs again whenever either side changes.

use crate::AppState;
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use serde_json::{Value, json};
use std::{collections::HashSet, time::Duration};

const DEFAULT_URL: &str = "https://hackatime.hackclub.com";
/// The same idle gap that splits HackAI sessions.
const BLOCK_GAP_MS: i64 = 30 * 60 * 1_000;
/// Each new block costs one request. The rest wait for the next refresh.
const MAX_NEW_BLOCKS: usize = 100;

/// Start and end in Unix milliseconds.
type Span = (i64, i64);

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new().route(
        "/api/v1/projects/{id}/hackatime",
        axum::routing::get(project_time),
    )
}

/// What Hackatime recorded for a project and how much of it counts.
async fn project_time(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<Value>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let (status, total, credited, pending): (Option<String>, i64, i64, i64) = sqlx::query_as(
        "SELECT p.hackatime_status, \
             (SELECT COALESCE(SUM(EXTRACT(EPOCH FROM upper(s) - lower(s))), 0)::BIGINT \
              FROM hackatime_blocks b, unnest(b.spans) AS s WHERE b.project_id = p.id), \
             COALESCE(SUM(e.credited_seconds), 0)::BIGINT, \
             COALESCE(SUM(e.pre_init_candidate_credit_seconds) \
                 FILTER (WHERE e.pre_init_review_status = 'pending'), 0)::BIGINT \
         FROM projects p JOIN users me ON me.auth_subject = $2 \
         LEFT JOIN productive_episodes e ON e.project_id = p.id AND e.credit_source = 'hackatime' \
         WHERE p.id = $1 AND p.deleted_at IS NULL \
           AND (me.id = p.owner_id OR me.is_admin OR me.is_ultra_admin) \
         GROUP BY p.id",
    )
    .bind(id)
    .bind(&sub)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .ok_or(StatusCode::NOT_FOUND)?;
    refresh_soon(&state.db, id);
    Ok(Json(json!({
        "status": status.as_deref().unwrap_or("checking"),
        "total_seconds": total,
        "credited_seconds": credited,
        "pending_review_seconds": pending,
    })))
}

/// Update a project from Hackatime in the background, at most once an hour.
pub fn refresh_soon(db: &sqlx::PgPool, project_id: i64) {
    let db = db.clone();
    tokio::spawn(async move {
        if let Err(error) = refresh(&db, project_id).await {
            eprintln!("Hackatime refresh failed for project {project_id}: {error}");
        }
    });
}

async fn refresh(db: &sqlx::PgPool, project_id: i64) -> Result<(), sqlx::Error> {
    // Claims the hour, so concurrent callers do not all ask Hackatime. It looks
    // for every name the project has had, because Hackatime names a project
    // after its folder or repository.
    let claimed: Option<(i64, Option<String>, Vec<String>)> = sqlx::query_as(
        "UPDATE projects p SET hackatime_checked_at = now() FROM users o \
         WHERE p.id = $1 AND o.id = p.owner_id AND p.deleted_at IS NULL \
           AND (p.hackatime_checked_at IS NULL OR p.hackatime_checked_at < now() - interval '1 hour') \
         RETURNING o.id, o.slack_id, ARRAY( \
             SELECT p.name UNION SELECT name FROM project_sync_names WHERE project_id = p.id \
             UNION SELECT remote_name FROM repositories \
                   WHERE project_id = p.id AND remote_name IS NOT NULL)",
    )
    .bind(project_id)
    .fetch_optional(db)
    .await?;
    let Some((user_id, slack_id, names)) = claimed else {
        return Ok(());
    };
    let outcome = match slack_id.as_deref().filter(|id| valid_slack_id(id)) {
        Some(slack_id) => update_blocks(db, user_id, project_id, slack_id, &names).await?,
        None => Outcome::Problem("no_slack_id"),
    };
    let (status, unfinished) = match outcome {
        Outcome::Done => ("ok", false),
        Outcome::Unfinished => ("ok", true),
        Outcome::Problem(status) => (status, false),
    };
    sqlx::query(
        "UPDATE projects SET hackatime_status = $2, \
             hackatime_checked_at = CASE WHEN $3 THEN NULL ELSE hackatime_checked_at END \
         WHERE id = $1",
    )
    .bind(project_id)
    .bind(status)
    .bind(unfinished)
    .execute(db)
    .await?;
    Ok(())
}

enum Outcome {
    Done,
    /// More new blocks than one refresh may ask about.
    Unfinished,
    /// The status the project page explains.
    Problem(&'static str),
}

async fn update_blocks(
    db: &sqlx::PgPool,
    user_id: i64,
    project_id: i64,
    slack_id: &str,
    names: &[String],
) -> Result<Outcome, sqlx::Error> {
    // Hackatime splits this list on commas, so such a name cannot be asked for.
    let names: Vec<&str> = names
        .iter()
        .map(String::as_str)
        .filter(|name| !name.is_empty() && !name.contains(','))
        .collect();
    // An empty filter would return the person's whole history.
    if names.is_empty() {
        return Ok(Outcome::Done);
    }
    let filter = names.join(",");
    let trust = match get(slack_id, "trust_factor", &[]).await {
        Ok(body) => body,
        Err(status) => return Ok(Outcome::Problem(status)),
    };
    // Hackatime convicted this account of fraud, so none of its time counts.
    let banned = trust["trust_level"] == "red";
    let blocks = if banned {
        Vec::new()
    } else {
        let spans = match get(
            slack_id,
            "heartbeats/spans",
            &[("filter_by_project", filter.clone())],
        )
        .await
        {
            Ok(body) => parse_spans(&body, now_ms()),
            Err(status) => return Ok(Outcome::Problem(status)),
        };
        let Some(spans) = spans else {
            return Ok(Outcome::Problem("unavailable"));
        };
        into_blocks(spans)
    };

    let known: HashSet<(i64, i64, i64)> = sqlx::query_as(
        "SELECT (EXTRACT(EPOCH FROM started_at) * 1000)::BIGINT, \
                (EXTRACT(EPOCH FROM ended_at) * 1000)::BIGINT, \
                (SELECT (SUM(EXTRACT(EPOCH FROM upper(s) - lower(s))) * 1000)::BIGINT \
                 FROM unnest(spans) AS s) \
         FROM hackatime_blocks WHERE project_id = $1",
    )
    .bind(project_id)
    .fetch_all(db)
    .await?
    .into_iter()
    .collect();
    let mut changed = Vec::new();
    let mut unfinished = false;
    // Newest first, so current work counts before old history.
    for block in blocks.iter().rev() {
        let (start, end) = bounds(block);
        let length: i64 = block.iter().map(|(start, end)| end - start).sum();
        if known.contains(&(start, end, length)) {
            continue;
        }
        if changed.len() == MAX_NEW_BLOCKS {
            unfinished = true;
            break;
        }
        let (start_date, end_date) = date_params(db, (start, end)).await?;
        let query = [
            ("filter_by_project", filter.clone()),
            ("total_seconds", "true".to_owned()),
            ("no_ai_coding", "true".to_owned()),
            ("start_date", start_date),
            ("end_date", end_date),
        ];
        let human = match get(slack_id, "stats", &query).await {
            Ok(body) => body["total_seconds"].as_f64(),
            Err(_) => None,
        };
        let Some(human) = human else {
            // Keep what is done; the next refresh asks for the rest.
            unfinished = true;
            break;
        };
        changed.push((block, human.max(0.0) as i64));
    }

    let mut tx = db.begin().await?;
    lock(&mut tx, user_id).await?;
    sqlx::query(
        "DELETE FROM hackatime_blocks WHERE project_id = $1 \
         AND (EXTRACT(EPOCH FROM started_at) * 1000)::BIGINT <> ALL($2)",
    )
    .bind(project_id)
    .bind(
        blocks
            .iter()
            .map(|block| bounds(block).0)
            .collect::<Vec<_>>(),
    )
    .execute(&mut *tx)
    .await?;
    for (block, human) in changed {
        let (starts, ends): (Vec<i64>, Vec<i64>) = block.iter().copied().unzip();
        sqlx::query(
            "INSERT INTO hackatime_blocks (user_id, project_id, started_at, ended_at, spans, human_seconds) \
             SELECT $1, $2, MIN(s), MAX(e), range_agg(tstzrange(s, e)), $5 \
             FROM (SELECT to_timestamp(s / 1000.0) AS s, to_timestamp(e / 1000.0) AS e \
                   FROM unnest($3::BIGINT[], $4::BIGINT[]) AS t(s, e)) AS spans \
             ON CONFLICT (project_id, started_at) DO UPDATE SET ended_at = EXCLUDED.ended_at, \
                 spans = EXCLUDED.spans, human_seconds = EXCLUDED.human_seconds",
        )
        .bind(user_id)
        .bind(project_id)
        .bind(starts)
        .bind(ends)
        .bind(human)
        .execute(&mut *tx)
        .await?;
    }
    recalculate(&mut tx, user_id).await?;
    tx.commit().await?;
    Ok(if banned {
        Outcome::Problem("banned")
    } else if unfinished {
        Outcome::Unfinished
    } else {
        Outcome::Done
    })
}

/// Serializes changes to one person's credited time until the transaction ends.
/// Take it before writing any of their sessions, or two uploads can deadlock.
pub async fn lock(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user_id: i64,
) -> Result<(), sqlx::Error> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('hackatime:' || $1::TEXT, 0))")
        .bind(user_id)
        .execute(&mut **tx)
        .await?;
    Ok(())
}

/// Turn the stored blocks into sessions holding only time nothing else counted.
/// Call it in the same transaction as any change to the person's sessions.
pub async fn recalculate(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user_id: i64,
) -> Result<(), sqlx::Error> {
    lock(tx, user_id).await?;
    let gone: Vec<i64> = sqlx::query_scalar(
        "SELECT e.id FROM productive_episodes e \
         WHERE e.user_id = $1 AND e.credit_source = 'hackatime' AND NOT EXISTS ( \
             SELECT 1 FROM hackatime_blocks b \
             WHERE b.project_id = e.project_id AND b.started_at = e.started_at)",
    )
    .bind(user_id)
    .fetch_all(&mut **tx)
    .await?;
    if !gone.is_empty() {
        sqlx::query("UPDATE review_cases SET status = 'closed', updated_at = now() WHERE dedupe_key = ANY($1)")
            .bind(
                gone.iter()
                    .map(|id| format!("pre-init-episode:{id}"))
                    .collect::<Vec<_>>(),
            )
            .execute(&mut **tx)
            .await?;
        sqlx::query("DELETE FROM productive_episodes WHERE id = ANY($1)")
            .bind(&gone)
            .execute(&mut **tx)
            .await?;
    }
    // `free` is the part of a block outside every HackAI session and every
    // Hackatime project with a lower ID. All of the block's AI time is then
    // taken off what is left, because Hackatime does not say when it happened.
    // Days that only have an old daily total are skipped: it has no times to
    // compare with. An admin's decision on earlier history is kept.
    sqlx::query(
        "WITH ours AS ( \
             SELECT COALESCE(range_agg(tstzrange(started_at, ended_at)), '{}') AS r \
             FROM productive_episodes \
             WHERE user_id = $1 AND credit_source <> 'hackatime' AND ended_at > started_at \
         ), blocks AS ( \
             SELECT b.*, b.spans - ours.r - COALESCE(( \
                 SELECT range_agg(o.spans) FROM hackatime_blocks o \
                 WHERE o.user_id = b.user_id AND o.project_id < b.project_id \
                   AND o.started_at < b.ended_at AND o.ended_at > b.started_at), '{}') AS free \
             FROM hackatime_blocks b, ours WHERE b.user_id = $1 \
         ), counted AS ( \
             SELECT b.project_id, b.started_at, b.ended_at, \
                 CASE WHEN EXISTS ( \
                     SELECT 1 FROM rollups r WHERE r.user_id = $1 AND r.human_seconds > 0 \
                       AND r.day BETWEEN (b.started_at AT TIME ZONE 'UTC')::date \
                                     AND (b.ended_at AT TIME ZONE 'UTC')::date \
                       AND (r.project_id IS NULL OR r.project_id = b.project_id) \
                       AND NOT EXISTS ( \
                           SELECT 1 FROM productive_episodes e \
                           WHERE e.user_id = $1 AND e.project_id = r.project_id \
                             AND e.credit_source <> 'hackatime' \
                             AND (e.ended_at AT TIME ZONE 'UTC')::date = r.day)) THEN 0 \
                 ELSE GREATEST(0, FLOOR(free.s - GREATEST(0, spans.s - b.human_seconds)))::BIGINT \
                 END AS seconds \
             FROM blocks b, \
                 LATERAL (SELECT COALESCE(SUM(EXTRACT(EPOCH FROM upper(x) - lower(x))), 0) AS s \
                          FROM unnest(b.free) AS x) AS free, \
                 LATERAL (SELECT COALESCE(SUM(EXTRACT(EPOCH FROM upper(x) - lower(x))), 0) AS s \
                          FROM unnest(b.spans) AS x) AS spans \
         ) \
         INSERT INTO productive_episodes AS old \
             (user_id, project_id, session_key, started_at, ended_at, attempts, signatures, \
              files_touched, human_edit_seconds, agent_edit_seconds, resolved, credited_seconds, \
              evidence_ids, formula_version, session_titles, credit_source, \
              pre_init_review_status, pre_init_candidate_credit_seconds) \
         SELECT $1, c.project_id, 'hackatime', c.started_at, c.ended_at, 0, '[]', '[]', \
             c.seconds, 0, TRUE, CASE WHEN early.yes THEN 0 ELSE c.seconds END, \
             '[]', 0, ARRAY['Hackatime'], 'hackatime', \
             CASE WHEN early.yes THEN 'pending' ELSE 'not_applicable' END, c.seconds \
         FROM counted c JOIN projects p ON p.id = c.project_id, \
             LATERAL (SELECT c.seconds > 0 \
                      AND COALESCE(c.started_at < p.tracking_initialized_at, FALSE) AS yes) AS early \
         WHERE c.seconds > 0 OR EXISTS ( \
             SELECT 1 FROM productive_episodes e WHERE e.user_id = $1 \
               AND e.project_id = c.project_id AND e.session_key = 'hackatime' \
               AND e.started_at = c.started_at) \
         ON CONFLICT (user_id, project_id, session_key, started_at) DO UPDATE SET \
             ended_at = EXCLUDED.ended_at, human_edit_seconds = EXCLUDED.human_edit_seconds, \
             pre_init_candidate_credit_seconds = EXCLUDED.pre_init_candidate_credit_seconds, \
             pre_init_review_status = CASE \
                 WHEN old.pre_init_review_status IN ('approved', 'rejected') \
                 THEN old.pre_init_review_status ELSE EXCLUDED.pre_init_review_status END, \
             credited_seconds = CASE old.pre_init_review_status \
                 WHEN 'approved' THEN EXCLUDED.human_edit_seconds \
                 WHEN 'rejected' THEN 0 ELSE EXCLUDED.credited_seconds END",
    )
    .bind(user_id)
    .execute(&mut **tx)
    .await?;
    // The same admin queue imported HackAI history waits in.
    sqlx::query(
        "WITH waiting AS ( \
             SELECT id, 'pre-init:' || user_id || ':' || project_id AS cluster_key \
             FROM productive_episodes WHERE user_id = $1 AND credit_source = 'hackatime' \
               AND pre_init_review_status = 'pending' \
         ), clusters AS ( \
             INSERT INTO review_clusters (cluster_key) SELECT DISTINCT cluster_key FROM waiting \
             ON CONFLICT (cluster_key) DO UPDATE SET updated_at = now() RETURNING id, cluster_key \
         ) \
         INSERT INTO review_cases (cluster_id, subject_user_id, dedupe_key, priority, summary) \
         SELECT c.id, $1, 'pre-init-episode:' || w.id, 100, \
             'Hackatime time from before tracking awaits admin approval' \
         FROM waiting w JOIN clusters c USING (cluster_key) \
         ON CONFLICT (dedupe_key) DO NOTHING",
    )
    .bind(user_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

fn valid_slack_id(id: &str) -> bool {
    (2..=32).contains(&id.len()) && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or_default()
}

/// Ask Hackatime about one person. The error is a status for the project page.
async fn get(slack_id: &str, path: &str, query: &[(&str, String)]) -> Result<Value, &'static str> {
    const UNAVAILABLE: &str = "unavailable";
    let base = std::env::var("HACKATIME_URL")
        .ok()
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_URL.to_owned());
    let url = reqwest::Url::parse_with_params(
        &format!(
            "{}/api/v1/users/{slack_id}/{path}",
            base.trim().trim_end_matches('/')
        ),
        query,
    )
    .map_err(|_| UNAVAILABLE)?;
    let response = reqwest::Client::builder()
        .timeout(Duration::from_secs(30))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| UNAVAILABLE)?
        .get(url)
        .send()
        .await
        .map_err(|_| UNAVAILABLE)?;
    match response.status().as_u16() {
        200 => response.json().await.map_err(|_| UNAVAILABLE),
        401 | 403 => Err("private"),
        404 => Err("not_found"),
        _ => Err(UNAVAILABLE),
    }
}

/// Usable spans in time order. Nothing after `now` counts.
fn parse_spans(body: &Value, now: i64) -> Option<Vec<Span>> {
    let mut spans: Vec<Span> = body
        .get("spans")?
        .as_array()?
        .iter()
        .filter_map(|span| {
            let ms = |key: &str| Some(span.get(key)?.as_f64()? * 1_000.0);
            Some((
                ms("start_time")?.floor() as i64,
                ms("end_time")?.ceil() as i64,
            ))
        })
        .filter(|(start, end)| *start > 0 && start < end && *end <= now)
        .collect();
    spans.sort_unstable();
    Some(spans)
}

fn into_blocks(spans: Vec<Span>) -> Vec<Vec<Span>> {
    let mut blocks: Vec<Vec<Span>> = Vec::new();
    for span in spans {
        match blocks.last_mut() {
            Some(block) if span.0 - bounds(block).1 < BLOCK_GAP_MS => block.push(span),
            _ => blocks.push(vec![span]),
        }
    }
    blocks
}

fn bounds(block: &[Span]) -> Span {
    (
        block.iter().map(|span| span.0).min().unwrap_or_default(),
        block.iter().map(|span| span.1).max().unwrap_or_default(),
    )
}

/// The first and last moment of a block as Hackatime reads dates. It leaves out
/// the end itself, so ask for one second more.
async fn date_params(
    db: &sqlx::PgPool,
    (start, end): Span,
) -> Result<(String, String), sqlx::Error> {
    sqlx::query_as(
        "SELECT to_char(to_timestamp($1 / 1000.0) AT TIME ZONE 'UTC', f), \
                to_char(to_timestamp($2 / 1000.0) AT TIME ZONE 'UTC', f) \
         FROM (VALUES ('YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"')) AS t(f)",
    )
    .bind(start)
    .bind(end.saturating_add(1_000))
    .fetch_one(db)
    .await
}

#[cfg(test)]
mod tests {
    use super::{into_blocks, parse_spans, recalculate, valid_slack_id};
    use serde_json::json;

    #[test]
    fn only_usable_spans_are_kept() {
        let body = json!({ "spans": [
            { "start_time": 20.0, "end_time": 30.0 },
            { "start_time": 10.5, "end_time": 19.0, "duration": 8.5 },
            { "start_time": 20.0, "end_time": 20.0 },
            { "start_time": -5.0, "end_time": 9.0 },
            { "start_time": 5.0, "end_time": 1e300 },
            { "start_time": "x" },
        ]});
        assert_eq!(
            parse_spans(&body, 60_000),
            Some(vec![(10_500, 19_000), (20_000, 30_000)])
        );
        assert_eq!(parse_spans(&json!({ "error": "no" }), 60_000), None);
    }

    #[test]
    fn thirty_idle_minutes_start_a_new_block() {
        let minute = 60_000;
        let spans = vec![
            (0, minute),
            (30 * minute, 31 * minute),
            (61 * minute, 62 * minute),
        ];
        let blocks = into_blocks(spans.clone());
        assert_eq!(blocks, [spans[..2].to_vec(), spans[2..].to_vec()]);
    }

    #[test]
    fn slack_ids_cannot_change_the_request_path() {
        assert!(valid_slack_id("U012ABCDEF"));
        assert!(!valid_slack_id("../admin"));
        assert!(!valid_slack_id(""));
    }

    /// Needs a disposable database in `HACKAI_TEST_DATABASE_URL`.
    #[tokio::test]
    #[ignore = "needs HACKAI_TEST_DATABASE_URL"]
    async fn no_moment_counts_twice() -> Result<(), Box<dyn std::error::Error>> {
        let db = sqlx::PgPool::connect(&std::env::var("HACKAI_TEST_DATABASE_URL")?).await?;
        sqlx::migrate!("./migrations").run(&db).await?;
        let name = uuid::Uuid::new_v4().to_string();
        let user: i64 = sqlx::query_scalar(
            "INSERT INTO users (username, auth_subject) VALUES ($1, $1) RETURNING id",
        )
        .bind(&name)
        .fetch_one(&db)
        .await?;
        let mut projects = Vec::new();
        for suffix in ["a", "b"] {
            let id: i64 = sqlx::query_scalar(
                "INSERT INTO projects (name, owner_id, tracking_initialized_at) \
                 VALUES ($1 || $2, $3, to_timestamp(0)) RETURNING id",
            )
            .bind(&name)
            .bind(suffix)
            .bind(user)
            .fetch_one(&db)
            .await?;
            projects.push(id);
        }
        // Minutes since an arbitrary start, so the cases below read as a clock.
        let block = async |project: i64, from: i32, to: i32, human_minutes: i64| {
            sqlx::query(
                "INSERT INTO hackatime_blocks SELECT $1, $2, s, e, tstzmultirange(tstzrange(s, e)), $5 \
                 FROM (SELECT to_timestamp(1000000 + $3 * 60), to_timestamp(1000000 + $4 * 60)) t(s, e) \
                 ON CONFLICT (project_id, started_at) DO UPDATE SET human_seconds = EXCLUDED.human_seconds",
            )
            .bind(user)
            .bind(project)
            .bind(from)
            .bind(to)
            .bind(human_minutes * 60)
            .execute(&db)
            .await
        };
        let session = async |from: i32, to: i32| {
            sqlx::query(
                "INSERT INTO productive_episodes (user_id, project_id, session_key, started_at, \
                   ended_at, attempts, signatures, files_touched, human_edit_seconds, \
                   agent_edit_seconds, resolved, credited_seconds, evidence_ids, formula_version) \
                 VALUES ($1, $2, $3 || '', to_timestamp(1000000 + $4 * 60), \
                   to_timestamp(1000000 + $5 * 60), 1, '[]', '[]', 60, 0, FALSE, 60, '[]', 4)",
            )
            .bind(user)
            .bind(projects[1])
            .bind(from.to_string())
            .bind(from)
            .bind(to)
            .execute(&db)
            .await
        };
        let credited = async || -> Result<Vec<i64>, sqlx::Error> {
            let mut tx = db.begin().await?;
            recalculate(&mut tx, user).await?;
            tx.commit().await?;
            sqlx::query_scalar(
                "SELECT (COALESCE(SUM(credited_seconds) FILTER \
                     (WHERE credit_source = 'hackatime'), 0) / 60)::BIGINT \
                 FROM unnest($1::BIGINT[]) WITH ORDINALITY AS p(id, n) \
                 LEFT JOIN productive_episodes e ON e.project_id = p.id GROUP BY n ORDER BY n",
            )
            .bind(&projects)
            .fetch_all(&db)
            .await
        };

        block(projects[0], 0, 60, 60).await?;
        assert_eq!(credited().await?, [60, 0]);
        assert_eq!(credited().await?, [60, 0], "running again adds nothing");

        // A session imported later, in another project, takes its time back.
        session(10, 30).await?;
        assert_eq!(credited().await?, [40, 0]);

        // A second Hackatime project only adds time the first did not have.
        block(projects[1], 50, 80, 30).await?;
        assert_eq!(credited().await?, [40, 20]);

        // 15 of the 60 minutes were AI coding.
        block(projects[0], 0, 60, 45).await?;
        assert_eq!(credited().await?, [25, 20]);

        // Fully covered time counts nothing, and a removed block goes away.
        session(0, 90).await?;
        assert_eq!(credited().await?, [0, 0]);
        sqlx::query(
            "DELETE FROM productive_episodes WHERE user_id = $1 AND credit_source = 'client'",
        )
        .bind(user)
        .execute(&db)
        .await?;
        sqlx::query("DELETE FROM hackatime_blocks WHERE project_id = $1")
            .bind(projects[0])
            .execute(&db)
            .await?;
        assert_eq!(credited().await?, [0, 30]);

        // Time from before tracking waits for an admin, whose decision stays.
        sqlx::query("UPDATE projects SET tracking_initialized_at = now() WHERE id = $1")
            .bind(projects[1])
            .execute(&db)
            .await?;
        assert_eq!(credited().await?, [0, 0]);
        let cases: i64 =
            sqlx::query_scalar("SELECT COUNT(*) FROM review_cases WHERE subject_user_id = $1")
                .bind(user)
                .fetch_one(&db)
                .await?;
        assert_eq!(cases, 1);
        sqlx::query(
            "UPDATE productive_episodes SET pre_init_review_status = 'approved' \
             WHERE user_id = $1 AND credit_source = 'hackatime'",
        )
        .bind(user)
        .execute(&db)
        .await?;
        session(50, 60).await?;
        assert_eq!(credited().await?, [0, 20]);

        // A day with only an old daily total has no times to compare.
        sqlx::query(
            "INSERT INTO rollups (user_id, day, credited_seconds, human_seconds) \
             VALUES ($1, (to_timestamp(1000000) AT TIME ZONE 'UTC')::date, 60, 60)",
        )
        .bind(user)
        .execute(&db)
        .await?;
        assert_eq!(credited().await?, [0, 0]);
        Ok(())
    }
}
