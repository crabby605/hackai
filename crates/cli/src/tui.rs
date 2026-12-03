//! Offline terminal dashboard for the locally-derived HackAI data.

use crate::{api, processor, state};
use crossterm::{
    event::{self, Event, KeyCode},
    execute,
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Terminal,
    backend::CrosstermBackend,
    layout::{Alignment, Constraint, Direction, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Cell, Paragraph, Row, Table, Wrap},
};
use serde_json::Value;
use std::{io, path::Path, time::Duration};

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        if let Err(error) = execute!(io::stdout(), EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(error);
        }
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen);
    }
}

pub fn run(repo: &Path, online: bool) -> io::Result<()> {
    let root = state::root(repo)?;
    let _guard = TerminalGuard::enter()?;
    let backend = CrosstermBackend::new(io::stdout());
    let mut terminal = Terminal::new(backend)?;
    let mut data = DashboardData::load(&root, online)?;
    let mut selected = 0_usize;
    let mut details_open = false;
    let mut detail_scroll = 0_u16;

    loop {
        terminal.draw(|frame| render(frame, &data, selected, details_open, detail_scroll))?;
        if !event::poll(Duration::from_millis(250))? {
            continue;
        }
        if let Event::Key(key) = event::read()? {
            match key.code {
                KeyCode::Char('q') => break,
                KeyCode::Esc | KeyCode::Left => details_open = false,
                KeyCode::Enter | KeyCode::Right => {
                    if !details_open {
                        detail_scroll = 0;
                    }
                    details_open = true;
                }
                KeyCode::Up | KeyCode::Char('k') if details_open => {
                    detail_scroll = detail_scroll.saturating_sub(1);
                }
                KeyCode::Down | KeyCode::Char('j') if details_open => {
                    if let Some(episode) = data.output.episodes.iter().rev().nth(selected) {
                        let limit = episode
                            .dialogue_turn_count
                            .saturating_mul(2)
                            .saturating_add(6);
                        detail_scroll = detail_scroll
                            .saturating_add(1)
                            .min(u16::try_from(limit).unwrap_or(u16::MAX));
                    }
                }
                KeyCode::Char('r') => data = DashboardData::load(&root, online)?,
                KeyCode::Up | KeyCode::Char('k') => selected = selected.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => {
                    selected = selected
                        .saturating_add(1)
                        .min(data.output.episodes.len().saturating_sub(1));
                }
                _ => {}
            }
        }
    }
    Ok(())
}

struct DashboardData {
    project: String,
    tracked: bool,
    authenticated: bool,
    output: processor::ProcessorOutput,
    server: ServerData,
    local_prompts: u64,
    local_tokens: Option<(u64, u64)>,
}

#[derive(Default)]
struct ServerData {
    status: String,
    projects: usize,
    sessions: usize,
    snapshot: Option<Value>,
}

impl DashboardData {
    fn load(root: &Path, online: bool) -> io::Result<Self> {
        let credentials = api::resolve_credentials(root);
        let authenticated = credentials.is_ok();
        let server = if online {
            match credentials {
                Ok((url, token)) => fetch_server_data(&url, &token),
                Err(error) => ServerData {
                    status: error.to_string(),
                    ..ServerData::default()
                },
            }
        } else {
            ServerData {
                status: "local data".to_owned(),
                ..ServerData::default()
            }
        };
        let usage = state::read_token_usage(root)?;
        let local_tokens = (!usage.is_empty()).then(|| {
            usage.iter().fold((0_u64, 0_u64), |(input, output), row| {
                (
                    input.saturating_add(row.input_tokens),
                    output.saturating_add(row.output_tokens),
                )
            })
        });
        Ok(Self {
            local_prompts: api::read_prompt_metrics(root)
                .iter()
                .filter_map(|row| row["prompt_count"].as_u64())
                .sum(),
            local_tokens,
            project: root
                .file_name()
                .and_then(|value| value.to_str())
                .unwrap_or("project")
                .to_owned(),
            tracked: state::state_dir(root).join("tracked").exists(),
            authenticated,
            output: processor::process(root)?,
            server,
        })
    }

