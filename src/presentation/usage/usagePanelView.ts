import type { UsageDisplay } from "../../domain/settings";
import type { WindowStanding } from "../../ipc/generated/limits/WindowStanding";
import { burnPlot, type BurnGeometry } from "./burnPlot";
import { extraUsageView, type ExtraUsageView } from "./extraUsageView";
import type { LimitChip } from "./limitChips";
import { panelWindows, windowKey, windowNames } from "./limitWindows";
import { panelWindowCaptions, reportedAgeCaption, windowValue, type ToneText } from "./limitWords";

/** The panel a chip opens: the one agent's limits, settled. */
export interface UsagePanelView {
  /** The agent's name. */
  label: string;
  /** When its account last reported, or that it has not yet. */
  status: string;
  windows: PanelWindowView[];
  /** Money the account can spend beyond its plan, when it has any. */
  extraUsage: ExtraUsageView | null;
}

export interface PanelWindowView {
  id: string;
  label: string;
  /** For the shared bar, which colours itself. */
  window: WindowStanding;
  value: ToneText;
  /** What stands under it, one per line. */
  captions: ToneText[];
  /** Its sparkline, once there is a curve to draw. */
  burn: BurnGeometry | null;
}

export function usagePanelView({ agent, limits }: LimitChip, now: number, display: UsageDisplay): UsagePanelView {
  if (limits === undefined) return { label: agent.label, status: "waiting for the first report", windows: [], extraUsage: null };
  const { windows, extraUsage } = limits.account;
  const nameOf = windowNames(windows);
  return {
    label: agent.label,
    status: reportedAgeCaption(limits.reportedAt, now),
    windows: panelWindows(windows).map((window) => ({
      id: windowKey(window),
      label: nameOf(window, "long"),
      window,
      value: windowValue(window, display),
      captions: panelWindowCaptions(limits, window, now),
      burn: burnPlot(window, now),
    })),
    extraUsage: extraUsage ? extraUsageView(limits, extraUsage, now) : null,
  };
}
