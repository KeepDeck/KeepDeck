import {
  addNotification,
  bannerPause,
  bannerVerdict,
  clearNotifications,
  markAllRead,
  markRead,
  markReadWhere,
  seenInPlace,
  type BannerPause,
  type Notification,
  type NotificationSeverity,
  type NotificationSource,
  type NotificationWeight,
  type TaskLine,
} from "../domain/notifications";
import { DEFAULT_SETTINGS } from "../domain/settings";
import { sendSystemNotification } from "../ipc/notify";
import { getSettings } from "./settingsManager";
import { isWindowFocused } from "./windowFocus";

/**
 * The owner of the notification list — one per app, outside React, like
 * `settingsManager`. Everything that wants the user's attention funnels
 * through [`notify`]: internal producers (agent crash, spawn failure, an
 * available update) and — via the plugin host — `ctx.notify`. Delivery
 * honors the `notifications` settings: the list feeds the in-app bell, the
 * banner rule decides the OS side.
 *
 * The list is runtime state only; the OS notification center keeps its own
 * history, and ours ends with the process.
 */

export interface NotifyInput {
  title: string;
  body?: string;
  /** Emoji glyph shown in place of the severity dot; see
   * [`Notification.icon`]. */
  icon?: string;
  /** Defaults to `info`. */
  severity?: NotificationSeverity;
  /** Defaults to `news`. */
  weight?: NotificationWeight;
  /** The pause between its banners, when it is not its source's own. */
  pause?: BannerPause;
  source: NotificationSource;
  /** What a line about a task is made of; see [`Notification.task`]. */
  task?: TaskLine;
  /** Replace-not-stack key; see [`Notification.tag`]. */
  tag?: string;
}

export interface NotificationCenter {
  notify(input: NotifyInput): Promise<boolean>;
  getNotifications(): readonly Notification[];
  subscribeNotifications(listener: () => void): () => void;
  markNotificationRead(id: string): void;
  markAllNotificationsRead(): void;
  /** Mark read every unread entry `match` picks — what a surface does when
   * it shows the person what those entries were about. */
  markNotificationsReadWhere(match: (n: Notification) => boolean): void;
  clearAllNotifications(): void;
  /** What the banner `id` told of, handed over once; null for one this run
   * did not send, or sent too long ago. */
  takeBanner(id: string): Notification | null;
  setSourceVisibilityProbe(
    probe: ((source: NotificationSource) => boolean) | null,
  ): void;
}

/** Last banner time per cooldown key (tag, else source) — the cooldown's
 * memory. Bounded: pane ids mint forever, so without a cap this would grow
 * for the app's lifetime. Insertion order ≈ recency here (a key re-banners
 * via delete+set), so evicting the first key sheds the coldest cooldown —
 * at worst one long-dead key gets a redundant banner instead of a
 * suppressed one. */
const BANNER_COOLDOWN_KEYS_MAX = 512;

/** How many banners sent are remembered for a click on one: macOS keeps them
 * for as long as the person leaves them there. */
const BANNERS_KEPT = 256;

/** Drops the entry set first once `map` holds more than `max`. */
function holdTo<T>(map: Map<string, T>, max: number): void {
  if (map.size <= max) return;
  const oldest = map.keys().next();
  if (!oldest.done) map.delete(oldest.value);
}

/** Build one app-lifetime notification owner. Tests and embedded surfaces use
 * fresh instances instead of mutating a process singleton through reset-only
 * production API. */
