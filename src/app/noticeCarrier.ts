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
  /** Whether the user was told (see `notificationCenter.notify`). */
  notify(input: NotifyInput): Promise<boolean>;
}

/** Tells the user what the core asks to be told: of a limit about to run out,
 * of awards won, of how the last week went. It answers whether the user was
 * told as soon as that is known: a banner waits for macOS, which may wait for
 * the user. What is told, when, and when again if it was
 * refused, is decided where the ask comes from. */
export function createNoticeCarrier({ limits, usage, settings, notify }: NoticeCarrierDeps): { dispose(): void } {
  let settled = false;
  let disposed = false;
  let noticeSettings: Settings["notifications"] | undefined;
  /** Whether the user was told of an award or a week, by its tag: known, or
   * still waited for. Asked for again, for the answer came too late, it is not
   * shown twice; one they were not told of is forgotten. */
  const told = new Map<string, Promise<boolean>>();

  const sent = (target: "web:limits" | "web:usage", what: string, answer: Promise<void>): void => {
    void answer.catch((error: unknown) => log.warn(target, `${what} was not told: ${errorMessage(error)}`));
  };
  const show = async (input: NotifyInput): Promise<boolean> => settled && notify(input);
  function showOnce(input: NotifyInput & { tag: string }): Promise<boolean> {
    const known = told.get(input.tag);
    if (known !== undefined) return known;
    const shown = show(input).then((shown) => {
      if (!shown) told.delete(input.tag);
      return shown;
    });
    told.set(input.tag, shown);
    return shown;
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
      sent("web:limits", "whether a notice was shown", shown.then((shown) => limits.announced(ask.attempt, shown)));
    }),
    usage.onAsk((ask) => {
      if (ask.kind === "won") {
        // The click lands on the trophy case.
        const answers = Promise.all(ask.awards.map((award) => showOnce({ ...awardNoticeWords(award), source: { type: "stats", tab: "achievements" } })));
        const answer = answers.then((shown) => usage.awardsShown(ask.attempt, ask.awards.filter((_, at) => shown[at]).map(({ id }) => id)));
        return sent("web:usage", "which awards were shown", answer);
      }
      if (ask.kind !== "weekOver") return;
      const words = digestNoticeWords(ask.digest);
      const shown =
        words === null
          ? Promise.resolve(false)
          : showOnce({ title: words.title, body: words.body, tag: words.tag, source: { type: "stats", tab: "weekly", week: words.week } });
      sent("web:usage", "whether the weekly report was shown", shown.then((shown) => usage.digestShown(ask.attempt, shown)));
    }),
  ];

  return {
    dispose() {
      disposed = true;
      for (const stop of stops) stop();
    },
  };
}
