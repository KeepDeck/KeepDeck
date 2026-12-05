import type { CSSProperties } from "react";
import type { AgentInfo } from "../../domain/agents";
import type { UsageDisplay } from "../../domain/settings";
import {
  panelWindows,
  windowLabel,
  type AccountUsage,
} from "../../domain/usage";
import { extraUsageView, type ExtraUsageView } from "../../presentation/extraUsageView";
import { seriesColorFor } from "../../presentation/usagePalette";
import { panelWindowCaptions, reportedAgeCaption } from "../../presentation/usageView";
import { type WindowReport } from "../../domain/usage/reportJournal";
import { windowBurn } from "../../domain/usage/windowBurn";
import { accountWindowForecasts } from "../../domain/usage/windowForecast";
import { useSettingsWrite } from "../../app/useSettings";
import { UsageBar, UsageWindowBar } from "./UsageWindowBar";
import { WindowBurn } from "./WindowBurn";
import { WindowValue } from "./WindowValue";

/**
 * The chips' anchored panel: one provider's windows with bars, their
 * lines (the run-out that beats the reset, and the reset) and the compact
 * burn sparkline. Extracted from UsageChips so the panel body
 * is testable on its own and the chips file keeps one job.
 */
export function UsagePanel({
  providers,
  openProvider,
  accounts,
  display,
  now,
  reportsByKey,
  seriesColors,
  onOpenStats,
  onClose,
  style,
}: {
  providers: AgentInfo[];
  openProvider: string;
  accounts: ReadonlyMap<string, AccountUsage>;
  display: UsageDisplay;
  now: number;
  reportsByKey: ReadonlyMap<string, readonly WindowReport[]>;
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
      {providers
        .filter((agent) => agent.id === openProvider)
        .map((agent) => {
          const account = accounts.get(agent.id);
          if (!account || account.kind !== "reported") {
            return (
              <div key={agent.id} className="usage-panel__section">
                <div className="usage-panel__provider">
                  <b>{agent.label}</b>
                  <span className="usage-panel__ago">
                    waiting for the first report
                  </span>
                </div>
              </div>
            );
          }
          // THE domain join of windows → series → forecasts; keyed by
          // window object identity, so the panelWindows re-sort below still
          // finds each row.
          const rows = accountWindowForecasts(
            agent.id,
            account,
            reportsByKey,
            now,
          );
          return (
            <div key={agent.id} className="usage-panel__section">
              <div className="usage-panel__provider">
                <b>{agent.label}</b>
                <span className="usage-panel__ago">
                  {reportedAgeCaption(account.reportedAt, now)}
                </span>
              </div>
              {panelWindows(account).map((window, i) => {
                // Same-object lookup into the join above cannot miss today
                // (panelWindows re-sorts a copy of the ARRAY, not its
                // elements) — but if that invariant ever breaks, drop the
                // ROW, not the whole popover.
                const row = rows.get(window);
                if (!row) return null;
                const { reports, forecast } = row;
                const captions = panelWindowCaptions(account, window, forecast, now);
                return (
                  <div key={i} className="usage-window">
                    <span className="usage-window__label">
                      {windowLabel(window, "long")}
                    </span>
                    <UsageWindowBar window={window} now={now} />
                    <span className="usage-window__detail">
                      <WindowValue window={window} display={display} now={now} />
                    </span>
                    {captions.length > 0 && (
                      <span className="usage-window__lines">
                        {captions.map((caption) => (
                          <small key={caption.text} className={caption.className}>
                            {caption.text}
                          </small>
                        ))}
                      </span>
                    )}
                    <WindowBurn
                      geometry={windowBurn(reports, window, forecast, now)}
                      stroke={seriesColorFor(seriesColors, agent.id)}
                      now={now}
                    />
                  </div>
                );
              })}
              {account.extraUsage && <ExtraUsageRow view={extraUsageView(account, account.extraUsage, now)} />}
            </div>
          );
        })}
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
