import { errorMessage } from "@keepdeck/plugin-api";
import type { limitsAnnounced } from "../ipc/limits";
import { log } from "../ipc/log";
import { limitNoticeWords } from "../presentation/noticeWords";
import type { LimitsFeed } from "./limitsFeed";
import type { NotifyInput } from "./notificationCenter";

export interface NoticeCarrierDeps {
  feed: Pick<LimitsFeed, "onAsk">;
  announced: typeof limitsAnnounced;
  /** Resolves when user settings are loaded. Until then a notice would go
   * out by the default settings, past a user who turned them off. */
  settingsReady(): Promise<void>;
  /** Returns whether a delivery channel accepted it (see
   * `notificationCenter.notify`). */
  notify(input: NotifyInput): boolean;
}

/** Tells the user of a limit about to run out when asked, and answers at once
 * whether anything took the notice. One refused is asked for again; when, and
 * for which limit, is decided where the limits are kept. */
export function createNoticeCarrier(deps: NoticeCarrierDeps): { dispose(): void } {
  let settled = false;
  // Settings that failed to load are the default ones for good.
  void deps.settingsReady().catch(() => {}).then(() => {
    settled = true;
  });

  const stop = deps.feed.onAsk((ask) => {
    if (ask.kind !== "announce") return;
    const shown =
      settled &&
      deps.notify({
        ...limitNoticeWords(ask.notice),
        icon: "⏳",
        severity: "warning",
        // The click lands on the provider cards — the curves behind this.
        source: { type: "stats", tab: "limits" },
      });
    void deps.announced(ask.attempt, shown).catch((error: unknown) => {
      log.warn("web:limits", `whether a notice was shown was not told: ${errorMessage(error)}`);
    });
  });

  return { dispose: stop };
}
