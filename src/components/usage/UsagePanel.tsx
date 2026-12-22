import type { CSSProperties } from "react";
import type { UsageDisplay } from "../../domain/settings";
import type { ExtraUsageView } from "../../presentation/usage/extraUsageView";
import type { LimitChip } from "../../presentation/usage/limitChips";
import { usagePanelView } from "../../presentation/usage/usagePanelView";
import { seriesColorFor } from "../../presentation/usagePalette";
import { useSettingsWrite } from "../../app/useSettings";
import { UsageBar, UsageWindowBar } from "./UsageWindowBar";
import { WindowBurn } from "./WindowBurn";
import { WindowValue } from "./WindowValue";

/**
 * The chips' anchored panel: one provider's windows with bars, their
 * lines (the run-out that beats the reset, and the reset) and the compact
 * burn sparkline, as presentation/usage/usagePanelView.ts settles them.
 * Extracted from UsageChips so the panel body
 * is testable on its own and the chips file keeps one job.
 */
export function UsagePanel({
  chip,
  display,
  now,
  seriesColors,
  onOpenStats,
  onClose,
  style,
}: {
  /** The chip that opened it: the agent, and its limits if reported. */
  chip: LimitChip;
  display: UsageDisplay;
  /** The instant the limits were judged at. */
  now: number;
  /** The ledger-roster palette, owned by UsageChips. */
  seriesColors: ReadonlyMap<string, string>;
  onOpenStats(): void;
  onClose(): void;
  /** Placement handed down by the owner: the panel hangs from the chip that
   *  opened it, and only the owner can measure where that chip is. Absent on
   *  the first frame, before the measurement has been taken. */
  style?: CSSProperties;
}) {
  const updateSettings = useSettingsWrite();
  const view = usagePanelView(chip, now, display);
  return (
    <div
      className="usage-panel"
      id="usage-panel"
      role="group"
      aria-label="Account limits"
      style={style}
    >
      <div className="usage-panel__head">
        <span className="usage-panel__title">Account limits</span>
        <button
          type="button"
          className="usage-panel__toggle"
          onClick={() =>
            updateSettings({ usageDisplay: display === "used" ? "left" : "used" })
          }
          title="Switch between % used and % left"
        >
          % {display}
        </button>
      </div>
      <div className="usage-panel__section">
        <div className="usage-panel__provider">
          <b>{view.label}</b>
          <span className="usage-panel__ago">{view.status}</span>
        </div>
        {view.windows.map((window) => (
          <div key={window.id} className="usage-window">
            <span className="usage-window__label">{window.label}</span>
            <UsageWindowBar window={window.window} />
            <span className="usage-window__detail">
              <WindowValue value={window.value} />
            </span>
            {window.captions.length > 0 && (
              <span className="usage-window__lines">
                {window.captions.map((caption) => (
                  <small key={caption.text} className={caption.className}>
                    {caption.text}
                  </small>
                ))}
              </span>
            )}
            <WindowBurn geometry={window.burn} stroke={seriesColorFor(seriesColors, chip.agent.id)} now={now} />
          </div>
        ))}
        {view.extraUsage && <ExtraUsageRow view={view.extraUsage} />}
      </div>
      <button
        type="button"
        className="usage-panel__stats"
        onClick={() => {
          onClose();
          onOpenStats();
        }}
      >
        Open statistics
        <span aria-hidden>→</span>
      </button>
    </div>
  );
}

/** The account's Extra Usage, laid out as a window's row: its name, the
 * cap's bar when there is a cap, the month's spend, and its lines under. */
function ExtraUsageRow({ view }: { view: ExtraUsageView }) {
  return (
    <div className="usage-window">
      <span className="usage-window__label">{view.label}</span>
      {view.bar ? <UsageBar fillPct={view.bar.fillPct} className={view.bar.className} /> : <span />}
      <span className="usage-window__detail">{view.used}</span>
      <span className="usage-window__lines">
        {view.lines.map((line) => (
          <small key={line.text} className={line.className}>
            {line.text}
          </small>
        ))}
      </span>
    </div>
  );
}
