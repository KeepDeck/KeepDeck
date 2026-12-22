/**
 * What the bell's list says of each notification: the sign before it, its
 * two lines, its age and the tip that holds all of it whole. A task's line
 * says where and who first, then what happened; any other keeps its own
 * title and body.
 */
import type { StatusRingProps } from "@keepdeck/ui-kit/StatusRing";
import type { Workspace } from "../domain/deck";
import { isTaskNotificationOf, type Notification, type NotificationSeverity } from "../domain/notifications";
import { formatAge, formatTimestamp } from "../domain/usage";
import { whereAndWho } from "./tasks/notificationWords";
import { statusMark } from "./tasks/taskRowView";
import { isStatus } from "./tasks/words";

/** The workspaces a line can be of, and the one on screen. */
export interface BellPlaces {
  workspaces: readonly Pick<Workspace, "id" | "instance" | "name">[];
  onScreen: string | null;
}

/** The sign before a line: the task's status after the move, the
 * notification's own emoji, or a dot for what is not routine. */
export type BellSign = { kind: "ring"; ring: StatusRingProps } | { kind: "icon"; icon: string } | { kind: "dot"; tone: Exclude<NotificationSeverity, "info"> };

export interface BellRow {
  notification: Notification;
  unread: boolean;
  /** Null for routine news with nothing to show. */
  sign: BellSign | null;
  /** Two pieces, `who` on a line of its own when one has no room for both. */
  first: { text: string; who: string | null };
  /** `what` is what happened; `text` follows it. Shortened past three
   * lines. */
  second: { what: string | null; text: string } | null;
  age: string;
  /** Line by line, nothing shortened. */
  tip: string[];
}

export function bellRow(notification: Notification, places: BellPlaces, now: number): BellRow {
  const { task, title, body, at } = notification;
  const shared = { notification, unread: notification.readAt === undefined, sign: signOf(notification), age: formatTimestamp(at, now) };
  const ago = formatAge(at, now, "ago");
  if (task === undefined) {
    return { ...shared, first: { text: title, who: null }, second: body === undefined ? null : { what: null, text: body }, tip: [title, ...(body === undefined ? [] : [body]), ago] };
  }
  const workspace = places.workspaces.find((candidate) => isTaskNotificationOf(notification, candidate));
  // The bell is every workspace's: another one's line says whose it is.
  const elsewhere = workspace !== undefined && workspace.id !== places.onScreen ? workspace.name : null;
  const place = [elsewhere, task.team].filter((part) => part !== null).join(" · ");
  return {
    ...shared,
    first: { text: place === "" ? "" : `${place}, `, who: task.who },
    second: { what: task.what, text: ` · ${task.title}` },
    tip: [[...(workspace === undefined ? [] : [workspace.name]), whereAndWho(task)].join(" · "), task.what, task.title, ago],
  };
}

function signOf({ task, icon, severity }: Notification): BellSign | null {
  if (task !== undefined && task.status !== null && isStatus(task.status)) return { kind: "ring", ring: statusMark(task.status) };
  if (icon !== undefined) return { kind: "icon", icon };
  return severity === "info" ? null : { kind: "dot", tone: severity };
}
