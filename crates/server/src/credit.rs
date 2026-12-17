//! Server-side time calculation and its KMS-signed proof.
//!
//! The CLI sends event times and types; the hours are calculated here with the
//! rule both sides share. Each stored session has a statement of its inputs and
//! result, and the KMS signs a digest over the statements of an upload. That
//! shows what the server calculated and that it has not changed since. It does
//! not show that the events themselves really happened.

use hackai_scorer::{CreditEvent, TimeAccountingConfig, account_credit_timeline};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

const RULE: &str = "account-time-v1";
/// Allowance for a device clock that runs ahead of the server.
const FUTURE_SLACK_MS: i64 = 5 * 60 * 1_000;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Seconds {
    pub human: u64,
    pub agent: u64,
    pub credited: u64,
}

/// Set once users have updated: sessions without a timeline then earn nothing.
pub fn timelines_required() -> bool {
    std::env::var("HACKAI_REQUIRE_CREDIT_TIMELINES").is_ok_and(|value| value == "1")
}

pub fn valid_timeline(timeline: &[CreditEvent], started_ms: i64, ended_ms: i64) -> bool {
    timeline.len() <= hackai_schema::routes::MAX_CREDIT_EVENTS
        && timeline
            .last()
            .is_none_or(|(offset, _)| *offset <= ended_ms.saturating_sub(started_ms))
        && account_credit_timeline(timeline, TimeAccountingConfig::default()).is_some()
}

/// The time to store for a session. `claimed` is the client's own total and is
/// used only when it sent no timeline.
pub fn calculate(
    timeline: Option<&[CreditEvent]>,
    claimed: Seconds,
    ended_ms: i64,
    now_ms: i64,
    required: bool,
) -> Seconds {
    let Some(timeline) = timeline else {
        return if required {
            Seconds::default()
        } else {
            claimed
        };
    };
    // Counted by a later sync, once the session is no longer in the future.
    if ended_ms > now_ms.saturating_add(FUTURE_SLACK_MS) {
        return Seconds::default();
    }
    account_credit_timeline(timeline, TimeAccountingConfig::default()).map_or_else(
        Seconds::default,
        |time| Seconds {
            human: time.human_active_millis / 1_000,
            agent: time.agent_attended_millis / 1_000,
            credited: time.credited_millis / 1_000,
        },
    )
}

#[derive(sqlx::FromRow)]
struct Session {
    id: i64,
    user_id: i64,
    session_key: String,
    started: i64,
    ended: i64,
    human: i64,
    agent: i64,
    credited: i64,
    source: String,
    timeline: Option<sqlx::types::Json<Vec<CreditEvent>>>,
    proof_id: Option<i64>,
    leaves: Option<sqlx::types::Json<Vec<String>>>,
    receipt: Option<Value>,
}

// `pre_init_candidate_credit_seconds` is the calculated time before any admin
// decision, so approving or rejecting backfilled time keeps the proof valid.
const SESSIONS: &str = "SELECT e.id, e.user_id, e.session_key, \
     EXTRACT(EPOCH FROM e.started_at)::BIGINT AS started, \
     EXTRACT(EPOCH FROM e.ended_at)::BIGINT AS ended, \
     e.human_edit_seconds::BIGINT AS human, e.agent_edit_seconds::BIGINT AS agent, \
     e.pre_init_candidate_credit_seconds AS credited, e.credit_source AS source, \
     e.credit_timeline AS timeline, p.id AS proof_id, p.leaves, p.receipt \
     FROM productive_episodes e LEFT JOIN credit_proofs p ON p.id = e.credit_proof_id \
     WHERE e.id = ANY($1) ORDER BY e.id";

impl Session {
    fn statement(&self) -> String {
        let timeline = self.timeline.as_ref().map(|timeline| json!(timeline.0));
        json!([
            "hackai-credit-v1",
            RULE,
            self.user_id,
            self.session_key,
            self.started,
            self.ended,
            sha256(&timeline.unwrap_or_default().to_string()),
            self.human,
            self.agent,
            self.credited
        ])
        .to_string()
    }

    fn status(&self) -> &'static str {
        match self.source.as_str() {
            "server" => {}
            "hackatime" => return "hackatime",
            _ => return "client_reported",
        }
        let (Some(leaves), Some(receipt)) = (&self.leaves, &self.receipt) else {
            return "unsigned";
        };
        if leaves.0.contains(&sha256(&self.statement()))
            && signed_digest(receipt).as_deref() == Some(proof_digest(&leaves.0).as_str())
        {
            "signed"
        } else {
            "mismatch"
        }
    }
}

fn sha256(text: &str) -> String {
    hex::encode(Sha256::digest(text.as_bytes()))
}