    fn total_human_seconds(&self) -> u64 {
        self.output
            .episodes
            .iter()
            .map(|episode| episode.human_active_millis / 1_000)
            .sum()
    }

    fn total_agent_seconds(&self) -> u64 {
        self.output
            .episodes
            .iter()
            .map(|episode| episode.attended_agent_millis / 1_000)
            .sum()
    }

    fn average_score(&self) -> Option<i32> {
        // Tiny agent-only remnants are useful in a trace but should not
        // dominate the project headline. The summary is duration-weighted
        // across substantive collaboration sessions.
        let scored = self.output.episodes.iter().filter(|episode| {
            episode.dialogue_turn_count > 0 && episode.union_millis >= 5 * 60 * 1_000
        });
        let (weighted, duration) =
            scored.fold((0_u128, 0_u128), |(weighted, duration), episode| {
                (
                    weighted.saturating_add(
                        u128::from(episode.pesdo_score_permille) * u128::from(episode.union_millis),
                    ),
                    duration.saturating_add(u128::from(episode.union_millis)),
                )
            });
        (duration > 0).then(|| i32::try_from(weighted / duration).unwrap_or_default())
    }
}

fn fetch_server_data(server_url: &str, token: &str) -> ServerData {
    match api::api_request(server_url, token, "GET", "/api/v1/dashboard/snapshot", None) {
        Ok(snapshot) => {
            let projects = snapshot["projects"].as_array();
            ServerData {
                status: if snapshot["sync_status"] == "synced" {
                    "dashboard data loaded"
                } else {
                    "waiting for first dashboard sync"
                }
                .to_owned(),
                projects: projects.map_or(0, Vec::len),
                sessions: projects
                    .into_iter()
                    .flatten()
                    .filter_map(|project| project["episode_count"].as_u64())
                    .filter_map(|count| usize::try_from(count).ok())
                    .fold(0, usize::saturating_add),
                snapshot: Some(snapshot),
            }
        }
        Err(_) => ServerData {
            status: "server unavailable · local data shown".to_owned(),
            ..ServerData::default()
        },
    }
}

fn render_activity(frame: &mut ratatui::Frame, area: ratatui::layout::Rect, data: &DashboardData) {
    let snapshot = data.server.snapshot.as_ref();
    let title = if snapshot.is_some() {
        "Dashboard activity · all projects"
    } else {
        "Local activity · this project"
    };
    let prompts = snapshot.map_or(Some(data.local_prompts), |s| s["prompt_count"].as_u64());
    let tokens = match snapshot {
        Some(s) => s["input_tokens"].as_u64().zip(s["output_tokens"].as_u64()),
        None => data.local_tokens,
    };
    let calls = snapshot.and_then(|s| s["subagent_calls"].as_u64());
    let count = |value: Option<u64>| value.map_or_else(|| "—".to_owned(), |n| n.to_string());
    let tokens = tokens.map_or_else(
        || "—".to_owned(),
        |(input, output)| format!("{input} in / {output} out"),
    );
    let activity = [
        ("writing", Color::Green),
        ("reading", Color::Cyan),
        ("waiting", Color::Yellow),
    ];
    let seconds = activity.map(|(kind, _)| match snapshot {
        Some(s) => s["activity_seconds"][kind].as_u64().unwrap_or_default(),
        None => data
            .output
            .episodes
            .iter()
            .filter_map(|episode| episode.activity_seconds.get(kind).copied())
            .fold(0, u64::saturating_add),
    });
    let mut time = Vec::new();
    for ((kind, color), seconds) in activity.into_iter().zip(seconds) {
        time.push(Span::styled(
            format!(" {kind} {}  ", format_duration(seconds)),
            Style::default().fg(color),
        ));
    }
    let metrics = format!(
        " Prompts {}  ·  Tokens {tokens}  ·  Subagents {}",
        count(prompts),
        count(calls)
    );
    frame.render_widget(
        Paragraph::new(vec![Line::from(metrics), Line::from(time)])
            .block(Block::default().title(title).borders(Borders::ALL))
            .wrap(Wrap { trim: true }),
        area,
    );
}

