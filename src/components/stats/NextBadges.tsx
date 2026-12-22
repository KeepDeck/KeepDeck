import type { BadgesView } from "../../presentation/stats/weeklyView";

/** The badges nearest to falling, and the way to all of them. */
export function NextBadges({ view, onOpenGallery }: { view: BadgesView; onOpenGallery(): void }) {
  return (
    <section className="stats__top" aria-label={view.title}>
      <h3>
        {view.title}
        <button type="button" className="stats__link" onClick={onOpenGallery}>
          {view.link}
        </button>
      </h3>
      {view.loading !== null && <p className="stats__top-empty">{view.loading}</p>}
      {view.rows.map((row) => (
        <div key={row.id} className="stats__top-row">
          <span className="stats__top-name">{row.title}</span>
          <b>{row.pct}</b>
        </div>
      ))}
    </section>
  );
}
