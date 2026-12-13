import Image from "next/image"

type TechnologyKind = "harness" | "language"

const harnessAssets: Record<string, string> = {
  claudecode: "claudecode",
  claude: "claudecode",
  codex: "codex",
  geminicli: "googlegemini",
  gemini: "googlegemini",
  opencode: "opencode",
  cursor: "cursor",
  windsurf: "windsurf",
  aider: "aider",
  githubcopilot: "githubcopilot",
  githubcopilotcli: "githubcopilot",
  copilot: "githubcopilot",
  cline: "cline",
  roo: "roocode",
  roocode: "roocode",
  amp: "amp-color",
  antigravity: "antigravity-color",
  zed: "zedindustries",
  zededitor: "zedindustries",
}

const languageAssets: Record<string, string> = {
  typescript: "typescript", javascript: "javascript", js: "javascript",
  python: "python", py: "python", rust: "rust", rs: "rust",
  go: "go", golang: "go", html: "html5", html5: "html5",
  c: "c", cplusplus: "cplusplus", cpp: "cplusplus", cxx: "cplusplus",
  markdown: "markdown", md: "markdown", ruby: "ruby", rb: "ruby",
  php: "php", kotlin: "kotlin", kt: "kotlin", swift: "swift",
}
const lightTile = new Set(["cline", "cursor", "githubcopilot", "githubcopilotcli", "copilot", "opencode", "windsurf", "aider", "roo", "roocode"])

export function TechnologyMark({ kind, value, className = "size-5" }: { kind: TechnologyKind; value: string; className?: string }) {
  const key = value.toLowerCase().replaceAll(/[^a-z0-9]/g, "")
  const asset = kind === "harness" ? harnessAssets[key] : languageAssets[key]

  if (asset) {
    const image = <Image
      src={`/icons/${kind === "harness" ? "harnesses" : "languages"}/${asset}.svg`}
      alt=""
      aria-hidden="true"
      width={24}
      height={24}
      unoptimized
      className={`shrink-0 object-contain ${key === "aider" ? "technology-mark-aider" : ""} ${className}`}
      loading="lazy"
    />
    return lightTile.has(key)
      ? <span aria-hidden="true" className={`technology-mark-tile ${key === "aider" ? "technology-mark-tile-wide" : ""}`}>{image}</span>
      : image
  }

  return <span aria-hidden="true" className={`inline-grid shrink-0 place-items-center font-semibold ${className}`}>
    {value.slice(0, 1).toUpperCase()}
  </span>
}
