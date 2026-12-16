#![forbid(unsafe_code)]

use super::harnesses::harness_label;
use axum::{
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::Json,
};
use serde::Deserialize;
use serde::Serialize;
use sqlx::Row;
use std::collections::HashMap;

use crate::{AppState, get_user_id};

#[derive(Serialize)]
pub struct EpisodeSummary {
    pub session_group: Option<String>,
    pub id: String,
    pub harness: Option<String>,
    pub project_name: Option<String>,
    pub session_titles: Vec<String>,
    pub started_at: String,
    pub ended_at: String,
    pub duration: i64,
    pub human_seconds: i64,
    pub agent_seconds: i64,
    pub credited_seconds: i64,
    pub pre_init_review_status: String,
    pub pending_review_seconds: i64,
    pub activity_seconds: Option<serde_json::Value>,
    pub resolved: bool,
    pub attempts: i32,
    pub pesdo_score_permille: Option<i32>,
}

/// Owner-facing view: intentionally framed as practical next steps rather
/// than exposing behavioural labels or an internal user profile.
#[derive(Serialize)]
pub struct SessionImprovement {
    pub session_id: String,
    pub project_name: Option<String>,
    pub session_titles: Vec<String>,
    pub started_at: String,
    pub ended_at: String,
    pub agent_name: String,
    pub primary_language: Option<String>,
    pub pesdo_score_permille: Option<i32>,
    pub pesdo_delta: Option<i32>,
    pub human_seconds: i64,
    pub agent_seconds: i64,
    pub credited_seconds: i64,
    pub pre_init_review_status: String,
    pub pending_review_seconds: i64,
    pub activity_seconds: Option<serde_json::Value>,
    pub resolved: bool,
    pub turns: Vec<ImprovementTurn>,
    pub project_feedback: Vec<ProjectFeedback>,
    pub session_blocks: Vec<SessionBlock>,
}

#[derive(Serialize, sqlx::FromRow)]
pub struct SessionBlock {
    pub id: String,
    pub started_at: String,
}

#[derive(Serialize)]
pub struct ProjectFeedback {
    pub feedback: String,
    pub label: Option<String>,
    pub recorded_at: String,
}

#[derive(Serialize)]
pub struct ImprovementTurn {
    pub turn: i32,
    pub user_summary: String,
    pub agent_summary: String,
    pub impact: &'static str,
    pub next_step: &'static str,
    pub annotations: Vec<TurnAnnotation>,
}

#[derive(Clone, Serialize)]
pub struct TurnAnnotation {
    pub kind: String,
    pub label: Option<String>,
    pub note: Option<String>,
    pub recorded_at: Option<String>,
    pub applied: bool,
}

#[derive(Deserialize)]
pub struct EpisodesQuery {
    offset: Option<i64>,
    limit: Option<i64>,
    grouped: Option<bool>,
    q: Option<String>,
}

