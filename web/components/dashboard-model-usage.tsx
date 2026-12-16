function compactCount(value: number): string {
  if (value >= 1_000_000_000) return `${(value / 1_000_000_000).toFixed(value >= 10_000_000_000 ? 0 : 1)}B`
  if (value >= 1_000_000) return `${(value / 1_000_000).toFixed(value >= 10_000_000 ? 0 : 1)}M`
  if (value >= 1_000) return `${(value / 1_000).toFixed(value >= 10_000 ? 0 : 1)}K`
  return value.toLocaleString()
}

const RADIUS = 56
const CIRCUMFERENCE = 2 * Math.PI * RADIUS
const ARC_GAP = 3

export function DashboardModelUsage({ inputTokens, outputTokens, agentSeconds }: {
  inputTokens: number
  outputTokens: number
  agentSeconds: number | null
}) {
  const totalTokens = Math.max(0, inputTokens) + Math.max(0, outputTokens)
  const approximateWords = Math.round(totalTokens * 0.75)
  const approximatePages = Math.round(approximateWords / 500)
  const inputShare = totalTokens > 0 ? inputTokens / totalTokens : 0
  const outputShare = totalTokens > 0 ? outputTokens / totalTokens : 0
  const percentLabel = (share: number) => share > 0 && share < 0.01 ? "<1%" : `${Math.round(share * 100)}%`
  const inputArc = Math.max(0, inputShare * CIRCUMFERENCE - ARC_GAP)
  const outputArc = Math.max(0, outputShare * CIRCUMFERENCE - ARC_GAP)

  return <section className="md-card md-model-usage" aria-labelledby="model-usage-heading">
    <header className="md-card-heading">
      <div>
        <h3 id="model-usage-heading">Model usage</h3>
        <p className="md-card-sub">All time · supported harnesses</p>
      </div>
    </header>
    {totalTokens > 0 ? <>
      <div className="md-model-ring-wrap">
        <div
          className="md-token-donut"
          role="img"
          aria-label={`${compactCount(inputTokens)} input tokens (${percentLabel(inputShare)}) and ${compactCount(outputTokens)} output tokens (${percentLabel(outputShare)})`}
        >
          <svg viewBox="0 0 140 140" aria-hidden="true">
            <circle className="md-token-donut-track" cx="70" cy="70" r={RADIUS} />
            <circle
              className="md-token-donut-input"
              cx="70" cy="70" r={RADIUS}
              strokeDasharray={`${inputArc} ${CIRCUMFERENCE}`}
            />
            <circle
              className="md-token-donut-output"
              cx="70" cy="70" r={RADIUS}
              strokeDasharray={`${outputArc} ${CIRCUMFERENCE}`}
              strokeDashoffset={-inputShare * CIRCUMFERENCE}
            />
          </svg>
          <div className="md-token-donut-center">
            <strong>{compactCount(totalTokens)}</strong>
            <small>tokens</small>
          </div>
        </div>
        <dl className="md-token-legend">
          <div>
            <dt><i className="md-token-swatch is-input" aria-hidden="true" />Input</dt>
            <dd>{compactCount(inputTokens)}<small>{percentLabel(inputShare)}</small></dd>
          </div>
          <div>
            <dt><i className="md-token-swatch is-output" aria-hidden="true" />Output</dt>
            <dd>{compactCount(outputTokens)}<small>{percentLabel(outputShare)}</small></dd>
          </div>
        </dl>
      </div>
      <p className="md-card-sub md-token-note">About {compactCount(approximateWords)} words · {compactCount(approximatePages)} pages of text, very roughly.</p>
    </> : <p className="md-empty">No token totals have been reported by your connected harnesses yet.</p>}
    {agentSeconds != null && agentSeconds > 0 && <p className="md-footnote">Agent runtime · {Math.round(agentSeconds / 3600)} hr</p>}
  </section>
}