fn render(
    frame: &mut ratatui::Frame,
    data: &DashboardData,
    selected: usize,
    details_open: bool,
    detail_scroll: u16,
) {
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .margin(1)
        .constraints([
            Constraint::Length(3),
            Constraint::Length(5),
            Constraint::Length(5),
            Constraint::Min(8),
            Constraint::Length(2),
        ])
        .split(frame.area());
    let sync = if data.authenticated {
        data.server.status.as_str()
    } else {
        "local only · run hackai login"
    };
    let banner = Line::from(vec![
        Span::styled("HackAI", Style::default().add_modifier(Modifier::BOLD)),
        Span::raw(format!("  {}  ·  {sync}", data.project)),
    ]);
    frame.render_widget(
        Paragraph::new(banner).block(Block::default().borders(Borders::ALL)),
        outer[0],
    );

    let stats = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(25),
            Constraint::Percentage(25),
            Constraint::Percentage(25),
            Constraint::Percentage(25),
        ])
        .split(outer[1]);
    stat_card(
        frame,
        stats[0],
        "Human time",
        &format_duration(data.total_human_seconds()),
        Color::Green,
    );
    stat_card(
        frame,
        stats[1],
        "Agent time",
        &format_duration(data.total_agent_seconds()),
        Color::Cyan,
    );
    stat_card(
        frame,
        stats[2],
        "Credited time",
        &format_duration(
            data.output
                .episodes
                .iter()
                .map(|episode| episode.credited_millis)
                .fold(0, u64::saturating_add)
                / 1_000,
        ),
        Color::Yellow,
    );
    let pesdo = data.average_score().map_or_else(
        || "—".to_owned(),
        |score| format!("{:.1}%", f64::from(score) / 10.0),
    );
    stat_card(frame, stats[3], "Hacker Score", &pesdo, Color::Magenta);

    render_activity(frame, outer[2], data);

    let content = if details_open {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(43), Constraint::Percentage(57)])
            .split(outer[3])
    } else {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(100), Constraint::Length(0)])
            .split(outer[3])
    };
    let first_visible = selected.saturating_sub(11);
    let visible_sessions = data
        .output
        .episodes
        .iter()
        .rev()
        .skip(first_visible)
        .take(12)
        .collect::<Vec<_>>();
    let rows = visible_sessions
        .iter()
        .copied()
        .enumerate()
        .map(|(index, episode)| {
            let outcome = if episode.resolved {
                "shipped"
            } else {
                "in progress"
            };
            Row::new([
                Cell::from(format_timestamp(episode.started_at_unix_ms)),
                Cell::from(episode.dialogue_turn_count.to_string()),
                Cell::from(format_duration(episode.human_active_millis / 1_000)),
                Cell::from(format_duration(episode.attended_agent_millis / 1_000)),
                Cell::from(format!(
                    "{:.1}%",
                    f64::from(episode.pesdo_score_permille) / 10.0
                )),
                Cell::from(outcome),
            ])
            .style(if index + first_visible == selected {
                Style::default().bg(Color::DarkGray).fg(Color::White)
            } else {
                Style::default()
            })
        });
    let header = Row::new(["Started", "Turns", "Human", "Agent", "Score", "Outcome"]).style(
        Style::default()
            .fg(Color::Magenta)
            .add_modifier(Modifier::BOLD),
    );
    let table = Table::new(
        rows,
        [
            Constraint::Length(12),
            Constraint::Length(6),
            Constraint::Length(9),
            Constraint::Length(9),
            Constraint::Length(9),
            Constraint::Min(12),
        ],
    )
    .header(header)
    .block(Block::default().title(" Sessions ").borders(Borders::ALL));
    frame.render_widget(table, content[0]);
    if details_open {
        render_session_detail(
            frame,
            content[1],
            visible_sessions
                .get(selected.saturating_sub(first_visible))
                .copied(),
            data,
            detail_scroll,
        );
    }

    let status = if data.tracked {
        "tracking"
    } else {
        "not tracked"
    };
    frame.render_widget(
        Paragraph::new(format!(" {status} · {} local events · {} dashboard projects · {} dashboard sessions · [↑/↓] select  [Enter] open  [Esc] close  [r] refresh  [q] quit", data.output.event_count, data.server.projects, data.server.sessions))
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true }),
        outer[4],
    );
}

