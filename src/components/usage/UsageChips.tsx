import { useEffect, useMemo, useRef, useState } from "react";
import type { AgentInfo } from "../../domain/agents";
import { DEFAULT_SETTINGS, type UsageDisplay } from "../../domain/settings";
import { limitChips, type LimitChip } from "../../presentation/usage/limitChips";
import { usageRingView } from "../../presentation/usage/usageRingView";
import { catalogSeriesColors } from "../../presentation/usagePalette";
import { useUsagePanelAnchor } from "./useUsagePanelAnchor";
import { useLimits } from "../../app/useLimits";
import { useSettings } from "../../app/useSettings";
import { UsagePanel } from "./UsagePanel";
import { WindowValue } from "./WindowValue";
import { AgentGlyph } from "../../ui/AgentGlyph";
import { Chip } from "../../ui/Chip";
import { ProgressRing } from "../../ui/ProgressRing";
import { isBehindModalLayer } from "../../ui/inertBackground";

/**
 * The top-bar usage cluster: one chip per agent whose account limits are
 * known or awaited (presentation/usage/limitChips.ts). Pane-only telemetry
 * belongs to pane headers / Usage statistics and never creates a
 * limits chip. Calm by default — color only at the 60/80 thresholds. Clicking
 * a chip opens the anchored panel (the bell's manners) scoped to THAT provider: its
 * windows with client-side reset countdowns. A footer links to the separate
 * global statistics surface; mixing session lifetime into this account-limits
 * popover was the original source of the misleading OpenCode row.
 *
 * Which windows a chip shows, and in what order, is
 * presentation/usage/limitWindows.ts.
 */

function UsageChip({
  chip: { agent, limits },
  display,
  now,
  onToggle,
  open,
}: {
  chip: LimitChip;
  display: UsageDisplay;
  now: number;
  onToggle: () => void;
  open: boolean;
}) {
  const view = usageRingView(agent.label, limits, now, display);
  return (
    <Chip
      className={`usage-chip${view.stale ? " usage-chip--dim" : ""}`}
      onClick={onToggle}
      title={view.title}
      aria-expanded={open}
      /* Only while it is THIS chip's panel that exists — see the panel id. */
      aria-controls={open ? "usage-panel" : undefined}
      /* Named so the panel can find the chip that opened it and hang from
         THAT one, by agent id rather than by position in the row. */
      data-usage-chip={agent.id}
    >
      <ProgressRing value={view.fill} tone={view.level}>
        <AgentGlyph icon={agent.icon} />
      </ProgressRing>
      {view.value ? (
        <WindowValue value={view.value} />
      ) : (
        <span className="usage-chip__na">···</span>
      )}
      {view.stale && (
        <span className="usage-chip__stale" aria-hidden>
          ⚠
        </span>
      )}
    </Chip>
  );
}

export function UsageChips({
  agents,
  liveAgents,
  onOpenStats,
}: {
  agents: AgentInfo[];
  /** Agent ids with a pane in the deck. */
  liveAgents: ReadonlySet<string>;
  /** Leave account limits and open the global session-usage surface. */
  onOpenStats(): void;
}) {
  const standing = useLimits();
  const chips = useMemo(() => limitChips(agents, liveAgents, standing), [agents, liveAgents, standing]);
  // The instant every countdown and age here is counted from: the limits are
  // told anew twice a minute, and at each report.
  const now = standing?.at ?? 0;
  // The SAME palette the Stats surfaces draw with — memoized here (the
  // owner), so the panel stays prop-driven and an agent wears one hue
  // everywhere. The catalog alone decides every hue the panel can look up
  // (see catalogSeriesColors), so the chips never read the ledger.
  const seriesColors = useMemo(() => catalogSeriesColors(agents), [agents]);
  const settings = useSettings();
  const display = settings?.usageDisplay ?? DEFAULT_SETTINGS.usageDisplay;
  // The open PANEL is per provider — a chip opens ITS agent's details.
  const [openProvider, setOpenProvider] = useState<string | null>(null);
  const rootRef = useRef<HTMLSpanElement>(null);

  // The open provider can lose its chip (pane closed, no reported account)
  // — close the panel rather than leaving an orphaned empty shell.
  const openChip = chips.find((chip) => chip.agent.id === openProvider);
  const orphaned = openProvider !== null && openChip === undefined;
  useEffect(() => {
    if (orphaned) setOpenProvider(null);
  }, [orphaned]);

  // Light-dismiss: any pointer press outside (or Escape) closes the panel.
  const open = openProvider !== null;

  // Where the panel hangs — measuring is its own job, with its own listener to
  // keep and drop, so it lives in its own hook.
  const panelLeft = useUsagePanelAnchor(rootRef, openProvider);

  useEffect(() => {
    if (!open) return;
    // Yields to a dialog stacked over the panel, for the reason spelled out
    // in [`NotificationBell`]: these are capture-phase, so one Escape would
    // otherwise dismiss this panel and the dialog above it.
    const onPress = (e: PointerEvent) => {
      if (isBehindModalLayer(rootRef.current)) return;
      if (!rootRef.current?.contains(e.target instanceof Node ? e.target : null)) setOpenProvider(null);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || isBehindModalLayer(rootRef.current)) return;
      setOpenProvider(null);
    };
    document.addEventListener("pointerdown", onPress, true);
    document.addEventListener("keydown", onKey, true);
    return () => {
      document.removeEventListener("pointerdown", onPress, true);
      document.removeEventListener("keydown", onKey, true);
    };
  }, [open]);

  if (chips.length === 0) return null;
  return (
    <span className="usage" ref={rootRef}>
      {chips.map((chip) => (
        <UsageChip
          key={chip.agent.id}
          chip={chip}
          display={display}
          now={now}
          open={openProvider === chip.agent.id}
          onToggle={() =>
            setOpenProvider((current) => (current === chip.agent.id ? null : chip.agent.id))
          }
        />
      ))}
      {openChip && (
        <UsagePanel
          chip={openChip}
          display={display}
          now={now}
          seriesColors={seriesColors}
          onOpenStats={onOpenStats}
          onClose={() => setOpenProvider(null)}
          // Hidden until measured: one frame at the stylesheet's default
          // position, before the chip's offset is known, would read as the
          // panel jumping into place.
          style={
            panelLeft === null
              ? { visibility: "hidden" }
              : { left: panelLeft, right: "auto" }
          }
        />
      )}
    </span>
  );
}
