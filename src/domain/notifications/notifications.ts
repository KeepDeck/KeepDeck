import type { StatsTab } from "../usage/statsTabs";
import type { WorkspaceRef } from "../workspaceInstance";

/**
 * Notifications — the domain model and pure transforms behind the
 * notification center (`src/app/notificationCenter.ts`).
 *
 * A notification is a fact ("this pane's agent crashed", "an update is
 * available") with an origin; everything about HOW it reaches the user —
 * system banner vs the in-app center, suppression while the source is on
 * screen, spam control — is decided here as pure functions and executed by
 * the app-layer owner. Persistence: none — the list is runtime state, the
 * OS notification center keeps its own history.
 */

/** Where a notification came from. The origin drives navigation on click; the
 * host constructs it — a plugin cannot claim a pane origin or another
 * plugin's id. */

export type NotificationWorkspace = WorkspaceRef;

export type NotificationSource =
  | {
      type: "pane";
      workspace: NotificationWorkspace;
      paneId: string;
    }
  | {
      type: "plugin";
      pluginId: string;
      workspace?: NotificationWorkspace;
      viewId?: string;
    }
  | { type: "app" }
  | { type: "review"; workspace: NotificationWorkspace; review: string; publication: string; number: number }
  /** Opens the Statistics dialog, optionally on a named tab — achievement
   * unlocks land on the trophy case, not in Settings — and, for the weekly
   * digest, on the week it reports (its Monday's day ordinal). Typed
   * vocabulary: renaming a tab breaks producers at compile time instead of
   * silently rerouting every deep link to Overview. */
  | { type: "stats"; tab?: StatsTab; week?: number }
  /** An artifacts event: first publish, or a canvas removed. The click
   * target is EXTERNAL (the system browser via the openUrl IPC) — no
   * in-app surface is claimed. IDENTIFIERS only, never a URL: the URL is
   * session-scoped (ephemeral port), identity is the durable form; the
   * router resolves the live URL at click time. `artifactId` absent or
   * dead → the workspace INDEX; resolution failure → silent no-op. */
  | { type: "artifacts"; workspace: NotificationWorkspace; artifactId?: string }
  /** A task event on a workspace's board: put there by an agent, moved
   * along the ladder, or a change withdrawn. The click target is the Tasks
   * dialog on that task — or on the board, for one about no single task;
   * identifiers only: the router resolves the live workspace at click time
   * and opens the dialog focused on the id. */
  | { type: "tasks"; workspace: NotificationWorkspace; taskId: string | null };

export type NotificationSeverity = "info" | "warning" | "error";

/** How loud an entry is, as whoever raised it says: `history` is kept to be
 * read back and calls nobody — it lands read, with no banner; `urgent` is
 * never lost behind another entry's banner. */
export type NotificationWeight = "urgent" | "news" | "history";

/** The voice a banner belongs to, and how long it is quiet after one. */
export interface BannerPause {
  key: string;
  ms: number;
}

/** What a list says of an event of a task, part by part: the title and the
 * body are the banner's. */
export interface TaskLine {
  /** Null when the board does not have the task. */
  team: string | null;
  who: string;
  what: string;
  /** The task's title — or, of a change withdrawn, why it was. */
  title: string;
  /** Where the task stood after it, as the board spells it; null for a
   * change that was not made. */
  status: string | null;
}

/** Shadows the DOM global of the same name on purpose (user decision) —
 * always import it; the shapes are incompatible enough that a missed import
 * fails to typecheck. */
export interface Notification {
  id: string;
  title: string;
  body?: string;
  /** Optional emoji glyph rendered in place of the severity dot — an
   * achievement badge carries its own icon into the bell. */
  icon?: string;
  severity: NotificationSeverity;
  source: NotificationSource;
  /** A task's event, for a list to lay out its own way. */
  task?: TaskLine;
  /** Replace-not-stack key (the Web Notifications `tag` semantics): a new
   * notification with the same tag replaces the previous one instead of
   * piling up — a flapping source holds one slot, not a column. */
  tag?: string;
  /** Epoch ms of creation. */
  at: number;
  /** Epoch ms when the user saw it in the center; unset = unread. */
  readAt?: number;
}

/** Center history cap — enough to scroll back a busy day, small enough to
 * never matter for memory. The oldest read entries fall off first. */
export const NOTIFICATIONS_CAP = 200;

/** Minimum quiet time between system banners for the same flapping unit:
 * a source re-announcing faster than this keeps landing in the center but
 * stops hammering the OS. */
export const BANNER_COOLDOWN_MS = 5_000;

/**
 * The unit the banner cooldown lives on — decoupled from the list's
 * replace key on purpose. A tagged entry cools on its tag (a tagged series
 * is one voice); an UNTAGGED one cools on its source, so a pane emitting
 * a stream of separate history entries must not banner per entry. Keys are
 * opaque strings compared for identity only.
 */
export function bannerCooldownKey(
  notification: Pick<Notification, "tag" | "source">,
): string {
  // A board is one voice even though every task on it keeps its own
  // line in the list: its entries are tagged per task (the replace key),
  // and letting that tag name the cooldown bannered once per task moved —
  // a team moving ten tasks at once raised ten OS banners.
  if (notification.source.type === "tasks") return `tasks:${notification.source.workspace.id}`;
  if (notification.tag !== undefined) return `tag:${notification.tag}`;
  const { source } = notification;
  switch (source.type) {
    case "pane":
      // Pane ids are minted from one deck-wide sequence, unique for the
      // app's lifetime — the pane alone names the flapping unit.
      return `pane:${source.paneId}`;
    case "plugin":
      return `plugin:${source.pluginId}`;
    case "artifacts":
      // An artifacts event's flapping unit is its workspace — two panes
      // publishing in one workspace are one voice for the cooldown.
      return `artifacts:${source.workspace.id}`;
    case "review":
      return "review";
    case "stats":
      return "stats";
    case "app":
      return "app";
  }
}

