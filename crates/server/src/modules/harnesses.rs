pub(crate) fn harness_label(raw: &str) -> &str {
    let raw = raw.trim();
    let key: String = raw
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|character| character.to_ascii_lowercase())
        .collect();
    match key.as_str() {
        "claude" | "claudecode" => "Claude Code",
        "codex" => "Codex",
        "gemini" | "geminicli" => "Gemini CLI",
        "copilot" | "githubcopilot" | "githubcopilotcli" => "GitHub Copilot",
        "opencode" => "OpenCode",
        "cursor" => "Cursor",
        "windsurf" => "Windsurf",
        "aider" => "Aider",
        "cline" => "Cline",
        "roocode" | "roo" => "Roo Code",
        "amp" => "Amp",
        "antigravity" => "Antigravity",
        "zed" | "zededitor" => "Zed",
        "qwen" | "qwencode" => "Qwen Code",
        "kimi" | "kimicode" => "Kimi Code",
        "acp" => "ACP",
        "t3code" => "T3 Code",
        "yourcodingagent" => "Your coding agent",
        _ if raw.is_empty() => "Other",
        _ => raw,
    }
}

#[cfg(test)]
mod tests {
    use super::harness_label;

    #[test]
    fn dashboard_merges_known_harness_aliases_and_preserves_custom_labels() {
        assert_eq!(harness_label(" codex "), "Codex");
        assert_eq!(harness_label("claude-code"), "Claude Code");
        assert_eq!(harness_label("GitHub Copilot CLI"), "GitHub Copilot");
        assert_eq!(harness_label("Antigravity"), "Antigravity");
        assert_eq!(harness_label("Custom Agent 42"), "Custom Agent 42");
        assert_eq!(harness_label(""), "Other");
    }
}
