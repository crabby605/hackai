export default function DashboardLoading() {
  return (
    <section className="dashboard dashboard-skeleton" aria-busy="true" aria-label="Loading dashboard">
      <div className="usage-hero" aria-hidden="true">
        <div className="dashboard-skeleton-title" />
        <div className="usage-summary">
          <div className="dashboard-skeleton-metric" />
          <div className="dashboard-skeleton-chart" />
        </div>
        <div className="usage-totals">
          {Array.from({ length: 4 }, (_, index) => <div key={index}><div className="dashboard-skeleton-label" /></div>)}
        </div>
      </div>
      <div className="usage-sections" aria-hidden="true">
        {Array.from({ length: 2 }, (_, index) => (
          <div key={index} className="usage-section">
            <div className="dashboard-skeleton-label" />
            <div className="dashboard-skeleton-row" />
            <div className="dashboard-skeleton-row" />
            <div className="dashboard-skeleton-row" />
          </div>
        ))}
      </div>
    </section>
  )
}
