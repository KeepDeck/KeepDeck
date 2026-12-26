import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import { windowLevel } from "../../presentation/usage/limitWindows";
import { usageLevelClass } from "../../presentation/usage/limitWords";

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
 * threshold color (it never does for a window that is over). Shared by the
 * top-bar popover panel and the Stats Providers cards so the two surfaces
 * cannot drift apart. */
export function UsageWindowBar({ window }: { window: WindowStanding }) {
  return <UsageBar fillPct={window.usedPct} className={usageLevelClass(windowLevel(window))} />;
}
