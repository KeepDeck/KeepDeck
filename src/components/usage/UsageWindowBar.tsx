import { windowLevel, type UsageWindow } from "../../domain/usage";
import { usageLevelClass } from "../../presentation/usageView";

/** A fill bar — a share of a whole, coloured by the class its caller's
 * presentation settled. One markup for every meter on the usage surfaces. */
export function UsageBar({ fillPct, className }: { fillPct: number; className?: string }) {
  return (
    <span className="usage-bar" aria-hidden>
      <i className={className} style={{ width: `${Math.round(fillPct)}%` }} />
    </span>
  );
}

/** The window fill bar — structural gray unless [`windowLevel`] grants a
 * threshold color (it never does for an expired window). Shared by the
 * top-bar popover panel and the Stats Providers cards so the two surfaces
 * cannot drift apart. */
export function UsageWindowBar({
  window,
  now,
}: {
  window: UsageWindow;
  now: number;
}) {
  return <UsageBar fillPct={window.usedPct} className={usageLevelClass(windowLevel(window, now))} />;
}
