import { memo } from "react";

/**
 * The Statistics chart's code, a chunk of its own: recharts is the bundle's
 * single largest dependency (+45% gzip over the whole app), parsed at cold
 * launch if imported statically — for a chart behind a dialog tab.
 *
 * The ONE import of it, for the tab and for the early fetch alike. The chart
 * is drawn again only for a new view: the tab renders with every limits
 * reading, and laying the bars out is most of what a render of it costs.
 */
export async function loadUsageChart() {
  const { UsageChart } = await import("./UsageChart");
  return { default: memo(UsageChart) };
}

/** Long enough for the deck to stand and its first agents to speak; WebKit
 * has no `requestIdleCallback` to ask. */
const QUIET_AFTER_MS = 2_000;

/** Fetch the chart's code once the app has started, so the first opening of
 * Statistics does not wait for it. A fetch that fails is nobody's news: the
 * tab asks again when it opens, and says so if that fails too. */
export function fetchUsageChartEarly(): void {
  setTimeout(() => void loadUsageChart().catch(() => {}), QUIET_AFTER_MS);
}
