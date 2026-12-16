import type { ReactNode } from "react"

export type DashboardDetailRow = {
  label: string
  value: ReactNode
  title?: string
}

export function DashboardDetails({ rows }: { rows: DashboardDetailRow[] }) {
  return <section className="md-card md-card-outlined" aria-labelledby="details-heading">
    <header className="md-card-heading">
      <div>
        <h3 id="details-heading">Details</h3>
      </div>
    </header>
    <dl className="md-detail-rows">
      {rows.map(row => <div key={row.label}>
        <dt title={row.title}>{row.label}</dt>
        <dd>{row.value}</dd>
      </div>)}
    </dl>
  </section>
}
