#![forbid(unsafe_code)]

/// Shared HTTP paths used by the CLI and API router.
pub mod routes {
    pub const PAIR: &str = "/api/v1/cli/pairings";
    pub const PAIR_STATUS: &str = "/api/v1/cli/pairings/status";
    pub const UPLOAD_KEY: &str = "/api/v1/me/upload-key";
    pub const ME: &str = "/api/v1/me";
    pub const MAX_TRANSCRIPT_TURNS: usize = 10_000;
    pub const MAX_CREDIT_EVENTS: usize = 50_000;
    pub const UPLOAD: &str = "/api/v2/upload";
    pub const UPLOAD_BULK: &str = "/api/v2/upload/bulk";
    pub const POLICY: &str = "/api/v1/policy/skill";
    pub const EVIDENCE: &str = "/api/v1/evidence-bundles";
}

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Eq, PartialEq, Serialize, Deserialize)]
pub struct SessionTokenUsage {
    pub session_digest: String,
    pub input_tokens: u64,
    pub output_tokens: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct UnixMillis(pub i64);

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EventId(pub String);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum EventKind {
    PromptSubmitted,
    ToolStarted,
    ToolFinished,
    HumanEdit,
    GitCommit,
    SessionEnded,
    Annotation,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum ActorRole {
    Human,
    Agent,
    Harness,
    /// Attribution could not be resolved: initial/dirty-worktree observations,
    /// unmatched commits, and any record without positive human or agent
    /// evidence.  Never defaults to human.
    Unknown,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum EventSource {
    ClaudeCode,
    Codex,
    OpenCode,
    Gemini,
    Aider,
    QwenCode,
    KimiCode,
    ZCode,
    Copilot,
    Cursor,
    Antigravity,
    Cline,
    Windsurf,
    Amp,
    Acp,
    ManualCli,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
pub enum ToolClass {
    Shell,
    FileRead,
    FileWrite,
    FilePatch,
    Search,
    Test,
    Build,
    Lint,
    Run,
    Debug,
    Git,
    Network,
    Other,
}

macro_rules! hex_newtype {
    ($name:ident) => {
        #[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(pub String);
        impl $name {
            pub fn parse(value: String) -> Result<Self, ValueError> {
                if value.len() == 64
                    && value
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                {
                    Ok(Self(value))
                } else {
                    Err(ValueError::InvalidHex(stringify!($name)))
                }
            }
        }
    };
}
hex_newtype!(ErrorSignatureHash);
hex_newtype!(SaltedHmacHunkHash);
hex_newtype!(GitTreeHash);
#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct GitSha(pub String);
impl GitSha {
    pub fn parse(value: String) -> Result<Self, ValueError> {
        if value.len() >= 40
            && value.len() <= 64
            && value
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
        {
            Ok(Self(value))
        } else {
            Err(ValueError::InvalidHex("GitSha"))
        }
    }
}

/// Case-insensitive unique identifier, restricted charset, reserved-name list.
/// Stored lowercase; comparisons are case-insensitive.
fn validate_name(value: &str, field: &'static str) -> Result<(), ValueError> {
    if value.is_empty() {
        return Err(ValueError::InvalidName(format!("{field} is empty")));
    }
    let len = value.chars().count();
    if !(2..=64).contains(&len) {
        return Err(ValueError::InvalidName(format!(
            "{field} length must be 2..=64"
        )));
    }
    let mut chars = value.chars();
    let first = match chars.next() {
        // value is non-empty (checked above), so this arm is unreachable.
        Some(c) => c,
        None => return Err(ValueError::InvalidName(format!("{field} is empty"))),
    };
    if !first.is_ascii_alphanumeric() {
        return Err(ValueError::InvalidName(format!(
            "{field} must start with alphanumeric"
        )));
    }
    for c in value.chars() {
        match c {
            'a'..='z' | '0'..='9' | '-' | '_' => {}
            _ => {
                return Err(ValueError::InvalidName(format!(
                    "{field} may only contain lowercase letters, digits, hyphens, underscores"
                )));
            }
        }
    }
    let last = match value.chars().last() {
        // value is non-empty (checked above), so this arm is unreachable.
        Some(c) => c,
        None => return Err(ValueError::InvalidName(format!("{field} is empty"))),
    };
    if last == '-' || last == '_' {
        return Err(ValueError::InvalidName(format!(
            "{field} must end with alphanumeric"
        )));
    }
    Ok(())
}

/// Reserved names that may not be used as a username or project name.
const RESERVED_NAMES: &[&str] = &[
    "www",
    "api",
    "admin",
    "root",
    "git",
    "hackai",
    "hackatime",
    "me",
    "settings",
    "new",
    "login",
    "logout",
    "auth",
    "healthz",
];

#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ProjectName(pub String);
impl ProjectName {
    pub fn parse(value: String) -> Result<Self, ValueError> {
        let normalized = value.to_ascii_lowercase();
        validate_name(&normalized, "project name")?;
        if RESERVED_NAMES.contains(&normalized.as_str()) {
            return Err(ValueError::InvalidName(format!(
                "project name '{normalized}' is reserved"
            )));
        }
        Ok(Self(normalized))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Username(pub String);
impl Username {
    pub fn parse(value: String) -> Result<Self, ValueError> {
        let normalized = value.to_ascii_lowercase();
        validate_name(&normalized, "username")?;
        if RESERVED_NAMES.contains(&normalized.as_str()) {
            return Err(ValueError::InvalidName(format!(
                "username '{normalized}' is reserved"
            )));
        }
        Ok(Self(normalized))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ValueError {
    #[error("invalid {0}")]
    InvalidHex(&'static str),
    #[error("invalid name: {0}")]
    InvalidName(String),
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PromptFeatures {
    pub char_len: u32,
    pub has_attachment: bool,
    pub has_code_fence: bool,
    /// Locally derived from the raw prompt, which is not retained here.
    #[serde(default)]
    pub fullcaps: bool,
    pub is_approval: bool,
    #[serde(default)]
    pub is_hypothesis: bool,
    #[serde(default)]
    pub is_low_effort: bool,
}

/// Privacy-safe, closed vocabulary for a human turn.  The raw prompt belongs
/// only in the local evidence store; exports carry this value and its derived
/// features instead.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserAct {
    Specify,
    Nudge,
    ReportFailure,
    Steer,
    Decide,
    Approve,
    RejectOrRevert,
    Interrupt,
    AskToUnderstand,
    Meta,
}

/// Grounded context attached to a failure report.  `false, false, false` is
/// deliberately the only definition of a contextless report.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct FailureContext {
    pub evidence: bool,
    pub expectation: bool,
    pub location: bool,
}

impl FailureContext {
    pub const fn is_contextless(self) -> bool {
        !self.evidence && !self.expectation && !self.location
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VerificationState {
    Green,
    Red,
    Unverified,
    #[serde(alias = "none")]
    NotApplicable,
}

impl VerificationState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Green => "green",
            Self::Red => "red",
            Self::Unverified => "unverified",
            Self::NotApplicable => "not_applicable",
        }
    }

    pub fn from_label(label: &str) -> Option<Self> {
        match label {
            "green" => Some(Self::Green),
            "red" => Some(Self::Red),
            "unverified" => Some(Self::Unverified),
            "not_applicable" | "none" => Some(Self::NotApplicable),
            _ => None,
        }
    }
}

/// State of the preceding agent turn.  Implementations should derive these
/// from tool traces and verification before considering the agent's text.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    AwaitingResponse,
    Asked,
    Planned,
    Explained,
    EditedGreen,
    EditedRed,
    EditedUnverified,
    ClaimedDoneUnverified,
    ToolError,
    Blocked,
    Looping,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InformationBucket {
    None,
    Low,
    Medium,
    High,
}

/// Stable numeric wire codes for the categorical transcript fields. The
/// values are part of the sync wire format: append new labels, never renumber
/// an existing code. Decoders also accept the original snake_case labels so a
/// new server keeps accepting payloads queued by older clients.
pub mod transcript_code {
    pub const USER_ACT: [&str; 10] = [
        "specify",
        "nudge",
        "report_failure",
        "steer",
        "decide",
        "approve",
        "reject_or_revert",
        "interrupt",
        "ask_to_understand",
        "meta",
    ];
    pub const USER_ACT_PROMPT: u8 = 10;
    pub const NEW_INFORMATION: [&str; 4] = ["none", "low", "medium", "high"];
    pub const AGENT_STATE: [&str; 11] = [
        "awaiting_response",
        "asked",
        "planned",
        "explained",
        "edited_green",
        "edited_red",
        "edited_unverified",
        "claimed_done_unverified",
        "tool_error",
        "blocked",
        "looping",
    ];
    pub const VERIFICATION: [&str; 4] = ["green", "red", "unverified", "not_applicable"];

    pub fn encode_user_act(label: &str) -> Option<u8> {
        if label == "prompt" {
            return Some(USER_ACT_PROMPT);
        }
        encode(&USER_ACT, label)
    }

    pub fn decode_user_act(code: u8) -> Option<&'static str> {
        if code == USER_ACT_PROMPT {
            return Some("prompt");
        }
        decode(&USER_ACT, code)
    }

    pub fn encode_agent_state(label: &str) -> Option<u8> {
        encode(&AGENT_STATE, label)
    }

    pub fn decode_agent_state(code: u8) -> Option<&'static str> {
        decode(&AGENT_STATE, code)
    }

    pub fn encode_new_information(label: &str) -> Option<u8> {
        encode(&NEW_INFORMATION, label)
    }

    pub fn decode_new_information(code: u8) -> Option<&'static str> {
        decode(&NEW_INFORMATION, code)
    }

    pub fn encode_verification(label: &str) -> Option<u8> {
        if label == "none" {
            return Some(3);
        }
        encode(&VERIFICATION, label)
    }

    pub fn decode_verification(code: u8) -> Option<&'static str> {
        decode(&VERIFICATION, code)
    }

    fn encode(labels: &'static [&'static str], label: &str) -> Option<u8> {
        labels
            .iter()
            .position(|candidate| *candidate == label)
            .and_then(|index| u8::try_from(index).ok())
    }

    fn decode(labels: &'static [&'static str], code: u8) -> Option<&'static str> {
        labels.get(usize::from(code)).copied()
    }
}