/** The pause after a banner of `notification`: its unit's own — but what is
 * urgent about a task waits only for what is urgent about the same task. */
export function bannerPause(notification: Pick<Notification, "tag" | "source">, weight: NotificationWeight): BannerPause {
  const unit = bannerCooldownKey(notification);
  const { source } = notification;
  const key = weight === "urgent" && source.type === "tasks" ? `${unit}:urgent:${source.taskId ?? ""}` : unit;
  return { key, ms: BANNER_COOLDOWN_MS };
}

/**
 * Add `next` to the list (newest first). A same-tag predecessor is removed —
 * replaced, not stacked — and the newcomer is read or not by itself, even
 * if the old entry had been read (it is NEWS again). Past the cap the
 * oldest read entry goes, and an unread one only when none was read.
 */
export function addNotification(
  items: readonly Notification[],
  next: Notification,
): readonly Notification[] {
  const kept =
    next.tag === undefined
      ? items
      : items.filter((n) => n.tag !== next.tag);
  if (kept.length < NOTIFICATIONS_CAP) return [next, ...kept];
  const goes = kept.reduce((found, n, at) => (n.readAt === undefined ? found : at), -1);
  return [next, ...kept.filter((_, at) => at !== (goes === -1 ? kept.length - 1 : goes))];
}

/** Mark one notification read. Returns the same array when nothing changed
 * (unknown id, already read) so subscribers skip a render. */
export function markRead(
  items: readonly Notification[],
  id: string,
  at: number,
): readonly Notification[] {
  const index = items.findIndex((n) => n.id === id && n.readAt === undefined);
  if (index === -1) return items;
  const next = [...items];
  next[index] = { ...items[index], readAt: at };
  return next;
}

/** Mark read every unread entry `match` picks. Same-reference no-op when
 * it picks none, so subscribers skip a render. */
export function markReadWhere(
  items: readonly Notification[],
  match: (n: Notification) => boolean,
  at: number,
): readonly Notification[] {
  const picked = (n: Notification) => n.readAt === undefined && match(n);
  if (!items.some(picked)) return items;
  return items.map((n) => (picked(n) ? { ...n, readAt: at } : n));
}

/** Mark everything read. Same-reference no-op when nothing was unread. */
export function markAllRead(
  items: readonly Notification[],
  at: number,
): readonly Notification[] {
  return markReadWhere(items, () => true, at);
}

/** A task event about THIS workspace lifetime's board — matched on the
 * instance as well as the id, as every lifetime reference is: a board of a
 * workspace that was closed is not this one's. */
export function isTaskNotificationOf(
  n: Notification,
  workspace: NotificationWorkspace,
): boolean {
  return (
    n.source.type === "tasks" &&
    n.source.workspace.id === workspace.id &&
    n.source.workspace.instance === workspace.instance
  );
}

/** Remove the center's runtime history. Same-reference no-op when empty. */
export function clearNotifications(
  items: readonly Notification[],
): readonly Notification[] {
  return items.length === 0 ? items : [];
}

export function unreadCount(items: readonly Notification[]): number {
  return items.reduce((sum, n) => sum + (n.readAt === undefined ? 1 : 0), 0);
}

/** What the banner decision needs to know about the moment of arrival. */
export interface BannerContext {
  /** The app window has OS focus. */
  windowFocused: boolean;
  /** The notification's source is on screen right now (its workspace is
   * active and the pane is actually visible). Callers resolve this; pass
   * `false` when unknown — a spurious banner beats a swallowed one. */
  sourceVisible: boolean;
  /** When this voice last produced a banner, if ever. */
  lastBannerAt?: number;
  /** How long it is quiet after one. */
  pauseMs: number;
  now: number;
}

/**
 * Whether the user is looking at the notification's source surface right
 * now — the one suppression the banner decision has, and the same fact
 * that makes an entry land already read: an event watched where it
 * happened is history, not news, and must not grow the unread badge.
 * Callers resolve `sourceVisible`; pass `false` when unknown.
 */
export function seenInPlace(
  ctx: Pick<BannerContext, "windowFocused" | "sourceVisible">,
): boolean {
  return ctx.windowFocused && ctx.sourceVisible;
}

/**
 * Whether a notification earns a system banner. Two suppressions only:
 * the source is literally on screen (the pane already shows its own card —
 * a banner would point at what the user is looking at), or the same tag
 * bannered within the cooldown window.
 */
export type BannerVerdict = "banner" | "seen-in-place" | "cooldown";

/** WHY a banner is or is not sent — the reason is part of the contract:
 * "seen-in-place" means the user is looking at the source surface, which
 * delivery accounting treats as delivered, while "cooldown" reached nobody
 * this time. Callers must consume the verdict, never re-derive a reason
 * from the context. */
export function bannerVerdict(ctx: BannerContext): BannerVerdict {
  if (seenInPlace(ctx)) return "seen-in-place";
  if (
    ctx.lastBannerAt !== undefined &&
    ctx.now - ctx.lastBannerAt < ctx.pauseMs
  ) {
    return "cooldown";
  }
  return "banner";
}
