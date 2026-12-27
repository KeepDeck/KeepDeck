import type { TouchedTask } from "../../ipc/generated/tasks/TouchedTask";
import type { GoToPlace } from "../goTo/goToView";
import type { SpotlightPlace } from "../tasks/screenState";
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
  | { kind: "controlTeam"; scope: Scope; action: "suspend" | "resume" }
  | { kind: "rename"; scope: Scope }
  | { kind: "create"; scope: Scope }
  | { kind: "write"; uid: string; field: Field; value: string; chosen: boolean }
  | { kind: "turn"; next?: number }
  | { kind: "toggle" };

export interface Frame {
  mode: Mode;
  page: Page;
  text: string;
  row: string | null;
  back: Frame | null;
  pages?: SpotlightPlace["pages"];
  rests?: boolean;
}

export interface Session {
  current: Frame;
  saved: Partial<Record<Mode, Frame>> & { drafts?: Frame[] };
}

export function start(mode: Mode, text = "", row: string | null = null): Session {
  return { current: { mode, page: { kind: "root" }, text, row, back: null }, saved: {} };
}

/** Move the most recently parked form back into the palette. Once active
 * it has no saved copy that could reopen after a cancel or a successful write. */
function takeDraft(saved: Session["saved"]): Frame | undefined {
  const [latest, ...older] = saved.drafts ?? [];
  saved.drafts = older;
  return latest;
}

export function enter(session: Session, row: string, page: Page, text = ""): Session {
  const from = session.current;
  const mode = page.kind === "members" || page.kind === "manage" || page.kind === "rename" ? "Go to" : "Tasks";
  const saved = { ...session.saved };
  if (page.kind === "create" && !text) {
    // A title from a scoped search starts a separate task, leaving the parked draft alone.
    text = takeDraft(saved)?.text ?? "";
    delete saved.Tasks;
  }
  return { current: { mode, page, text, row: null, back: { ...from, row } }, saved };
}

export function rootFrame(frame: Frame): Frame {
  let root = frame;
  while (root.back) root = root.back;
  return root;
}

export function switchMode(session: Session, requested: string | number, row: string | null): Session {
  const { current, saved } = session;
  const mode = typeof requested === "string" ? modes.find((name) => name === requested)
    : modes[(modes.indexOf(current.mode) + requested + modes.length) % modes.length];
  if (!mode) return session;
  const root = rootFrame(current);
  if (mode === current.mode) return session;
  const remaining = { ...saved };
  const draft = mode === "Tasks" ? takeDraft(remaining) : undefined;
  const next = draft ?? saved[mode] ?? (root.mode === mode ? root : start(mode, root.text).current);
  if (current.page.kind === "create") {
    remaining.drafts = [{ ...current, row }, ...(remaining.drafts ?? [])];
    delete remaining.Tasks;
  } else if (current.mode !== "Tasks" || !remaining.drafts?.length) {
    remaining[current.mode] = { ...current, row };
  }
  return { current: next, saved: remaining };
}

export function typed(session: Session, text: string): Session {
  const saved = session.current.back ? session.saved : { drafts: session.saved.drafts };
  return { current: { ...session.current, text, row: null, pages: undefined, rests: false }, saved };
}

/** A continuation is valid only for the board and team names that produced it. */
export function stalePage(frame: Frame, ws: string | undefined, life: number, version: number | undefined, teams: Record<string, string>, readVersion?: number): boolean {
  const pages = frame.pages;
  if (!pages) return false;
  if (pages.ws !== ws || pages.life !== life || pages.version !== version) return true;
  // Empty deltas are not published. Compare reads to reads, independently of the visible board.
  if (readVersion !== undefined && pages.readVersion !== readVersion) return true;
  return pages.teams !== teams && (Object.keys(pages.teams).length !== Object.keys(teams).length ||
    Object.entries(teams).some(([id, name]) => pages.teams[id] !== name));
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
