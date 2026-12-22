import type { ReactNode } from "react";
import type { StatsTab } from "../../domain/usage/statsTabs";
import type { StatsPanelView } from "../../presentation/stats/statsDialogView";

/** The tab panel: what stands before a tab's body or in place of it
 * (presentation/stats/statsDialogView.ts), and else the body. */
export function StatsPanel({
  tab,
  view,
  children,
}: {
  tab: StatsTab;
  view: StatsPanelView;
  children: ReactNode;
}) {
  const [fills, old] = view.kind === "tab" ? [view.fills, view.old] : [false, false];
  return (
    <div
      id="stats-tabpanel"
      role="tabpanel"
      aria-labelledby={`stats-tab-${tab}`}
      aria-busy={old || view.kind === "pending"}
      className={`stats__tabpanel${fills ? " stats__tabpanel--fill" : ""}${old ? " stats__tabpanel--old" : ""}`}
    >
      <PanelBody view={view}>{children}</PanelBody>
    </div>
  );
}

function PanelBody({ view, children }: { view: StatsPanelView; children: ReactNode }) {
  switch (view.kind) {
    case "loading":
      return <p className="stats__empty">{view.text}</p>;
    case "pending":
      return null;
    case "unavailable":
      return (
        <p className="stats__empty kd-selectable" role="alert">
          {view.text}
        </p>
      );
    case "empty":
    case "tab":
      return (
        <>
          {view.warning !== null && <p className="stats__warning kd-selectable">{view.warning}</p>}
          {view.kind === "empty" ? <p className="stats__empty">{view.text}</p> : children}
        </>
      );
  }
}