fn render_session_detail(
    frame: &mut ratatui::Frame,
    area: ratatui::layout::Rect,
    episode: Option<&processor::EpisodeSummary>,
    data: &DashboardData,
    detail_scroll: u16,
) {
    let Some(episode) = episode else {
        frame.render_widget(
            Paragraph::new("No session selected.").block(
                Block::default()
                    .title(" Session details ")
                    .borders(Borders::ALL),
            ),
            area,
        );
        return;
    };
    let turns = data
        .output
        .dialogue_turns
        .iter()
        .filter(|turn| turn.episode_id == episode.episode_id)
        .collect::<Vec<_>>();
    let mut lines = vec![
        Line::from(vec![
            Span::styled("Hacker Score ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                format!("{:.1}%", f64::from(episode.pesdo_score_permille) / 10.0),
                Style::default()
                    .fg(Color::Magenta)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!("  ·  {} turns", episode.dialogue_turn_count)),
        ]),
        Line::from(format!(
            "Human {} · agent {} · credited {} · {}",
            format_millis(episode.human_active_millis),
            format_millis(episode.attended_agent_millis),
            format_millis(episode.credited_millis),
            if episode.resolved {
                "shipped"
            } else {
                "in progress"
            }
        )),
        Line::raw(""),
        Line::styled(
            "Dialogue trace · ↑/↓ scroll",
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        ),
    ];
    for turn in turns {
        lines.push(Line::from(vec![
            Span::styled("You: ", Style::default().fg(Color::Cyan)),
            Span::raw(crate::processor::user_turn_sentence(turn)),
        ]));
        lines.push(Line::styled(
            format!(
                "Agent: {}{} {}",
                crate::processor::agent_turn_sentence(turn),
                if turn.reason_codes.is_empty() {
                    String::new()
                } else {
                    format!(" Evidence: {}.", turn.reason_codes.join(", "))
                },
                crate::processor::latency_sentence(turn.latency_bucket)
            ),
            Style::default().fg(Color::DarkGray),
        ));
    }
    frame.render_widget(
        Paragraph::new(lines)
            .scroll((detail_scroll, 0))
            .wrap(Wrap { trim: true })
            .block(
                Block::default()
                    .title(" Session details ")
                    .borders(Borders::ALL),
            ),
        area,
    );
}

fn stat_card(
    frame: &mut ratatui::Frame,
    area: ratatui::layout::Rect,
    label: &str,
    value: &str,
    color: Color,
) {
    let body = Paragraph::new(vec![
        Line::from(Span::styled(label, Style::default().fg(Color::DarkGray))),
        Line::from(Span::styled(
            value,
            Style::default().fg(color).add_modifier(Modifier::BOLD),
        )),
    ])
    .block(Block::default().borders(Borders::ALL));
    frame.render_widget(body, area);
}

fn format_millis(millis: u64) -> String {
    if (1..1_000).contains(&millis) {
        format!("{millis}ms")
    } else {
        format_duration(millis / 1_000)
    }
}

fn format_duration(seconds: u64) -> String {
    let hours = seconds / 3_600;
    let minutes = seconds % 3_600 / 60;
    if hours > 0 {
        format!("{hours}h {minutes}m")
    } else {
        format!("{minutes}m")
    }
}

fn format_timestamp(milliseconds: i64) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0_i64, |duration| {
            i64::try_from(duration.as_millis()).unwrap_or(0)
        });
    let elapsed = now.saturating_sub(milliseconds).max(0) / 1_000;
    if elapsed < 3_600 {
        format!("{}m ago", elapsed / 60)
    } else if elapsed < 86_400 {
        format!("{}h ago", elapsed / 3_600)
    } else {
        format!("{}d ago", elapsed / 86_400)
    }
}

#[cfg(test)]
mod tests {
    use super::format_duration;

    #[test]
    fn renders_compact_durations() {
        assert_eq!(format_duration(65), "1m");
        assert_eq!(format_duration(3_725), "1h 2m");
    }
}
