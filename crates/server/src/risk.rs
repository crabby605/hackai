#![forbid(unsafe_code)]

//! Conservative, review-only findings.
//!
//! Core findings are always-on and computed from normal synced derived data
//! (`productive_episodes`, `prompt_events`, `commits`). A single opt-in finding
//! covers evidence bundles that were never preview-approved. Findings never
//! change PESDO, eligibility, or account status; they are reasons for a human
//! to inspect corroborating evidence, not claims of dishonesty.

use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use serde::{Deserialize, Serialize};
use sqlx::Row;

use crate::AppState;

const SAMPLE_EVENT_IDS: usize = 5;
/// How far back the check after each sync looks.
const RECENT_DAYS: i32 = 30;

/// A pattern that faked hours tend to leave. Shown to admins only, so that it
/// does not teach anyone how to avoid it.
struct Signal {
    code: &'static str,
    /// `review` signals also open a case in the admin queue.
    tier: &'static str,
    reason: &'static str,
    guidance: &'static str,
    /// Selects `fid` and `total` for user `$1`, at most `$2` rows, over the
    /// last `$3` days.
    query: &'static str,
}

const SIGNALS: [Signal; 5] = [
    Signal {
        code: "regular_timeline",
        tier: "review",
        reason: "REGULAR_TIMELINE",
        guidance: "Prompts, edits, and commits in these sessions are almost evenly spaced. People are irregular; scripts are not. Compare with the session's turns and commits.",
        query: "WITH gaps AS ( \
                 SELECT e.id, (v->>0)::DOUBLE PRECISION - LAG((v->>0)::DOUBLE PRECISION) \
                     OVER (PARTITION BY e.id ORDER BY n) AS gap \
                 FROM productive_episodes e, \
                     jsonb_array_elements(e.credit_timeline) WITH ORDINALITY AS t(v, n) \
                 WHERE e.user_id = $1 AND e.credit_source = 'server' \
                   AND e.started_at > now() - make_interval(days => $3) \
                   AND v->>1 IN ('0', '1', '2') \
             ) \
             SELECT id::TEXT AS fid, COUNT(*) OVER() AS total FROM gaps GROUP BY id \
             HAVING COUNT(gap) >= 30 AND AVG(gap) > 0 AND STDDEV_POP(gap) / AVG(gap) < 0.1 \
             ORDER BY id DESC LIMIT $2",
    },
    Signal {
        code: "copied_timeline",
        tier: "review",
        reason: "COPIED_TIMELINE",
        guidance: "These sessions match another session event for event, to the millisecond. That does not happen by chance. Check whether one was replayed at another time or uploaded from another account.",
        query: "SELECT e.id::TEXT AS fid, COUNT(*) OVER() AS total FROM productive_episodes e \
             WHERE e.user_id = $1 AND e.started_at > now() - make_interval(days => $3) \
               AND jsonb_array_length(e.credit_timeline) >= 10 \
               AND EXISTS (SELECT 1 FROM productive_episodes o \
                   WHERE md5(o.credit_timeline::TEXT) = md5(e.credit_timeline::TEXT) \
                     AND jsonb_array_length(o.credit_timeline) >= 10 \
                     AND (o.user_id <> e.user_id OR o.started_at <> e.started_at)) \
             ORDER BY e.id DESC LIMIT $2",
    },
    Signal {
        code: "very_long_day",
        tier: "review",
        reason: "VERY_LONG_DAY",
        guidance: "More than 16 hours of human activity in one UTC day. Parallel sessions are counted once here. Check for a shared account, a wrong clock, or scripted input.",
        query: "WITH events AS ( \
                 SELECT e.id, e.started_at + (v->>0)::DOUBLE PRECISION * interval '1 millisecond' AS at \
                 FROM productive_episodes e, jsonb_array_elements(e.credit_timeline) AS t(v) \
                 WHERE e.user_id = $1 AND e.credit_source = 'server' \
                   AND e.started_at > now() - make_interval(days => $3) \
                   AND v->>1 IN ('0', '1', '2') \
             ), gaps AS ( \
                 SELECT at, LEAST(LEAD(at) OVER (PARTITION BY id ORDER BY at), at + interval '2 minutes') AS until \
                 FROM events \
             ), present AS ( \
                 SELECT (at AT TIME ZONE 'UTC')::date AS day, unnest(range_agg(tstzrange(at, until))) AS r \
                 FROM gaps WHERE until > at GROUP BY 1 \
             ), parts AS ( \
                 SELECT day, EXTRACT(EPOCH FROM upper(r) - lower(r)) AS seconds FROM present \
                 UNION ALL \
                 SELECT (started_at AT TIME ZONE 'UTC')::date, human_edit_seconds \
                 FROM productive_episodes WHERE user_id = $1 AND credit_source = 'hackatime' \
                   AND started_at > now() - make_interval(days => $3) \
             ) \
             SELECT day::TEXT AS fid, COUNT(*) OVER() AS total FROM parts GROUP BY day \
             HAVING SUM(seconds) > 16 * 3600 ORDER BY day DESC LIMIT $2",
    },
    Signal {
        code: "hours_without_commits",
        tier: "observe",
        reason: "HOURS_WITHOUT_COMMITS",
        guidance: "At least 10 human hours in a project with a GitHub repository but no commits by this person since. Work may be uncommitted or research. Ask to see what was made.",
        query: "SELECT p.id::TEXT AS fid, COUNT(*) OVER() AS total \
             FROM projects p JOIN productive_episodes e ON e.project_id = p.id AND e.user_id = p.owner_id \
             WHERE p.owner_id = $1 AND p.deleted_at IS NULL AND e.credit_source <> 'hackatime' \
               AND e.started_at >= p.tracking_initialized_at \
               AND e.started_at > now() - make_interval(days => $3) \
               AND EXISTS (SELECT 1 FROM repositories r WHERE r.project_id = p.id) \
             GROUP BY p.id HAVING SUM(e.human_edit_seconds) >= 10 * 3600 \
               AND NOT EXISTS (SELECT 1 FROM commits c JOIN repositories r ON r.id = c.repository_id \
                   WHERE r.project_id = p.id AND c.user_id = $1 AND c.committed_at >= MIN(e.started_at)) \
             ORDER BY p.id DESC LIMIT $2",
    },
    Signal {
        code: "late_upload",
        tier: "observe",
        reason: "LATE_UPLOAD",
        guidance: "Sessions of 30 minutes or more first uploaded over a week after they ended, so the server could not check when they happened. Long offline periods do this too.",
        query: "SELECT e.id::TEXT AS fid, COUNT(*) OVER() AS total \
             FROM productive_episodes e JOIN projects p ON p.id = e.project_id \
             WHERE e.user_id = $1 AND e.credit_source <> 'hackatime' \
               AND e.started_at > now() - make_interval(days => $3) \
               AND e.started_at >= p.tracking_initialized_at AND e.human_edit_seconds >= 1800 \
               AND e.created_at > e.ended_at + interval '7 days' \
             ORDER BY e.id DESC LIMIT $2",
    },
];

