import { errorMessage } from "@keepdeck/plugin-api";
import type { Settings } from "../domain/settings";
import type { limitsAnnounced } from "../ipc/limits";
import { log } from "../ipc/log";
import type { usageAwardsShown, usageDigestShown } from "../ipc/usageNotices";
import type { UsageAsk } from "../ipc/usageStatus";
import { awardNoticeWords, digestNoticeWords, limitNoticeWords } from "../presentation/noticeWords";
import type { LimitsFeed } from "./limitsFeed";
import type { NotifyInput } from "./notificationCenter";

export interface NoticeCarrierDeps {
  limits: { onAsk: LimitsFeed["onAsk"]; announced: typeof limitsAnnounced };
  usage: {
    onAsk(listener: (ask: UsageAsk) => void): () => void;
    /** Notices can be shown now, or by other settings than before. */
    listens(): Promise<void>;
    awardsShown: typeof usageAwardsShown;
    digestShown: typeof usageDigestShown;
  };
  settings: {
    /** Resolves when they are loaded. Until then a notice would go out by the
     * default ones, past a user who turned them off. */
    ready(): Promise<void>;
    get(): Settings | null;
    subscribe(listener: () => void): () => void;
  };
  /** Returns whether a delivery channel accepted it (see
   * `notificationCenter.notify`). */
  notify(input: NotifyInput): boolean;
}

/** Tells the user what the core asks to be told: of a limit about to run out,
 * of awards won, of how the last week went. It answers at once whether
 * anything took the notice. What is told, when, and when again if it was
 * refused, is decided where the ask comes from. */
export function createNoticeCarrier({ limits, usage, settings, notify }: NoticeCarrierDeps): { dispose(): void } {
  let settled = false;
  let disposed = false;
  let noticeSettings: Settings["notifications"] | undefined;
  /** The awards and the weeks told of, by their tags. Asked for again, for
   * the answer came too late, they are not shown twice. */
  const told = new Set<string>();

  const sent = (target: "web:limits" | "web:usage", what: string, answer: Promise<void>): void => {
    void answer.catch((error: unknown) => log.warn(target, `${what} was not told: ${errorMessage(error)}`));
  };
  const show = (input: NotifyInput): boolean => settled && notify(input);
  function showOnce(input: NotifyInput & { tag: string }): boolean {
    if (told.has(input.tag)) return true;
    if (!show(input)) return false;
    told.add(input.tag);
    return true;
  }

  function listen(): void {
    noticeSettings = settings.get()?.notifications;
    sent("web:usage", "that notices can be shown", usage.listens());
  }

  // Settings that failed to load are the default ones for good.
  void settings.ready().catch(() => {}).then(() => {
    if (disposed) return;
    settled = true;
    listen();
  });

  const stops = [
    settings.subscribe(() => {
      if (settled && settings.get()?.notifications !== noticeSettings) listen();
    }),
    limits.onAsk((ask) => {
      if (ask.kind !== "announce") return;
      const shown = show({
        ...limitNoticeWords(ask.notice),
        icon: "⏳",
        severity: "warning",
        // The click lands on the provider cards — the curves behind this.
        source: { type: "stats", tab: "limits" },
      });
      sent("web:limits", "whether a notice was shown", limits.announced(ask.attempt, shown));
    }),
    usage.onAsk((ask) => {
      if (ask.kind === "won") {
        // The click lands on the trophy case.
        const shown = ask.awards.filter((award) => showOnce({ ...awardNoticeWords(award), source: { type: "stats", tab: "achievements" } }));
        return sent("web:usage", "which awards were shown", usage.awardsShown(ask.attempt, shown.map(({ id }) => id)));
      }
      if (ask.kind !== "weekOver") return;
      const words = digestNoticeWords(ask.digest);
      const shown = words !== null && showOnce({ title: words.title, body: words.body, tag: words.tag, source: { type: "stats", tab: "weekly", week: words.week } });
      sent("web:usage", "whether the weekly report was shown", usage.digestShown(ask.attempt, shown));
    }),
  ];

  return {
    dispose() {
      disposed = true;
      for (const stop of stops) stop();
    },
  };
}
