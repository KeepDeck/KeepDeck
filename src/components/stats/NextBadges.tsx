import { useMemo } from "react";
import { useKeptAchievements } from "../../app/useKeptAchievements";
import { useUsageHistorySnapshot } from "../../app/useUsageHistorySnapshot";
import { usageAchievementLadders } from "../../domain/usage/achievements/ladders";
import { badgesView } from "../../presentation/stats/weeklyView";

/** The badges nearest to falling, and the way to all of them. They are still
 * worked out from the ledger's rows: this card alone of the Weekly tab
 * follows those, and shows once they are loaded. */
export function NextBadges({ onOpenGallery }: { onOpenGallery(): void }) {
  const { ledger, ready } = useUsageHistorySnapshot();
  const kept = useKeptAchievements();
  const view = useMemo(() => badgesView(usageAchievementLadders(ledger.events, kept)), [ledger, kept]);
  if (!ready) return null;
  return (
    <section className="stats__top" aria-label={view.title}>
      <h3>
        {view.title}
        <button type="button" className="stats__link" onClick={onOpenGallery}>
          {view.link}
        </button>
      </h3>
      {view.rows.map((row) => (
        <div key={row.id} className="stats__top-row">
          <span className="stats__top-name">{row.title}</span>
          <b>{row.pct}</b>
        </div>
      ))}
    </section>
  );
}
