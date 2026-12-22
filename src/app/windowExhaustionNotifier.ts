import {
  foldExhaustionAlerts,
  type ExhaustionAlerts,
} from "../domain/usage/exhaustionAlerts";
import type { AccountUsage } from "../domain/usage";
import type { NotifyInput } from "./notificationCenter";
import type { WindowReportsSnapshot } from "./windowReportJournal";

/**
 * Announces windows on pace to run out — the delivery shell around the
 * domain's [`foldExhaustionAlerts`]: every report-journal emit and a slow
 * clock tick (a forecast can turn critical purely by time passing) run one
 * fold; what it returns is notified, and nothing else is decided here.
 * An app-lifetime service owned by the runtime, shaped like
 * `achievementNotifier`: injected dependencies, tests build instances over
 * fakes.
 *
 * The alarm memory is process-local on purpose: a restart into a window
 * still burning hot re-announces it — an alarm is a CONDITION, unlike an
 * achievement, which is an event that must congratulate exactly once.
 */

export interface WindowExhaustionNotifierDeps {
  /** Resolves when user settings are loaded. The same race guard as the
   * achievement notifier: notify() falls back to DEFAULT prefs while
   * settings are in flight, and a boot alarm must not banner past a user
   * who disabled notifications. */
  settingsReady(): Promise<void>;
  /** Whether the user was told (see [`notificationCenter.notify`]). */
  notify(input: NotifyInput): Promise<boolean>;
  journal: {
    getSnapshot(): WindowReportsSnapshot;
    subscribe(listener: () => void): () => void;
  };
  usage: {
    getSnapshot(): { accounts: ReadonlyMap<string, AccountUsage> };
  };
  now?(): number;
}

/** The slow tick that catches time-driven edges (outAt drifting inside the
 * critical hour with no new report). One minute: far finer than the hour
 * threshold it guards, far coarser than render clocks. */
const FORECAST_TICK_MS = 60_000;

export function createWindowExhaustionNotifier(
  deps: WindowExhaustionNotifierDeps,
): { dispose(): void } {
  const now = deps.now ?? (() => Date.now());
  let alerts: ExhaustionAlerts = new Map();
  let ready = false;
  let disposed = false;

  /** Forget the alarm for `key`, which nobody was told of, so the next fold
   * sounds it anew. This deliberately edits the domain's record from the
   * shell — delivery is the shell's fact, and deleting the WHOLE record is
   * lossless retry semantics: a re-fire re-derives it entirely from that
   * fold's own inputs. */
  const disarm = (key: string) => {
    const armed = new Map(alerts);
    armed.delete(key);
    alerts = armed;
  };

  const check = () => {
    if (disposed || !ready) return;
    const journal = deps.journal.getSnapshot();
    if (!journal.ready) return;
    const fold = foldExhaustionAlerts(
      alerts,
      deps.usage.getSnapshot().accounts,
      journal.byKey,
      now(),
    );
    // Armed as it is handed over: the answer can take a while, and the folds
    // until then must not sound the same alarm again.
    alerts = fold.alerts;
    for (const notice of fold.notices) {
      void deps
        .notify({
          title: notice.title,
          body: notice.body,
          icon: "⏳",
          severity: "warning",
          // The click lands on the provider cards — the burn curves and the
          // full caption behind this alarm.
          source: { type: "stats", tab: "limits" },
          // Namespaced like every host tag (achievement:, pane:, app:) — the
          // raw journal key stays the DOMAIN identity; the tag is delivery's.
          tag: `exhaustion:${notice.key}`,
        })
        .then((told) => {
          if (!told) disarm(notice.key);
        });
    }
  };

  const unsubscribe = deps.journal.subscribe(check);
  const tick = setInterval(check, FORECAST_TICK_MS);
  void deps
    .settingsReady()
    .catch(() => undefined)
    .then(() => {
      if (disposed) return;
      ready = true;
      check();
    });

  return {
    dispose() {
      disposed = true;
      clearInterval(tick);
      unsubscribe();
    },
  };
}
