import { listen, type Event } from "@tauri-apps/api/event";
import type { BridgeReport } from "./bridgeReport";
import { watchIpcCallback } from "./ipcCallbacks";

/**
 * What a pane's agent said of itself: rate-limit windows, tokens, cost, the
 * model it runs on. It comes from a reporter armed at spawn, through the CLI
 * bridge, or from the pane's session file; the payload passes through
 * verbatim. The constant mirrors `AGENT_REPORT_EVENT` in
 * src-tauri/src/bridge/wire.rs.
 */
export const AGENT_REPORT_EVENT = "deck://agent/report";

/** Subscribe to the reports; resolves to the unlisten function. */
export async function onAgentReport(
  handler: (report: BridgeReport) => void,
  restored: () => void,
): Promise<() => void> {
  const receive = (event: Event<BridgeReport>) => {
    // A reply already in flight for a displaced callback is not an event.
    if (event?.event === AGENT_REPORT_EVENT) handler(event.payload);
  };
  const listening = listen(AGENT_REPORT_EVENT, receive);
  // Capture the callback installed synchronously by listen, before the
  // native registration answers and other invocations can use the slot.
  const stop = watchIpcCallback(receive, restored);
  try {
    const unlisten = await listening;
    return () => {
      stop();
      unlisten();
    };
  } catch (error) {
    stop();
    throw error;
  }
}
