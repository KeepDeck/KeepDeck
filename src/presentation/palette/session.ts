import type { TouchedTask } from "../../ipc/generated/tasks/TouchedTask";
import type { GoToPlace } from "../goTo/goToView";
import type { SpotlightPick } from "../tasks/spotlightView";

export const modes = ["Go to", "Tasks"] as const;
export type Mode = (typeof modes)[number];

export interface Scope {
  wsId: string;
  teamId: string;
  role?: string;
}

export type Field = "status" | "priority" | "assignee" | "label";
export type Page =
  | { kind: "root" }
  | { kind: "members" | "manage" | "rename" | "assign" | "create"; scope: Scope }
  | { kind: "tasks"; scope: Scope }
  | { kind: "task" | "preview"; uid: string; life: number; assignmentV: number }
  | { kind: "field"; uid: string; life: number; assignmentV: number; field: Field };

export type Choice =
  | { kind: "navigate"; place: GoToPlace }
  | { kind: "step"; page: Page; text?: string }
  | { kind: "found"; value: string }
  | { kind: "tracker"; pick: SpotlightPick }
  | { kind: "open"; uid: string }
  | { kind: "rename"; scope: Scope }
  | { kind: "create"; scope: Scope }
  | { kind: "write"; uid: string; field: Field; value: string; chosen: boolean }
  | { kind: "toggle" };

export interface Frame {
  mode: Mode;
  page: Page;
  text: string;
  row: string | null;
  back: Frame | null;
}

export interface Session {
  current: Frame;
  saved: Partial<Record<Mode, Frame>>;
}

export function start(mode: Mode, text = "", row: string | null = null): Session {
  return { current: { mode, page: { kind: "root" }, text, row, back: null }, saved: {} };
}

function savedDraft(session: Session): Frame | undefined {
  const tasks = session.saved.Tasks;
  return tasks?.page.kind === "create" ? tasks : undefined;
}

export function enter(session: Session, row: string, page: Page, text = ""): Session {
  const from = session.current;
  const mode = page.kind === "members" || page.kind === "manage" || page.kind === "rename" ? "Go to" : "Tasks";
  const saved = { ...session.saved };
  if (page.kind === "create") {
    // An explicit choice sets the destination even when reusing the title.
    text ||= savedDraft(session)?.text ?? "";
    delete saved.Tasks;
  }
  return { current: { mode, page, text, row: null, back: { ...from, row } }, saved };
}

export function switchMode(session: Session, requested: string | number, row: string | null): Session {
  const { current, saved } = session;
  const mode = typeof requested === "string" ? modes.find((name) => name === requested)
    : modes[(modes.indexOf(current.mode) + requested + modes.length) % modes.length];
  if (!mode) return session;
  let root = current;
  while (root.back) root = root.back;
  if (mode === current.mode) return session;
  const next = saved[mode] ?? (root.mode === mode ? root : start(mode, root.text).current);
  // A visit to another task must leave the draft intact. Once restored,
  // the form belongs to the current step alone, so leaving it ends it.
  const remaining = { ...saved };
  if (current.mode !== "Tasks" || !savedDraft(session)) remaining[current.mode] = { ...current, row };
  if (next.page.kind === "create") delete remaining.Tasks;
  return { current: next, saved: remaining };
}

export function typed(session: Session, text: string): Session {
  const draft = savedDraft(session);
  const saved = session.current.back ? session.saved : draft ? { Tasks: draft } : {};
  return { current: { ...session.current, text, row: null }, saved };
}

/** Only this write's reply may advance the version of a saved task step.
 * An unrelated reassignment still invalidates its choices. */
export function afterWrite(session: Session, tasks: readonly TouchedTask[]): Session {
  const { page, back } = session.current;
  const next = page.kind === "field" && page.field !== "label" && back
    ? { current: back, saved: session.saved }
    : typed(session, "");
  const target = next.current.page;
  if (target.kind !== "task") return next;
  const updated = tasks.find(({ task }) => task.uid === target.uid);
  if (!updated) return next;
  return { ...next, current: { ...next.current, page: { ...target, assignmentV: updated.task.assignmentV } } };
}

/** A nested task retains the workspace of the team that led to it. */
export function scopeOf(frame: Frame): Scope | null {
  for (let cursor: Frame | null = frame; cursor; cursor = cursor.back) {
    if ("scope" in cursor.page) return cursor.page.scope;
  }
  return null;
}
