import { ChevronRight } from "lucide-react"
import type { ReactNode } from "react"
import type { ProjectFeedbackItem } from "@/components/project-feedback"

const VISIBLE_PER_PROJECT = 6

export function DashboardAgentFeedback({ items, renderTime, sessionHref }: {
  items: ProjectFeedbackItem[]
  renderTime: (value: string) => ReactNode
  sessionHref?: (id: string) => string
}) {
  if (!items.length) return null

  const groups = new Map<string, ProjectFeedbackItem[]>()
  for (const item of items) {
    const key = item.project_id ?? item.project_name ?? "unassigned"
    const group = groups.get(key) ?? []
    group.push(item)
    groups.set(key, group)
  }

  return <section className="md-card md-card-outlined md-feedback-card" aria-label="Agent feedback by project">
    <header className="md-card-heading">
      <div>
        <h3>Agent feedback by project</h3>
      </div>
    </header>
    <div className="md-accordion-list">
      {[...groups].map(([id, group], index) => <details className="md-accordion" key={id} open={index === 0}>
        <summary className="md-accordion-trigger">
          <ChevronRight className="md-chevron" aria-hidden="true" />
          <span>{group[0].project_name ?? "Project unavailable"}</span>
          <small>· {group.length}</small>
        </summary>
        <div className="md-accordion-panel"><div>
          {group.slice(0, VISIBLE_PER_PROJECT).map((item, itemIndex) => <article className="md-feedback" key={`${item.recorded_at}-${itemIndex}`}>
            <small className="md-feedback-meta">
              {renderTime(item.recorded_at)}
              {item.annotation_label && <span> · {item.annotation_label}</span>}
              {item.episode_id && <span> · {sessionHref ? <a href={sessionHref(item.episode_id)}>Session {item.episode_id}</a> : `Session ${item.episode_id}`}</span>}
            </small>
            <p>{item.feedback}</p>
          </article>)}
          {group.length > VISIBLE_PER_PROJECT && <small className="md-showing">Showing the latest {VISIBLE_PER_PROJECT} of {group.length} entries.</small>}
        </div></div>
      </details>)}
    </div>
  </section>
}