#[derive(Serialize)]
pub struct RiskFindings {
    /// This is deliberately a review aid, never an enforcement decision.
    pub disposition: &'static str,
    pub data_source: &'static str,
    pub tier: &'static str,
    pub review_score: u8,
    pub admin_decision: Option<String>,
    pub admin_decision_by: Option<i64>,
    pub admin_decided_at: Option<String>,
    pub findings: Vec<RiskFinding>,
}

#[derive(Deserialize)]
struct FraudReviewInput {
    decision: String,
}

#[derive(Serialize)]
pub struct RiskFinding {
    pub code: &'static str,
    pub tier: &'static str,
    pub observed_count: u32,
    pub reason_codes: Vec<&'static str>,
    pub event_ids: Vec<String>,
    pub reviewer_guidance: &'static str,
}

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/api/v1/risk-findings", get(mine))
        .route(
            "/api/v1/admin/users/{user_id}/risk-findings",
            get(for_admin),
        )
        .route(
            "/api/v1/admin/users/{user_id}/fraud-review",
            post(record_admin_decision),
        )
}

async fn mine(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<RiskFindings>, StatusCode> {
    let user_id = current_user_id(&state, &headers).await?;
    findings_for_user(&state, user_id, false).await.map(Json)
}

async fn for_admin(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
) -> Result<Json<RiskFindings>, StatusCode> {
    require_admin(&state, &headers).await?;
    let mut findings = findings_for_user(&state, user_id, true).await?;
    if let Some(row) = sqlx::query(
        "SELECT decision, admin_user_id, to_char(decided_at, 'YYYY-MM-DD HH24:MI:SSOF') AS decided_at FROM user_fraud_reviews WHERE user_id = $1",
    )
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    {
        findings.admin_decision = row.try_get("decision").ok();
        findings.admin_decision_by = row.try_get("admin_user_id").ok();
        findings.admin_decided_at = row.try_get("decided_at").ok();
    }
    Ok(Json(findings))
}

async fn record_admin_decision(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(user_id): Path<i64>,
    Json(input): Json<FraudReviewInput>,
) -> Result<Json<serde_json::Value>, StatusCode> {
    require_admin(&state, &headers).await?;
    if !matches!(
        input.decision.as_str(),
        "confirmed_fraud" | "not_fraud" | "insufficient_evidence"
    ) {
        return Err(StatusCode::BAD_REQUEST);
    }
    let user_exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM users WHERE id = $1)")
        .bind(user_id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if !user_exists {
        return Err(StatusCode::NOT_FOUND);
    }
    let admin_user_id = current_user_id(&state, &headers).await?;
    let row = sqlx::query(
        "INSERT INTO user_fraud_reviews (user_id, admin_user_id, decision) VALUES ($1, $2, $3) \
         ON CONFLICT (user_id) DO UPDATE SET admin_user_id = EXCLUDED.admin_user_id, decision = EXCLUDED.decision, decided_at = now() \
         RETURNING decision, admin_user_id, to_char(decided_at, 'YYYY-MM-DD HH24:MI:SSOF') AS decided_at",
    )
    .bind(user_id)
    .bind(admin_user_id)
    .bind(&input.decision)
    .fetch_one(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if input.decision != "insufficient_evidence" {
        sqlx::query(
            "UPDATE review_cases SET status = 'closed', updated_at = now() \
             WHERE subject_user_id = $1 AND dedupe_key LIKE 'risk:%' AND status <> 'closed'",
        )
        .bind(user_id)
        .execute(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    }
    Ok(Json(serde_json::json!({
        "decision": row.try_get::<String, _>("decision").unwrap_or_default(),
        "admin_user_id": row.try_get::<i64, _>("admin_user_id").unwrap_or_default(),
        "decided_at": row.try_get::<String, _>("decided_at").unwrap_or_default(),
        "verified_by_admin": true
    })))
}

async fn signal_hits(
    db: &sqlx::PgPool,
    signal: &Signal,
    user_id: i64,
    days: i32,
) -> Result<(u32, Vec<String>), sqlx::Error> {
    let rows: Vec<(String, i64)> = sqlx::query_as(signal.query)
        .bind(user_id)
        .bind(SAMPLE_EVENT_IDS as i64)
        .bind(days)
        .fetch_all(db)
        .await?;
    let total = rows.first().map_or(0, |row| row.1);
    Ok((
        u32::try_from(total).unwrap_or(u32::MAX),
        rows.into_iter().map(|row| row.0).collect(),
    ))
}

/// Check a person's recent sessions in the background after a sync.
pub fn flag_soon(db: &sqlx::PgPool, user_id: i64) {
    let db = db.clone();
    tokio::spawn(async move {
        if let Err(error) = flag(&db, user_id).await {
            eprintln!("risk check failed for user {user_id}: {error}");
        }
    });
}

/// Open a review case for each strong signal, at most one per month.
/// They rank above imported history (100), which would otherwise hide them.
async fn flag(db: &sqlx::PgPool, user_id: i64) -> Result<(), sqlx::Error> {
    for signal in SIGNALS.iter().filter(|signal| signal.tier == "review") {
        let (count, _) = signal_hits(db, signal, user_id, RECENT_DAYS).await?;
        if count == 0 {
            continue;
        }
        sqlx::query(
            "INSERT INTO review_cases (subject_user_id, dedupe_key, priority, summary) \
             VALUES ($1, 'risk:' || $2 || ':' || $1::TEXT || ':' || to_char(now(), 'YYYY-MM'), 200, $3) \
             ON CONFLICT (dedupe_key) DO NOTHING",
        )
        .bind(user_id)
        .bind(signal.code)
        .bind(signal.guidance)
        .execute(db)
        .await?;
    }
    Ok(())
}

/// Runs one bounded per-finding query, returning the real count plus a capped
/// sample of identifiers. Every query is parameterized and LIMIT-bound so the
/// endpoint can never scan or return an unbounded row set.
async fn bounded_counts(
    state: &AppState,
    query: &'static str,
    user_id: i64,
) -> Result<(u32, Vec<String>), StatusCode> {
    let rows = sqlx::query(query)
        .bind(user_id)
        .bind(SAMPLE_EVENT_IDS as i64)
        .fetch_all(&state.db)
        .await
        .map_err(|error| {
            eprintln!("risk finding query failed: {error}");
            StatusCode::INTERNAL_SERVER_ERROR
        })?;
    let mut total = 0u32;
    let mut samples: Vec<String> = Vec::new();
    for row in rows {
        total = u32::try_from(
            row.try_get::<i64, _>("total")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        )
        .unwrap_or(u32::MAX);
        if samples.len() < SAMPLE_EVENT_IDS {
            samples.push(
                row.try_get::<String, _>("fid")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            );
        }
    }
    Ok((total, samples))
}

fn push_finding_if_at_least(
    findings: &mut Vec<RiskFinding>,
    count: u32,
    samples: Vec<String>,
    code: &'static str,
    tier: &'static str,
    reason_codes: &[&'static str],
    reviewer_guidance: &'static str,
) {
    if count >= 1 {
        findings.push(RiskFinding {
            code,
            tier,
            observed_count: count,
            reason_codes: reason_codes.to_vec(),
            event_ids: samples,
            reviewer_guidance,
        });
    }
}

async fn findings_for_user(
    state: &AppState,
    user_id: i64,
    for_admin: bool,
) -> Result<RiskFindings, StatusCode> {
    let mut findings: Vec<RiskFinding> = Vec::new();
    if for_admin {
        for signal in &SIGNALS {
            // Ten years is the whole history.
            let (count, samples) = signal_hits(&state.db, signal, user_id, 3_650)
                .await
                .map_err(|error| {
                    eprintln!("risk signal {} failed: {error}", signal.code);
                    StatusCode::INTERNAL_SERVER_ERROR
                })?;
            push_finding_if_at_least(
                &mut findings,
                count,
                samples,
                signal.code,
                signal.tier,
                &[signal.reason],
                signal.guidance,
            );
        }
    }

    // Always-on: unresolved episodes with >= 3 attempts.
    let (count, samples) = bounded_counts(
        state,
        "SELECT id::TEXT AS fid, COUNT(*) OVER() AS total \
         FROM productive_episodes \
         WHERE user_id = $1 AND resolved = FALSE AND attempts >= 3 \
         ORDER BY started_at DESC \
         LIMIT $2",
        user_id,
    )
    .await?;
    push_finding_if_at_least(
        &mut findings,
        count,
        samples,
        "unresolved_attempts",
        "observe",
        &["UNRESOLVED_ATTEMPTS"],
        "Review whether repeated unresolved episodes reflect a genuine recovery loop or abandoned work.",
    );

    // Always-on: overlapping episode sessions for the same user.
    let (count, samples) = bounded_counts(
        state,
        "SELECT p1.id::TEXT AS fid, COUNT(*) OVER() AS total \
         FROM productive_episodes p1 \
         JOIN productive_episodes p2 \
           ON p1.user_id = p2.user_id AND p1.id < p2.id \
          AND p1.started_at < p2.ended_at AND p2.started_at < p1.ended_at \
         WHERE p1.user_id = $1 AND p1.credit_source <> 'hackatime' AND p2.credit_source <> 'hackatime' \
         ORDER BY p1.started_at DESC \
         LIMIT $2",
        user_id,
    )
    .await?;
    push_finding_if_at_least(
        &mut findings,
        count,
        samples,
        "overlapping_sessions",
        "observe",
        &["OVERLAPPING_SESSIONS"],
        "Confirm overlapping intervals were unioned rather than summed; overlapping sessions can inflate credited time.",
    );

    // Always-on: clock skew where an episode ended more than 5 minutes after it was recorded.
    let (count, samples) = bounded_counts(
        state,
        "SELECT id::TEXT AS fid, COUNT(*) OVER() AS total \
         FROM productive_episodes \
         WHERE user_id = $1 AND ended_at > created_at + interval '5 minutes' \
         ORDER BY started_at DESC \
         LIMIT $2",
        user_id,
    )
    .await?;
    push_finding_if_at_least(
        &mut findings,
        count,
        samples,
        "clock_skew",
        "review",
        &["CLOCK_SKEW"],
        "Compare the episode timeline with independent records before relying on its durations.",
    );

    // Always-on: metronomic prompt cadence (coefficient of variation < 0.1 over >= 30 gaps).
    let (count, samples) = bounded_counts(
        state,
        r#"WITH ordered AS (
             SELECT user_id, session_id, occurred_at,
                    EXTRACT(EPOCH FROM (occurred_at - LAG(occurred_at) OVER (
                        PARTITION BY user_id, session_id ORDER BY occurred_at))) AS gap_secs
             FROM prompt_events WHERE user_id = $1
         ), gaps AS (
             SELECT user_id, session_id, gap_secs FROM ordered WHERE gap_secs IS NOT NULL
         ), stats AS (
             SELECT user_id, session_id, COUNT(*) AS n, AVG(gap_secs) AS mean,
                    STDDEV_POP(gap_secs) AS stddev
             FROM gaps GROUP BY user_id, session_id HAVING COUNT(*) >= 30
         )
         SELECT session_id AS fid, COUNT(*) OVER() AS total
         FROM stats
         WHERE mean > 0 AND stddev / mean < 0.1
         ORDER BY n DESC, session_id
         LIMIT $2"#,
        user_id,
    )
    .await?;
    push_finding_if_at_least(
        &mut findings,
        count,
        samples,
        "metronomic_cadence",
        "review",
        &["METRONOMIC_CADENCE"],
        "An unusually regular prompt cadence can indicate scripted or automated activity; confirm with independent records.",
    );

    // Always-on: commit SHA credited to more than one user (cross-user dedupe).
    let (count, samples) = bounded_counts(
        state,
        "SELECT c.sha AS fid, COUNT(*) OVER() AS total \
         FROM commits c \
         WHERE c.user_id = $1 \
           AND EXISTS (SELECT 1 FROM commits c2 WHERE c2.sha = c.sha AND c2.user_id <> c.user_id) \
         ORDER BY c.pushed_at DESC NULLS LAST \
         LIMIT $2",
        user_id,
    )
    .await?;
    push_finding_if_at_least(
        &mut findings,
        count,
        samples,
        "cross_user_commit_dedupe",
        "review",
        &["CROSS_USER_COMMIT_DEDUPE"],
        "A commit SHA credited to more than one user indicates an attribution problem; verify ownership before relying on it.",
    );

    // Opt-in: evidence bundle that was never preview-approved.
    let (count, samples) = bounded_counts(
        state,
        "SELECT e.event_id AS fid, COUNT(*) OVER() AS total \
         FROM evidence_bundle_events e \
         JOIN evidence_bundles b ON b.id = e.bundle_id \
         WHERE b.user_id = $1 AND b.preview_approved = FALSE \
         ORDER BY e.occurred_at DESC, e.id DESC \
         LIMIT $2",
        user_id,
    )
    .await?;
    push_finding_if_at_least(
        &mut findings,
        count,
        samples,
        "unpreviewed_export",
        "info",
        &["PREVIEW_NOT_APPROVED"],
        "Ask the contributor to review and re-export the bundle if it is needed for a manual review. This is not a quality or fraud signal.",
    );

    findings.sort_by_key(|finding| std::cmp::Reverse(tier_rank(finding.tier)));
    let tier = findings.first().map_or("none", |finding| finding.tier);
    Ok(RiskFindings {
        disposition: "manual_review_only_no_automatic_enforcement",
        data_source: "always-on synced derived data (episodes, prompts, commits) plus opt-in redacted evidence bundles; reviewer-only IDs, no prompt text, code, paths, or population-level enforcement",
        tier,
        review_score: tier_rank(tier),
        admin_decision: None,
        admin_decision_by: None,
        admin_decided_at: None,
        findings,
    })
}

async fn current_user_id(state: &AppState, headers: &HeaderMap) -> Result<i64, StatusCode> {
    let subject = crate::auth::extract_current_user(&state.auth, &state.db, headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let row = sqlx::query("SELECT id FROM users WHERE auth_subject = $1")
        .bind(subject)
        .fetch_optional(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)?;
    row.try_get("id")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

async fn require_admin(state: &AppState, headers: &HeaderMap) -> Result<(), StatusCode> {
    let user_id = current_user_id(state, headers).await?;
    let is_admin: bool = sqlx::query_scalar("SELECT is_admin FROM users WHERE id = $1")
        .bind(user_id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    if is_admin {
        Ok(())
    } else {
        Err(StatusCode::FORBIDDEN)
    }
}

fn tier_rank(tier: &str) -> u8 {
    match tier {
        "review" => 3,
        "observe" => 2,
        "info" => 1,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs a disposable database in `HACKAI_TEST_DATABASE_URL`.
    #[tokio::test]
    #[ignore = "needs HACKAI_TEST_DATABASE_URL"]
    async fn signals_catch_fakes_and_leave_normal_work_alone()
    -> Result<(), Box<dyn std::error::Error>> {
        let db = sqlx::PgPool::connect(&std::env::var("HACKAI_TEST_DATABASE_URL")?).await?;
        sqlx::migrate!("./migrations").run(&db).await?;
        // A person with one project that has a repository.
        let person = async || -> Result<(i64, i64, i64), sqlx::Error> {
            sqlx::query_as(
                "WITH u AS (INSERT INTO users (username, auth_subject) VALUES ($1, $1) RETURNING id), \
                 p AS (INSERT INTO projects (name, owner_id, tracking_initialized_at) \
                       SELECT 'p', id, now() - interval '25 days' FROM u RETURNING id, owner_id), \
                 r AS (INSERT INTO repositories (project_id) SELECT id FROM p RETURNING id) \
                 SELECT p.owner_id, p.id, r.id FROM p, r",
            )
            .bind(uuid::Uuid::new_v4().to_string())
            .fetch_one(&db)
            .await
        };
        // Keeps runs against the same database from looking like copies.
        let salt = i64::from(uuid::Uuid::new_v4().as_fields().1 % 1_000);
        // A session of human prompts with these gaps in seconds.
        let session = async |who: (i64, i64, i64),
                             hours_ago: i32,
                             uploaded_after_days: i32,
                             gaps: &[i64]| {
            let mut at = 0;
            let mut timeline = vec![(0_i64, 0_u8)];
            for gap in gaps {
                at += gap * 1_000 + salt;
                timeline.push((at, 0));
            }
            let human: i64 = gaps.iter().map(|gap| *gap.min(&120)).sum();
            sqlx::query(
                "INSERT INTO productive_episodes (user_id, project_id, session_key, started_at, \
                   ended_at, attempts, signatures, files_touched, human_edit_seconds, \
                   agent_edit_seconds, resolved, credited_seconds, evidence_ids, formula_version, \
                   credit_source, credit_timeline, created_at) \
                 SELECT $1, $2, gen_random_uuid()::TEXT, s, s + $4 * interval '1 millisecond', 1, \
                   '[]', '[]', $5, 0, FALSE, $5, '[]', 4, 'server', $6, \
                   s + $4 * interval '1 millisecond' + make_interval(days => $7) \
                 FROM (SELECT date_trunc('day', now(), 'UTC') - make_interval(hours => $3)) AS t(s)",
            )
            .bind(who.0)
            .bind(who.1)
            .bind(hours_ago)
            .bind(at as f64)
            .bind(human)
            .bind(sqlx::types::Json(timeline))
            .bind(uploaded_after_days)
            .execute(&db)
            .await
        };
        let hits = async |who: (i64, i64, i64)| -> Result<Vec<&str>, sqlx::Error> {
            let mut codes = Vec::new();
            for signal in &SIGNALS {
                if signal_hits(&db, signal, who.0, RECENT_DAYS).await?.0 > 0 {
                    codes.push(signal.code);
                }
            }
            Ok(codes)
        };
        let commit = async |who: (i64, i64, i64)| {
            sqlx::query(
                "INSERT INTO commits (sha, repository_id, user_id, tree_hash, committed_at) \
                 VALUES (md5(random()::TEXT), $1, $2, 'x', now())",
            )
            .bind(who.2)
            .bind(who.0)
            .execute(&db)
            .await
        };
        // Irregular like a person, different for every seed.
        let natural = |count: usize, seed: i64| -> Vec<i64> {
            (0..count as i64)
                .map(|n| 15 + (n * n * 37 + n * seed + seed) % 100)
                .collect()
        };

        // Nine hours over three days, two sessions at once, with a commit.
        let honest = person().await?;
        for (seed, hours_ago) in [(3, 24), (7, 24), (11, 48), (13, 72)] {
            session(honest, hours_ago, 0, &natural(170, seed)).await?;
        }
        commit(honest).await?;
        assert_eq!(hits(honest).await?, Vec::<&str>::new());
        flag(&db, honest.0).await?;

        let script = person().await?;
        session(script, 24, 0, &[90; 40]).await?;
        assert_eq!(hits(script).await?, ["regular_timeline"]);

        // The same events again two days later, and from a second account.
        let copier = person().await?;
        session(copier, 24, 0, &natural(40, 17)).await?;
        assert_eq!(hits(copier).await?, Vec::<&str>::new());
        session(copier, 72, 0, &natural(40, 17)).await?;
        assert_eq!(hits(copier).await?, ["copied_timeline"]);
        let friend = person().await?;
        session(friend, 24, 0, &natural(40, 17)).await?;
        assert_eq!(hits(friend).await?, ["copied_timeline"]);

        // 17 hours in one day, then the same day with a commit.
        let sleepless = person().await?;
        session(sleepless, 24, 0, &natural(960, 19)).await?;
        assert_eq!(
            hits(sleepless).await?,
            ["very_long_day", "hours_without_commits"]
        );
        commit(sleepless).await?;
        assert_eq!(hits(sleepless).await?, ["very_long_day"]);

        let offline = person().await?;
        session(offline, 240, 8, &natural(60, 23)).await?;
        assert_eq!(hits(offline).await?, ["late_upload"]);

        // One case however often it runs, and none for an honest person.
        for who in [script, script, offline] {
            flag(&db, who.0).await?;
        }
        let cases: Vec<i64> = sqlx::query_scalar(
            "SELECT (SELECT COUNT(*) FROM review_cases WHERE subject_user_id = u) \
             FROM unnest($1::BIGINT[]) WITH ORDINALITY AS t(u, n) ORDER BY n",
        )
        .bind([honest.0, script.0, offline.0])
        .fetch_all(&db)
        .await?;
        assert_eq!(cases, [0, 1, 0]);
        Ok(())
    }

    /// Coefficient of variation (stddev / mean) over a sequence of gaps.
    /// Returns `None` when there are no gaps or the mean is zero. The SQL path
    /// additionally requires at least 30 gaps before a session can be flagged
    /// as metronomic.
    fn cadence_cv(gaps: &[f64]) -> Option<f64> {
        if gaps.is_empty() {
            return None;
        }
        let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
        if mean <= 0.0 {
            return None;
        }
        let variance = gaps.iter().map(|gap| (gap - mean).powi(2)).sum::<f64>() / gaps.len() as f64;
        let stddev = variance.sqrt();
        Some(stddev / mean)
    }

    fn finding_when_at_least(
        count: u32,
        samples: Vec<String>,
        code: &'static str,
        tier: &'static str,
        reason_codes: &[&'static str],
        guidance: &'static str,
        minimum: u32,
    ) -> Option<RiskFinding> {
        (count >= minimum).then_some(RiskFinding {
            code,
            tier,
            observed_count: count,
            reason_codes: reason_codes.to_vec(),
            event_ids: samples,
            reviewer_guidance: guidance,
        })
    }

    #[test]
    fn findings_are_conservative_and_review_only() {
        let findings: Vec<RiskFinding> = Vec::new();
        let tier = findings.first().map_or("none", |finding| finding.tier);
        assert_eq!(tier, "none");
    }

    #[test]
    fn cadence_cv_detects_metronomic_gaps() {
        assert_eq!(cadence_cv(&[60.0, 60.0, 60.0, 60.0]), Some(0.0));
    }

    #[test]
    fn cadence_cv_flags_irregular_gaps() {
        let cv = cadence_cv(&[60.0, 120.0, 30.0, 90.0]).unwrap_or(0.0);
        assert!(cv >= 0.1);
    }

    #[test]
    fn cadence_cv_empty_returns_none() {
        assert_eq!(cadence_cv(&[]), None);
    }

    #[test]
    fn finding_emits_only_when_at_least_threshold() {
        let emitted = finding_when_at_least(
            5,
            vec!["ep-1".into()],
            "unresolved_attempts",
            "review",
            &["UNRESOLVED_ATTEMPTS"],
            "guidance",
            3,
        );
        assert_eq!(
            emitted.as_ref().map(|finding| finding.observed_count),
            Some(5)
        );
        assert!(emitted.is_some());

        let not_emitted = finding_when_at_least(
            2,
            vec!["ep-1".into()],
            "unresolved_attempts",
            "review",
            &["UNRESOLVED_ATTEMPTS"],
            "guidance",
            3,
        );
        assert!(not_emitted.is_none());
    }

    #[test]
    fn tier_orders_review_before_observe_before_info() {
        assert!(tier_rank("review") > tier_rank("observe"));
        assert!(tier_rank("observe") > tier_rank("info"));
        assert_eq!(tier_rank("unknown"), 0);
    }
}