export function createNotificationCenter(): NotificationCenter {
  let items: readonly Notification[] = [];
  let seq = 0;
  const listeners = new Set<() => void>();
  const lastBannerAt = new Map<string, number>();
  /** What each banner sent told of, apart from the list: "system" mode has
   * no list, and one cleared must not take the banner's answer with it. */
  const banners = new Map<string, Notification>();
  /** Resolves whether a source is on screen right now; owned by the view root
   * (it knows the active workspace and pane visibility). Unset = not visible,
   * the direction that shows a possibly-redundant banner rather than
   * swallowing a needed one. */
  let sourceVisible: ((source: NotificationSource) => boolean) | null = null;

  function emit(): void {
    for (const listener of [...listeners]) listener();
  }

  function setSourceVisibilityProbe(
    probe: ((source: NotificationSource) => boolean) | null,
  ): void {
    sourceVisible = probe;
  }

  /** Post a notification. Honors the master switch, the delivery mode and
   * per-plugin mutes; decides the OS banner via the domain rule. The entry
   * is in the list once the call returns; the promise says whether the user
   * was TOLD — false means they could not have seen it (disabled, muted, a
   * banner macOS did not show), which the notice carrier passes on, so
   * that an award is told again later instead of being lost forever.
   * In the list it is told at once; by a banner alone, once macOS has
   * answered — the first time, once the person has. Never rejects. */
  async function notify(input: NotifyInput): Promise<boolean> {
    const prefs =
      getSettings()?.notifications ?? DEFAULT_SETTINGS.notifications;
    if (!prefs.enabled) return false;
    if (
      input.source.type === "plugin" &&
      prefs.mutedPlugins.includes(input.source.pluginId)
    ) {
      return false;
    }
    const now = Date.now();
    // The watched-ness of an event is a fact about the MOMENT, independent
    // of delivery mode: it suppresses the banner (the verdict's own rule)
    // and — in every mode that keeps a list — lands the entry already
    // read, so a pane the user is staring at cannot grow the unread badge.
    // Without this, per-event history would pile unread entries for turns
    // the user watched happen in front of them.
    const bannerCtx = {
      windowFocused: isWindowFocused(),
      sourceVisible: sourceVisible?.(input.source) ?? false,
    } as const;
    const weight = input.weight ?? "news";
    const read = weight === "history" || seenInPlace(bannerCtx);
    seq += 1;
    const notification: Notification = {
      id: `ntf-${seq}`,
      title: input.title,
      body: input.body,
      ...(input.icon !== undefined ? { icon: input.icon } : {}),
      severity: input.severity ?? "info",
      source: input.source,
      ...(input.task !== undefined ? { task: input.task } : {}),
      tag: input.tag,
      at: now,
      ...(read ? { readAt: now } : {}),
    };
    // Honest delivery accounting: the answer states whether the user was
    // actually reached, channel by channel — callers that PERSIST a delivery
    // decision (the core, by the notice carrier) depend on it.
    let delivered = false;
    let shown: Promise<boolean> | null = null;
    if (prefs.mode !== "system") {
      items = addNotification(items, notification);
      emit();
      delivered = true;
    }
    if (input.source.type !== "review" && prefs.mode !== "app" && weight !== "history") {
      const pause = input.pause ?? bannerPause(notification, weight);
      const verdict = bannerVerdict({
        ...bannerCtx,
        now,
        // A miss is undefined — exactly the verdict's "never bannered".
        lastBannerAt: lastBannerAt.get(pause.key),
        pauseMs: pause.ms,
      });
      if (verdict === "seen-in-place") {
        // The user is looking at the source surface: the event announced
        // itself in place, so it counts as delivered — otherwise system mode
        // would re-banner an award the user watched land. Cooldown
        // suppression stays undelivered: nothing reached the user THIS time.
        delivered = true;
      }
      if (verdict === "banner") {
        lastBannerAt.delete(pause.key); // re-set → back of the order
        lastBannerAt.set(pause.key, now);
        holdTo(lastBannerAt, BANNER_COOLDOWN_KEYS_MAX);
        // Not the entry's own id, which starts anew at every launch: a banner
        // of an earlier run would open another one's.
        const id = crypto.randomUUID();
        banners.set(id, notification);
        holdTo(banners, BANNERS_KEPT);
        shown = sendSystemNotification({
          id,
          // The OS banner has no icon slot of ours — the emoji rides the title.
          title: notification.icon !== undefined ? `${notification.icon} ${notification.title}` : notification.title,
          body: notification.body,
          tag: notification.tag,
        }).then((told) => {
          // Nobody can open a banner that was not shown.
          if (!told) banners.delete(id);
          return told;
        });
      }
    }
    return delivered || (shown !== null && (await shown));
  }

  /** The live list, newest first (stable between changes — the
   * `useSyncExternalStore` snapshot contract). */
  function getNotifications(): readonly Notification[] {
    return items;
  }

  function markNotificationRead(id: string): void {
    const next = markRead(items, id, Date.now());
    if (next === items) return;
    items = next;
    emit();
  }

  function markAllNotificationsRead(): void {
    const next = markAllRead(items, Date.now());
    if (next === items) return;
    items = next;
    emit();
  }

  function markNotificationsReadWhere(match: (n: Notification) => boolean): void {
    const next = markReadWhere(items, match, Date.now());
    if (next === items) return;
    items = next;
    emit();
  }

  /** Empty only the in-app history. Banner cooldowns deliberately survive:
   * clearing history is not an answer to anything, and a source that goes
   * on flapping right after a clear must not escape its cooldown window. */
  function clearAllNotifications(): void {
    const next = clearNotifications(items);
    if (next === items) return;
    items = next;
    emit();
  }

  function takeBanner(id: string): Notification | null {
    const told = banners.get(id) ?? null;
    banners.delete(id);
    return told;
  }

  /** Notify on every list change (the `useSyncExternalStore` contract). */
  function subscribeNotifications(listener: () => void): () => void {
    listeners.add(listener);
    return () => {
      listeners.delete(listener);
    };
  }

  return {
    notify,
    getNotifications,
    subscribeNotifications,
    markNotificationRead,
    markAllNotificationsRead,
    markNotificationsReadWhere,
    clearAllNotifications,
    takeBanner,
    setSourceVisibilityProbe,
  };
}

/** The production app's single notification owner. Named verb exports keep the
 * existing producer API narrow; consumers that need isolation inject an
 * independently created owner. */
export const notificationCenter = createNotificationCenter();
export const notify = notificationCenter.notify;
export const getNotifications = notificationCenter.getNotifications;
export const subscribeNotifications =
  notificationCenter.subscribeNotifications;
export const markNotificationRead = notificationCenter.markNotificationRead;
export const markAllNotificationsRead =
  notificationCenter.markAllNotificationsRead;
export const markNotificationsReadWhere = notificationCenter.markNotificationsReadWhere;
export const clearAllNotifications = notificationCenter.clearAllNotifications;
export const setSourceVisibilityProbe =
  notificationCenter.setSourceVisibilityProbe;