pub async fn episodes_list(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(query): Query<EpisodesQuery>,
) -> Result<Json<Vec<EpisodeSummary>>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id = get_user_id(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let rows = sqlx::query(
        "WITH owned AS (
            SELECT e.*, p.name AS project_name, s.session_id,
                   CASE WHEN $4 THEN s.session_id ELSE e.id END AS page_key
            FROM productive_episodes e
            JOIN productive_episode_sessions s ON s.episode_id = e.id AND s.user_id = $1
            LEFT JOIN projects p ON p.id = e.project_id
            WHERE e.user_id = $1
         ), page AS (
            SELECT page_key, MAX(started_at) AS latest, MAX(id) AS last_id
            FROM owned
            GROUP BY page_key
            HAVING $5 = '' OR bool_or(
                strpos(lower(concat_ws(' ', project_name, harness, array_to_string(session_titles, ' '),
                    CASE WHEN pre_init_review_status = 'pending' THEN 'awaiting review'
                         WHEN resolved THEN 'resolved' ELSE 'needs review' END)), lower($5)) > 0)
            ORDER BY latest DESC, last_id DESC LIMIT $2 OFFSET $3
         )
         SELECT e.id, e.harness, e.project_name, e.session_titles,
                CASE WHEN e.session_group IS NOT NULL THEN 'session:' || e.session_id END AS session_group, \
                to_char(e.started_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS started_at, \
                to_char(e.ended_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS ended_at, \
                EXTRACT(EPOCH FROM (e.ended_at - e.started_at))::BIGINT AS duration, \
                attempts, resolved, \
                credited_seconds, pre_init_review_status, pre_init_candidate_credit_seconds, \
                human_edit_seconds, agent_edit_seconds, pesdo_score_permille, activity_seconds \
         FROM owned e JOIN page p ON p.page_key = e.page_key
         ORDER BY p.latest DESC, p.last_id DESC, e.started_at DESC, e.id DESC",
    )
    .bind(user_id)
    .bind(query.limit.unwrap_or(20).clamp(1, if query.grouped == Some(true) { 51 } else { 50 }))
    .bind(query.offset.unwrap_or(0).max(0))
    .bind(query.grouped.unwrap_or(false))
    .bind(query.q.as_deref().unwrap_or("").trim().chars().take(120).collect::<String>())
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let mut episodes = Vec::with_capacity(rows.len());
    for row in rows {
        episodes.push(EpisodeSummary {
            session_group: row
                .try_get("session_group")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            session_titles: row
                .try_get("session_titles")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            harness: row
                .try_get::<Option<String>, _>("harness")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                .as_deref()
                .map(harness_label)
                .map(str::to_owned),
            project_name: row
                .try_get("project_name")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            id: row
                .try_get::<i64, _>("id")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
                .to_string(),
            started_at: row
                .try_get("started_at")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            ended_at: row
                .try_get("ended_at")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            duration: row
                .try_get("duration")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            human_seconds: row
                .try_get("human_edit_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            agent_seconds: row
                .try_get("agent_edit_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            credited_seconds: row
                .try_get("credited_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            pre_init_review_status: row
                .try_get("pre_init_review_status")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            pending_review_seconds: row
                .try_get("pre_init_candidate_credit_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            activity_seconds: row
                .try_get("activity_seconds")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            resolved: row
                .try_get("resolved")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            attempts: row
                .try_get("attempts")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            pesdo_score_permille: row
                .try_get("pesdo_score_permille")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        });
    }
    Ok(Json(episodes))
}

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new()
        .route("/api/v1/episodes", axum::routing::get(episodes_list))
        .route(
            "/api/v1/episodes/{id}/improvement",
            axum::routing::get(session_improvement),
        )
}

async fn session_improvement(
    State(state): State<AppState>,
    headers: HeaderMap,
    Path(id): Path<i64>,
) -> Result<Json<SessionImprovement>, StatusCode> {
    let sub = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id = get_user_id(&state.db, &sub)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let owned = sqlx::query(
        "SELECT e.project_id, p.name AS project_name, e.session_titles,
                to_char(e.started_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS started_at,
                to_char(e.ended_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS ended_at,
                e.pesdo_score_permille, e.harness,
                e.human_edit_seconds, e.agent_edit_seconds, e.credited_seconds, e.resolved, e.activity_seconds,
                e.pre_init_review_status, e.pre_init_candidate_credit_seconds,
                (SELECT h.language FROM heartbeats h
                 WHERE h.user_id = e.user_id AND h.project_id = e.project_id
                   AND h.created_at >= e.started_at AND h.created_at <= e.ended_at
                   AND NULLIF(trim(h.language), '') IS NOT NULL
                 GROUP BY h.language ORDER BY COUNT(*) DESC, h.language ASC LIMIT 1) AS primary_language
         FROM productive_episodes e LEFT JOIN projects p ON p.id = e.project_id
         WHERE e.id = $1 AND e.user_id = $2",
    )
    .bind(id)
    .bind(user_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let owned = owned.ok_or(StatusCode::NOT_FOUND)?;
    let project_id: i64 = owned
        .try_get("project_id")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let session_blocks = sqlx::query_as::<_, SessionBlock>(
        "SELECT e.id::TEXT AS id,
                to_char(e.started_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"') AS started_at
         FROM productive_episode_sessions s JOIN productive_episodes e ON e.id = s.episode_id
         WHERE s.user_id = $1 AND s.session_id = (
             SELECT session_id FROM productive_episode_sessions WHERE user_id = $1 AND episode_id = $2)
         ORDER BY e.started_at, e.id",
    )
    .bind(user_id)
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    // Legacy feedback without event IDs cannot be attributed to a turn. Keep it
    // available on the session page as project context, explicitly unlinked.
    let feedback_rows = sqlx::query(
        "SELECT feedback, annotation_label,
                to_char(recorded_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.MS\"Z\"') AS recorded_at
         FROM user_feedback
         WHERE user_id = $1 AND project_id = $2 AND cardinality(annotation_events) = 0
         ORDER BY recorded_at DESC, id DESC LIMIT 10",
    )
    .bind(user_id)
    .bind(project_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let project_feedback = feedback_rows
        .into_iter()
        .map(|row| {
            Ok(ProjectFeedback {
                feedback: row
                    .try_get("feedback")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                label: row
                    .try_get("annotation_label")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                recorded_at: row
                    .try_get("recorded_at")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            })
        })
        .collect::<Result<Vec<_>, StatusCode>>()?;
    let pesdo_score_permille: Option<i32> = owned
        .try_get("pesdo_score_permille")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let harness: Option<String> = owned
        .try_get("harness")
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let prior_score: Option<i32> = sqlx::query_scalar(
        "SELECT pesdo_score_permille FROM productive_episodes \
         WHERE user_id = $1 AND project_id = $2 \
         AND started_at < (SELECT started_at FROM productive_episodes WHERE id = $3) \
         AND pesdo_score_permille IS NOT NULL ORDER BY started_at DESC LIMIT 1",
    )
    .bind(user_id)
    .bind(project_id)
    .bind(id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
    .flatten();

    let rows = sqlx::query(
        "SELECT turn_index, event_id, user_act, fullcaps, new_information, answers_question, agent_state, verification, files_changed_bucket, tool_errors \
         FROM derived_session_transcript_turns WHERE episode_id = $1 ORDER BY turn_index ASC",
    )
    .bind(id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let event_ids = rows
        .iter()
        .filter_map(|row| row.try_get::<String, _>("event_id").ok())
        .collect::<Vec<_>>();
    let event_id_set = event_ids
        .iter()
        .cloned()
        .collect::<std::collections::HashSet<_>>();
    let mut annotations_by_event: HashMap<String, Vec<TurnAnnotation>> = HashMap::new();
    if !event_ids.is_empty() {
        let advisory_rows = sqlx::query(
            "SELECT label, evidence, applied, to_char(created_at, 'YYYY-MM-DD\"T\"HH24:MI:SSOF') AS recorded_at
             FROM annotations
             WHERE user_id = $1 AND project_id = $2
               AND session_key = (SELECT session_key FROM productive_episodes WHERE id = $3)
             ORDER BY created_at ASC, id ASC",
        )
        .bind(user_id)
        .bind(project_id)
        .bind(id)
        .fetch_all(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        for row in advisory_rows {
            let label: String = row
                .try_get("label")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            let evidence: String = row
                .try_get("evidence")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            let event_ids = serde_json::from_str::<Vec<String>>(&evidence).unwrap_or_default();
            let annotation = TurnAnnotation {
                kind: "advisory".to_owned(),
                label: Some(label),
                note: None,
                recorded_at: row
                    .try_get("recorded_at")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                applied: row
                    .try_get("applied")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
            };
            for event_id in event_ids {
                if event_id_set.contains(&event_id) {
                    annotations_by_event
                        .entry(event_id)
                        .or_default()
                        .push(annotation.clone());
                }
            }
        }
        let annotation_rows = sqlx::query(
            "SELECT feedback, annotation_label, to_char(recorded_at, 'YYYY-MM-DD\"T\"HH24:MI:SSOF') AS recorded_at, annotation_events
             FROM user_feedback
             WHERE user_id = $1 AND project_id = $2 AND annotation_events && $3::TEXT[]
             ORDER BY recorded_at ASC, id ASC",
        )
        .bind(user_id)
        .bind(project_id)
        .bind(&event_ids)
        .fetch_all(&state.db)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        for row in annotation_rows {
            let annotation = TurnAnnotation {
                kind: "feedback".to_owned(),
                note: Some(
                    row.try_get("feedback")
                        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                ),
                label: row
                    .try_get("annotation_label")
                    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                recorded_at: Some(
                    row.try_get("recorded_at")
                        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
                ),
                applied: false,
            };
            let annotation_event_ids: Vec<String> = row
                .try_get("annotation_events")
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
            for event_id in annotation_event_ids {
                if event_id_set.contains(&event_id) {
                    annotations_by_event
                        .entry(event_id)
                        .or_default()
                        .push(annotation.clone());
                }
            }
        }
    }
    let turns = rows
        .into_iter()
        .map(|row| {
            let event_id: String = row.try_get("event_id").unwrap_or_default();
            let new_information = transcript_label(
                row.try_get::<i16, _>("new_information").unwrap_or_default(),
                hackai_schema::transcript_code::decode_new_information,
            );
            let user_act = transcript_label(
                row.try_get::<i16, _>("user_act").unwrap_or_default(),
                hackai_schema::transcript_code::decode_user_act,
            );
            let fullcaps: bool = row.try_get("fullcaps").unwrap_or(false);
            let answers_question: bool = row.try_get("answers_question").unwrap_or(false);
            let agent_state = transcript_label(
                row.try_get::<i16, _>("agent_state").unwrap_or_default(),
                hackai_schema::transcript_code::decode_agent_state,
            );
            let verification = transcript_label(
                row.try_get::<i16, _>("verification").unwrap_or_default(),
                hackai_schema::transcript_code::decode_verification,
            );
            let (impact, next_step) = improvement_copy(
                &new_information,
                answers_question,
                &agent_state,
                &verification,
            );
            ImprovementTurn {
                turn: row.try_get::<i32, _>("turn_index").unwrap_or(0) + 1,
                annotations: annotations_by_event.remove(&event_id).unwrap_or_default(),
                user_summary: user_copy(&user_act, fullcaps, &new_information),
                agent_summary: agent_copy(
                    &agent_state,
                    &verification,
                    row.try_get::<i16, _>("files_changed_bucket")
                        .unwrap_or_default(),
                    row.try_get::<i16, _>("tool_errors").unwrap_or_default(),
                ),
                impact,
                next_step,
            }
        })
        .collect();
    Ok(Json(SessionImprovement {
        session_id: id.to_string(),
        project_name: owned
            .try_get("project_name")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        session_titles: owned
            .try_get("session_titles")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        started_at: owned
            .try_get("started_at")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ended_at: owned
            .try_get("ended_at")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        agent_name: harness
            .as_deref()
            .map(harness_label)
            .unwrap_or("Your coding agent")
            .to_owned(),
        primary_language: owned
            .try_get("primary_language")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        pesdo_score_permille,
        pesdo_delta: pesdo_score_permille
            .zip(prior_score)
            .map(|(current, prior)| current - prior),
        human_seconds: owned
            .try_get("human_edit_seconds")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        agent_seconds: owned
            .try_get("agent_edit_seconds")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        credited_seconds: owned
            .try_get("credited_seconds")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        pre_init_review_status: owned
            .try_get("pre_init_review_status")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        pending_review_seconds: owned
            .try_get("pre_init_candidate_credit_seconds")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        activity_seconds: owned
            .try_get("activity_seconds")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        resolved: owned
            .try_get("resolved")
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        turns,
        project_feedback,
        session_blocks,
    }))
}

fn transcript_label(code: i16, decode: fn(u8) -> Option<&'static str>) -> String {
    u8::try_from(code)
        .ok()
        .and_then(decode)
        .unwrap_or("unknown")
        .to_owned()
}

fn user_copy(user_act: &str, fullcaps: bool, new_information: &str) -> String {
    let mut action = if fullcaps && new_information != "high" {
        "You made an urgent request".to_owned()
    } else {
        match user_act {
            "specify" => "You described a feature or requirement".to_owned(),
            "report_failure" => "You showed the agent something that failed".to_owned(),
            "steer" => "You redirected how the feature should work".to_owned(),
            "decide" => "You made a decision about the implementation".to_owned(),
            "approve" => "You reviewed the change and asked to continue".to_owned(),
            "ask_to_understand" => "You asked how the change works".to_owned(),
            "nudge" => "You asked the agent to continue or try again".to_owned(),
            "reject_or_revert" => "You rejected a change or asked to undo it".to_owned(),
            "interrupt" => "You stopped the current work".to_owned(),
            "meta" => "You clarified how you wanted the work handled".to_owned(),
            _ => "You added a request to the session".to_owned(),
        }
    };
    action.push('.');
    let context = match new_information {
        "high" => Some(" The request included detailed context."),
        "medium" => Some(" The request included some context."),
        "low" => Some(" The request included a little context."),
        _ => None,
    };
    if let Some(context) = context {
        action.push_str(context);
    }
    action
}

fn agent_copy(agent_state: &str, verification: &str, writes: i16, errors: i16) -> String {
    if verification == "green" {
        return "The agent made a change, and a recorded check passed.".to_owned();
    }
    if verification == "red" || agent_state == "edited_red" {
        return "The agent made a change, but a recorded check still failed.".to_owned();
    }
    let action = match agent_state {
        "awaiting_response" => "No agent response has been recorded yet.",
        "planned" => "The agent planned how to build the requested change.",
        "explained" => "The agent explained the requested change or its result.",
        "looping" => "The agent repeated an approach without making progress.",
        "tool_error" => "The agent hit a tool error while working on the change.",
        "blocked" => "The agent needed more information before it could build the change.",
        "edited_green" => {
            "The agent built or updated the requested change; no check result was recorded."
        }
        "edited_unverified" => "The agent edited the project, but the change was not verified.",
        "claimed_done_unverified" => "The agent said the work was done, but no check was recorded.",
        "edited_red" => "The agent made a change, but the check still failed.",
        _ => "The agent continued working on the request; no verification was recorded.",
    };
    let files = match writes {
        1 => " Recorded edits touched one file.",
        2..=3 => " Recorded edits touched two or three files.",
        4.. => " Recorded edits touched four or more files.",
        _ => "",
    };
    let error_note = if errors > 0 {
        " A tool error was also recorded."
    } else {
        ""
    };
    format!("{action}{files}{error_note}")
}

fn improvement_copy(
    new_information: &str,
    answers_question: bool,
    agent_state: &str,
    verification: &str,
) -> (&'static str, &'static str) {
    if verification == "red" || agent_state == "edited_red" {
        return (
            "The change still has a failing check.",
            "Fix the reported failure, then rerun the check.",
        );
    }
    if agent_state == "looping" || agent_state == "tool_error" {
        return (
            "The agent hit a tool error or repeated an approach without progress.",
            "Use the latest error to choose the next debugging step.",
        );
    }
    if verification == "green" {
        return (
            "The change passed a recorded check.",
            "Keep the check result with the change so progress stays verifiable.",
        );
    }
    if new_information == "high" || answers_question {
        return (
            "Your request or clarification gave the agent useful context for the change.",
            "Add a concrete example or expected result if the implementation needs more detail.",
        );
    }
    (
        "The session moved forward, but this change has no recorded check yet.",
        "Run a relevant check or say what still needs to change.",
    )
}
