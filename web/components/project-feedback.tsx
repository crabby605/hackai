import type { ReactNode } from "react"

export type ProjectFeedbackItem = {
  project_id?: string
  project_name?: string
  recorded_at: string
  feedback: string
  annotation_label?: string | null
  episode_id?: string | null
}

export function ProjectFeedback({ items, renderTime, sessionHref }: {
  items: ProjectFeedbackItem[]
  renderTime: (value: string) => ReactNode
  sessionHref?: (id: string) => string
}) {
  if (!items.length) return null
  const groups = new Map<string, ProjectFeedbackItem[]>()
  for (const item of items) {
    const key = item.project_id ?? ""
    const group = groups.get(key) ?? []
    group.push(item)
    groups.set(key, group)
  }

  return <section className="dashboard-section feedback-section" aria-label="Agent feedback">
    <h2>Agent feedback by project</h2>
    <div className="mt-3 space-y-2">
      {[...groups].map(([id, group], index) => <details className="rounded-lg border px-3" key={id} open={index === 0}>
        <summary className="cursor-pointer py-2 text-sm">
          {group[0].project_name ?? "Project unavailable"} · {group.length}
        </summary>
        <div className="feedback-list">
          {group.map(item => <article key={item.recorded_at}>
            {renderTime(item.recorded_at)}
            {item.annotation_label && <span className="ml-2 text-xs capitalize">{item.annotation_label}</span>}
            {item.episode_id && <span className="ml-2 text-xs">
              {sessionHref ? <a className="underline" href={sessionHref(item.episode_id)}>Session {item.episode_id}</a> : `Session ${item.episode_id}`}
            </span>}
            <p>{item.feedback}</p>
          </article>)}
        </div>
      </details>)}
    </div>
  </section>
}