/// A redaction-safe record of a dialogue transition.  IDs point to local
/// evidence events; no prompt or reply text is present here.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DialogueTurn {
    pub event_id: EventId,
    pub reply_to: Option<EventId>,
    pub episode_id: String,
    pub rule_version: u16,
    pub user_act: UserAct,
    /// Confidence in permille, never a score.
    pub act_confidence_permille: u16,
    pub context: FailureContext,
    pub new_information: InformationBucket,
    pub prompt_length_bucket: u8,
    pub fullcaps: bool,
    pub answers_question: bool,
    pub latency_bucket: u8,
    pub agent_state: AgentState,
    pub verification: VerificationState,
    pub files_changed_bucket: u8,
    pub tool_errors: u16,
    pub reason_codes: Vec<String>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ToolFeatures {
    pub class: ToolClass,
    pub started_at: UnixMillis,
    pub finished_at: Option<UnixMillis>,
    pub exit_code: Option<i32>,
    pub error_signature: Option<ErrorSignatureHash>,
    #[serde(default)]
    pub is_steering: bool,
    #[serde(default)]
    pub output_low_entropy: bool,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChangeFeatures {
    pub human_added: u32,
    pub human_deleted: u32,
    pub agent_added: u32,
    pub agent_deleted: u32,
    pub hunk_hashes: Vec<SaltedHmacHunkHash>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CommitEvidence {
    pub sha: GitSha,
    pub tree: GitTreeHash,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct NormalizedEvent<P, I> {
    pub schema_version: u16,
    pub id: EventId,
    pub occurred_at: UnixMillis,
    pub kind: EventKind,
    pub role: ActorRole,
    pub source: EventSource,
    pub project: I,
    pub session: String,
    pub rel_path: Option<P>,
    pub prompt: Option<PromptFeatures>,
    pub tool: Option<ToolFeatures>,
    pub change: Option<ChangeFeatures>,
    pub commit: Option<CommitEvidence>,
}

impl fmt::Display for EventId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod transcript_code_tests {
    use super::transcript_code::*;

    #[test]
    fn codes_round_trip_and_keep_legacy_labels() {
        for (code, label) in USER_ACT.iter().enumerate() {
            let code = u8::try_from(code).unwrap_or(u8::MAX);
            assert_eq!(encode_user_act(label), Some(code));
            assert_eq!(decode_user_act(code), Some(*label));
        }
        for (code, label) in AGENT_STATE.iter().enumerate() {
            let code = u8::try_from(code).unwrap_or(u8::MAX);
            assert_eq!(encode_agent_state(label), Some(code));
            assert_eq!(decode_agent_state(code), Some(*label));
        }
        for (code, label) in NEW_INFORMATION.iter().enumerate() {
            let code = u8::try_from(code).unwrap_or(u8::MAX);
            assert_eq!(encode_new_information(label), Some(code));
            assert_eq!(decode_new_information(code), Some(*label));
        }
        for (code, label) in VERIFICATION.iter().enumerate() {
            let code = u8::try_from(code).unwrap_or(u8::MAX);
            assert_eq!(encode_verification(label), Some(code));
            assert_eq!(decode_verification(code), Some(*label));
        }
        assert_eq!(encode_user_act("prompt"), Some(USER_ACT_PROMPT));
        assert_eq!(decode_user_act(USER_ACT_PROMPT), Some("prompt"));
        assert_eq!(encode_verification("none"), Some(3));
        assert_eq!(decode_agent_state(11), None);
    }
}
