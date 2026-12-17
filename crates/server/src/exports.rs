#![forbid(unsafe_code)]

use axum::{
    extract::State,
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
    routing::get,
};
use serde_json::Value;

use crate::{AppState, get_user_id};

macro_rules! json_rows {
    ($state:expr, $sql:literal, $user_id:expr) => {
        sqlx::query_scalar::<_, Value>(concat!(
            "SELECT COALESCE(jsonb_agg(to_jsonb(export_row)), '[]'::jsonb) FROM (",
            $sql,
            ") export_row"
        ))
        .bind($user_id)
        .fetch_one(&$state.db)
    };
}

pub fn routes() -> axum::Router<AppState> {
    axum::Router::new().route("/api/v1/me/data-export.tar", get(download_export))
}

async fn download_export(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let subject = crate::auth::extract_current_user(&state.auth, &state.db, &headers)
        .await
        .ok_or(StatusCode::UNAUTHORIZED)?;
    let user_id = get_user_id(&state.db, &subject)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    let data = vec![
        (
            "profile.json",
            sqlx::query_scalar::<_, Value>(
                "SELECT jsonb_build_object('id', id, 'username', username, 'display_name', display_name, \
                 'avatar_url', avatar_url, 'country_code', country_code, 'profile_public', profile_public, \
                 'leaderboard_opt_out', leaderboard_opt_out, 'created_at', created_at) FROM users WHERE id = $1",
            )
            .bind(user_id)
            .fetch_one(&state.db)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ),
        (
            "projects.json",
            json_rows!(&state, "SELECT p.id, p.name, p.private, p.tracking_initialized_at, r.remote_owner, r.remote_name, r.public AS repository_public FROM projects p LEFT JOIN repositories r ON r.project_id = p.id WHERE p.owner_id = $1 AND p.deleted_at IS NULL ORDER BY p.id", user_id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ),
        (
            "sessions.json",
            json_rows!(&state, "SELECT e.id, e.project_id, p.name AS project_name, e.session_key, e.session_titles, e.harness, e.started_at, e.ended_at, e.attempts, e.resolved, e.human_edit_seconds, e.agent_edit_seconds, e.credited_seconds, e.credit_source, e.overlap_seconds, e.credit_timeline, e.activity_seconds, e.formula_version, e.outcome_factor_permille, e.pesdo_score_permille, e.snapshot_at_ms FROM productive_episodes e JOIN projects p ON p.id = e.project_id WHERE e.user_id = $1 ORDER BY e.started_at, e.id", user_id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ),
        (
            "derived_turns.json",
            json_rows!(&state, "SELECT t.episode_id, t.turn_index, CASE t.user_act WHEN 0 THEN 'specify' WHEN 1 THEN 'nudge' WHEN 2 THEN 'report_failure' WHEN 3 THEN 'steer' WHEN 4 THEN 'decide' WHEN 5 THEN 'approve' WHEN 6 THEN 'reject_or_revert' WHEN 7 THEN 'interrupt' WHEN 8 THEN 'ask_to_understand' WHEN 9 THEN 'meta' WHEN 10 THEN 'prompt' END AS user_act, t.act_confidence_permille, CASE t.new_information WHEN 0 THEN 'none' WHEN 1 THEN 'low' WHEN 2 THEN 'medium' WHEN 3 THEN 'high' END AS new_information, t.prompt_length_bucket, t.fullcaps, t.answers_question, CASE t.agent_state WHEN 0 THEN 'awaiting_response' WHEN 1 THEN 'asked' WHEN 2 THEN 'planned' WHEN 3 THEN 'explained' WHEN 4 THEN 'edited_green' WHEN 5 THEN 'edited_red' WHEN 6 THEN 'edited_unverified' WHEN 7 THEN 'claimed_done_unverified' WHEN 8 THEN 'tool_error' WHEN 9 THEN 'blocked' WHEN 10 THEN 'looping' END AS agent_state, CASE t.verification WHEN 0 THEN 'green' WHEN 1 THEN 'red' WHEN 2 THEN 'unverified' WHEN 3 THEN 'not_applicable' END AS verification, t.files_changed_bucket, t.tool_errors, t.reason_codes FROM derived_session_transcript_turns t JOIN productive_episodes e ON e.id = t.episode_id WHERE e.user_id = $1 ORDER BY t.episode_id, t.turn_index", user_id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ),
        (
            "annotations.json",
            json_rows!(&state, "SELECT session_key, label, evidence, created_at, applied, discount_permille FROM annotations WHERE user_id = $1 ORDER BY created_at, id", user_id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ),
        (
            "feedback.json",
            json_rows!(&state, "SELECT f.project_id, p.name AS project_name, f.recorded_at, f.feedback, f.annotation_label FROM user_feedback f JOIN projects p ON p.id = f.project_id WHERE f.user_id = $1 ORDER BY f.recorded_at, f.id", user_id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ),
        (
            "prompt-metrics.json",
            json_rows!(&state, "SELECT m.project_id, p.name AS project_name, m.day_start, m.prompt_count, m.proficiency_sum_permille, m.slop_sum_permille FROM prompt_metrics m JOIN projects p ON p.id = m.project_id WHERE m.user_id = $1 ORDER BY m.day_start, m.project_id", user_id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ),
        (
            "prompt-signals.json",
            json_rows!(&state, "SELECT project_id, harness, session_id, occurred_at, pasted_environment_hint, tampered_request, signals FROM prompt_events WHERE user_id = $1 ORDER BY occurred_at, id", user_id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ),
        (
            "harness-events.json",
            json_rows!(&state, "SELECT project_id, harness, event, occurred_at, tool_category, outcome FROM harness_events WHERE user_id = $1 ORDER BY occurred_at, id", user_id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ),
        (
            "token-usage.json",
            json_rows!(&state, "SELECT project_id, SUM(input_tokens)::BIGINT AS input_tokens, SUM(output_tokens)::BIGINT AS output_tokens FROM session_token_usage WHERE user_id = $1 GROUP BY project_id ORDER BY project_id", user_id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ),
        (
            "heartbeat-activity.json",
            json_rows!(&state, "SELECT project_id, date_trunc('day', created_at) AS day, category, language, editor, source_type, is_write, COUNT(*)::BIGINT AS samples, SUM(time)::DOUBLE PRECISION AS tracked_time, SUM(COALESCE(ai_prompt_length, 0))::BIGINT AS prompt_characters, SUM(COALESCE(ai_line_changes, 0))::BIGINT AS agent_line_changes, SUM(COALESCE(human_line_changes, 0))::BIGINT AS human_line_changes FROM heartbeats WHERE user_id = $1 GROUP BY project_id, date_trunc('day', created_at), category, language, editor, source_type, is_write ORDER BY day, project_id", user_id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ),
        (
            "daily-rollups.json",
            json_rows!(&state, "SELECT project_id, day, credited_seconds, human_seconds, agent_seconds, struggle_episodes FROM rollups WHERE user_id = $1 ORDER BY day, project_id NULLS FIRST", user_id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ),
        (
            "git-observations.json",
            json_rows!(&state, "SELECT c.sha, c.repository_id, c.pushed_at, c.tree_hash FROM commits c WHERE c.user_id = $1 ORDER BY c.pushed_at NULLS LAST, c.sha", user_id).await.map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?,
        ),
    ];

    let sessions = &data
        .iter()
        .find(|(name, _)| *name == "sessions.json")
        .map(|(_, value)| value)
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
    let report = make_report(sessions);
    let mut archive = Vec::new();
    append_tar_entry(&mut archive, "report.html", report.as_bytes())?;
    append_tar_entry(
        &mut archive,
        "README.txt",
        b"HackAI personal data export\n\nreport.html is a self-contained summary. data/*.json contains the account data and derived signals used by HackAI dashboards and reviews. Raw prompts, model replies, tool output, and source code are not collected by this export service. API credentials and private authentication data are excluded.\n",
    )?;
    for (name, value) in data {
        let bytes =
            serde_json::to_vec_pretty(&value).map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
        append_tar_entry(&mut archive, &format!("data/{name}"), &bytes)?;
    }
    archive.resize(archive.len() + 1024, 0);
    Ok((
        [
            (header::CONTENT_TYPE, "application/x-tar"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=hackai-data-export.tar",
            ),
            (header::CACHE_CONTROL, "private, no-store"),
        ],
        archive,
    )
        .into_response())
}

fn make_report(sessions: &Value) -> String {
    let rows = sessions.as_array().map(Vec::as_slice).unwrap_or_default();
    let total_human: i64 = rows
        .iter()
        .filter_map(|row| row["human_edit_seconds"].as_i64())
        .sum();
    let total_credited: i64 = rows
        .iter()
        .filter_map(|row| row["credited_seconds"].as_i64())
        .sum();
    let total_agent: i64 = rows
        .iter()
        .filter_map(|row| row["agent_edit_seconds"].as_i64())
        .sum();
    let mut body = String::new();
    for row in rows {
        body.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
            escape_html(row["project_name"].as_str().unwrap_or("Project")),
            escape_html(row["harness"].as_str().unwrap_or("Unknown")),
            escape_html(row["started_at"].as_str().unwrap_or("")),
            format_duration(row["credited_seconds"].as_i64().unwrap_or_default()),
            format_duration(row["human_edit_seconds"].as_i64().unwrap_or_default()),
        ));
    }
    format!(
        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>HackAI data export</title><style>body{{font:15px system-ui,sans-serif;max-width:1000px;margin:40px auto;padding:0 20px;background:#101010;color:#eee}}h1{{font-size:32px}}.stats{{display:flex;gap:24px;flex-wrap:wrap;margin:24px 0}}.stats div,table{{background:#1b1b1b;border:1px solid #333;border-radius:10px;padding:14px}}table{{width:100%;border-collapse:collapse}}td,th{{padding:10px;text-align:left;border-bottom:1px solid #333}}small{{color:#aaa}}</style><h1>HackAI activity export</h1><p>A readable summary of the data in this archive.</p><div class=\"stats\"><div><small>Sessions</small><h2>{}</h2></div><div><small>Credited human time</small><h2>{}</h2></div><div><small>Recorded human activity</small><h2>{}</h2></div><div><small>Estimated agent runtime</small><h2>{}</h2></div></div><table><thead><tr><th>Project</th><th>Harness</th><th>Started</th><th>Credited</th><th>Human activity</th></tr></thead><tbody>{}</tbody></table><p><small>Credits include human time only. Machine-readable source data is in the data directory.</small></p></html>",
        rows.len(),
        format_duration(total_credited),
        format_duration(total_human),
        format_duration(total_agent),
        body
    )
}

fn escape_html(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn format_duration(seconds: i64) -> String {
    format!(
        "{}h {:02}m",
        seconds.max(0) / 3600,
        (seconds.max(0) % 3600) / 60
    )
}

fn append_tar_entry(archive: &mut Vec<u8>, path: &str, contents: &[u8]) -> Result<(), StatusCode> {
    if path.len() > 100 || contents.len() > 8_589_934_591 {
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }
    let mut header = [0_u8; 512];
    write_tar_text(&mut header[0..100], path)?;
    write_tar_octal(&mut header[100..108], 0o644)?;
    write_tar_octal(&mut header[108..116], 0)?;
    write_tar_octal(&mut header[116..124], 0)?;
    write_tar_octal(&mut header[124..136], contents.len() as u64)?;
    write_tar_octal(&mut header[136..148], 0)?;
    header[148..156].fill(b' ');
    header[156] = b'0';
    write_tar_text(&mut header[257..263], "ustar")?;
    write_tar_text(&mut header[263..265], "00")?;
    let checksum: u64 = header.iter().map(|byte| u64::from(*byte)).sum();
    let checksum_text = format!("{checksum:06o}\0 ");
    write_tar_text(&mut header[148..156], &checksum_text)?;
    archive.extend_from_slice(&header);
    archive.extend_from_slice(contents);
    let padding = (512 - contents.len() % 512) % 512;
    archive.resize(archive.len() + padding, 0);
    Ok(())
}

fn write_tar_text(target: &mut [u8], text: &str) -> Result<(), StatusCode> {
    if text.len() > target.len() {
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }
    target[..text.len()].copy_from_slice(text.as_bytes());
    Ok(())
}

fn write_tar_octal(target: &mut [u8], value: u64) -> Result<(), StatusCode> {
    let digits = format!("{value:o}");
    if digits.len() + 1 > target.len() {
        return Err(StatusCode::INTERNAL_SERVER_ERROR);
    }
    target.fill(b'0');
    let offset = target.len() - digits.len() - 1;
    target[offset..offset + digits.len()].copy_from_slice(digits.as_bytes());
    target[target.len() - 1] = 0;
    Ok(())
}