fn proof_digest(leaves: &[String]) -> String {
    sha256(&leaves.join("\n"))
}

fn signed_digest(receipt: &Value) -> Option<String> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let message = STANDARD
        .decode(receipt.get("message_base64")?.as_str()?)
        .ok()?;
    let claims: Value = serde_json::from_slice(&message).ok()?;
    Some(claims["credit"]["proof_sha256"].as_str()?.to_owned())
}

/// Start a proof for the sessions of one upload that are new, changed or not
/// signed yet, and drop proofs no session uses any more.
pub async fn record_proof(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    user_id: i64,
    batch_id: &str,
    episode_ids: &[i64],
) -> Result<(), sqlx::Error> {
    let sessions: Vec<Session> = sqlx::query_as(SESSIONS)
        .bind(episode_ids)
        .fetch_all(&mut **tx)
        .await?;
    let (changed, leaves): (Vec<i64>, Vec<String>) = sessions
        .iter()
        .filter(|session| matches!(session.status(), "unsigned" | "mismatch"))
        .map(|session| (session.id, sha256(&session.statement())))
        .unzip();
    if !changed.is_empty() {
        let proof_id: i64 = sqlx::query_scalar(
            "INSERT INTO credit_proofs (user_id, batch_id, leaves) VALUES ($1, $2, $3) RETURNING id",
        )
        .bind(user_id)
        .bind(batch_id)
        .bind(json!(leaves))
        .fetch_one(&mut **tx)
        .await?;
        sqlx::query("UPDATE productive_episodes SET credit_proof_id = $1 WHERE id = ANY($2)")
            .bind(proof_id)
            .bind(&changed)
            .execute(&mut **tx)
            .await?;
    }
    sqlx::query(
        "DELETE FROM credit_proofs p WHERE p.user_id = $1 \
         AND NOT EXISTS (SELECT 1 FROM productive_episodes e WHERE e.credit_proof_id = p.id)",
    )
    .bind(user_id)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

/// The part of the upload receipt that covers this batch's calculated time.
pub async fn claims(
    db: &sqlx::PgPool,
    user_id: i64,
    batch_id: &str,
) -> Result<Option<Value>, sqlx::Error> {
    let leaves: Option<sqlx::types::Json<Vec<String>>> =
        sqlx::query_scalar("SELECT leaves FROM credit_proofs WHERE user_id = $1 AND batch_id = $2")
            .bind(user_id)
            .bind(batch_id)
            .fetch_optional(db)
            .await?;
    Ok(leaves.map(|leaves| {
        json!({
            "rule": RULE,
            "sessions": leaves.0.len(),
            "proof_sha256": proof_digest(&leaves.0),
        })
    }))
}

pub async fn save_receipt(
    db: &sqlx::PgPool,
    user_id: i64,
    batch_id: &str,
    receipt: &Value,
) -> Result<(), sqlx::Error> {
    sqlx::query("UPDATE credit_proofs SET receipt = $3 WHERE user_id = $1 AND batch_id = $2")
        .bind(user_id)
        .bind(batch_id)
        .bind(receipt)
        .execute(db)
        .await?;
    Ok(())
}

/// Proof details for reviewers: one entry per session, and the proofs they use.
pub async fn review(
    db: &sqlx::PgPool,
    episode_ids: &[i64],
) -> Result<(HashMap<i64, Value>, Vec<Value>), sqlx::Error> {
    let sessions: Vec<Session> = sqlx::query_as(SESSIONS)
        .bind(episode_ids)
        .fetch_all(db)
        .await?;
    let mut seen = HashSet::new();
    let mut proofs = Vec::new();
    let mut details = HashMap::new();
    for session in &sessions {
        let calculated = session.source == "server";
        details.insert(
            session.id,
            json!({
                "status": session.status(),
                "statement": calculated.then(|| session.statement()),
                "timeline": session.timeline.as_ref().map(|timeline| &timeline.0),
                "proof_id": session.proof_id.filter(|_| calculated),
            }),
        );
        if let Some(id) = session.proof_id.filter(|id| calculated && seen.insert(*id)) {
            proofs.push(json!({
                "id": id,
                "leaves": session.leaves.as_ref().map(|leaves| &leaves.0),
                "receipt": session.receipt,
            }));
        }
    }
    Ok((details, proofs))
}

#[cfg(test)]
mod tests {
    use super::*;

    const CLAIMED: Seconds = Seconds {
        human: 18_000,
        agent: 0,
        credited: 18_000,
    };

    #[test]
    fn the_server_ignores_claimed_time_when_it_has_a_timeline() {
        // Prompt, agent for a minute, next prompt a minute later.
        let timeline = [(0, 0), (60_000, 3), (120_000, 0)];
        let run = |timeline, now, required| calculate(timeline, CLAIMED, 120_000, now, required);
        let expected = Seconds {
            human: 60,
            agent: 60,
            credited: 60,
        };
        assert_eq!(run(Some(&timeline[..]), 120_000, false), expected);
        assert_eq!(run(Some(&[][..]), 120_000, false), Seconds::default());
        // Older CLIs keep their total until timelines are required.
        assert_eq!(run(None, 120_000, false), CLAIMED);
        assert_eq!(run(None, 120_000, true), Seconds::default());
        // A session from the future waits.
        assert_eq!(
            run(Some(&timeline[..]), -FUTURE_SLACK_MS, false),
            Seconds::default()
        );
    }

    #[test]
    fn timelines_must_be_ordered_and_fit_their_session() {
        assert!(valid_timeline(&[(0, 0), (10, 3)], 100, 110));
        assert!(!valid_timeline(&[(0, 0), (11, 3)], 100, 110));
        assert!(!valid_timeline(&[(5, 0), (1, 0)], 100, 110));
        assert!(!valid_timeline(&[(0, 200)], 100, 110));
    }

    /// Needs an empty, disposable database in `HACKAI_TEST_DATABASE_URL`.
    #[tokio::test]
    #[ignore = "needs HACKAI_TEST_DATABASE_URL"]
    async fn proofs_cover_calculated_time_and_expose_later_edits()
    -> Result<(), Box<dyn std::error::Error>> {
        use base64::{Engine as _, engine::general_purpose::STANDARD};
        let db = sqlx::PgPool::connect(&std::env::var("HACKAI_TEST_DATABASE_URL")?).await?;
        sqlx::migrate!("./migrations").run(&db).await?;
        let name = uuid::Uuid::new_v4().to_string();
        let user: i64 = sqlx::query_scalar(
            "INSERT INTO users (username, auth_subject) VALUES ($1, $1) RETURNING id",
        )
        .bind(&name)
        .fetch_one(&db)
        .await?;
        let project: i64 = sqlx::query_scalar(
            "INSERT INTO projects (name, owner_id) VALUES ($1, $2) RETURNING id",
        )
        .bind(&name)
        .bind(user)
        .fetch_one(&db)
        .await?;
        let episode: i64 = sqlx::query_scalar(
            "INSERT INTO productive_episodes (user_id, project_id, session_key, started_at, \
               ended_at, attempts, signatures, files_touched, human_edit_seconds, \
               agent_edit_seconds, resolved, credited_seconds, evidence_ids, formula_version, \
               pre_init_candidate_credit_seconds, credit_source, credit_timeline) \
             VALUES ($1, $2, 's', to_timestamp(1000), to_timestamp(1120), 1, '[]', '[]', 60, 60, \
               FALSE, 60, '[]', 4, 60, 'server', '[[0,0],[60000,3],[120000,0]]') RETURNING id",
        )
        .bind(user)
        .bind(project)
        .fetch_one(&db)
        .await?;
        let status = async || -> Result<Value, sqlx::Error> {
            Ok(review(&db, &[episode]).await?.0[&episode]["status"].clone())
        };
        let record = async |batch: &str| -> Result<(), sqlx::Error> {
            let mut tx = db.begin().await?;
            record_proof(&mut tx, user, batch, &[episode]).await?;
            tx.commit().await
        };

        record("one").await?;
        assert_eq!(status().await?, "unsigned");
        let credit = claims(&db, user, "one").await?.ok_or("no claims")?;
        let message = STANDARD.encode(json!({ "credit": credit }).to_string());
        save_receipt(&db, user, "one", &json!({ "message_base64": message })).await?;
        assert_eq!(status().await?, "signed");

        // An unchanged session keeps its proof.
        record("two").await?;
        assert!(claims(&db, user, "two").await?.is_none());
        assert_eq!(status().await?, "signed");

        // An admin decision on backfilled time does not break it.
        sqlx::query("UPDATE productive_episodes SET credited_seconds = 0 WHERE id = $1")
            .bind(episode)
            .execute(&db)
            .await?;
        assert_eq!(status().await?, "signed");

        // Editing the calculated hours does.
        sqlx::query("UPDATE productive_episodes SET human_edit_seconds = 9000 WHERE id = $1")
            .bind(episode)
            .execute(&db)
            .await?;
        assert_eq!(status().await?, "mismatch");

        // The next upload signs it again and drops the old proof.
        record("three").await?;
        assert_eq!(status().await?, "unsigned");
        assert!(claims(&db, user, "one").await?.is_none());
        Ok(())
    }
}
