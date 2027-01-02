import type { SessionPickRow } from "../domain/agents";
import { baseName, sessionClaimant, type Pane, type Workspace } from "../domain/deck";
import type { JournalRecords, SessionHandle } from "../domain/journal";
import { rowKeyOf } from "../domain/journal/sessionRow";
import { formatAge } from "./format";
import { resumeBlockReason, type ResumeBlock } from "./sessionResumeView";

/** How sessions ran, for the YOLO toggle to start from: a lookup over the
 * journals of every workspace, built once for as many sessions as are asked.
 *
 * A session is one conversation in one store, whichever of the clients
 * reading that store ran it (`storeId`). The `home` workspace's record
 * answers first. Without one the others must agree: the toggle starts on
 * only when every record of the session ran in YOLO, so no order of
 * workspaces turns it on. Undefined when no journal has a record of it. On
 * a record, an absent `yolo` means it ran without. */
export function recordedYolo(
  journal: JournalRecords,
  home: string,
  storeId: (agent: string) => string,
): (session: Pick<SessionHandle, "agent" | "sessionId">) => boolean | undefined {
  const keyOf = ({ agent, sessionId }: Pick<SessionHandle, "agent" | "sessionId">) =>
    rowKeyOf({ agent: storeId(agent), sessionId });
  const ran = new Map<string, boolean>();
  for (const [wsId, records] of Object.entries(journal)) {
    if (wsId === home) continue;
    for (const record of records) {
      const key = keyOf(record);
      ran.set(key, record.yolo === true && ran.get(key) !== false);
    }
  }
  for (const record of journal[home] ?? []) ran.set(keyOf(record), record.yolo === true);
  return (session) => ran.get(keyOf(session));
}

/** How sessions run, for a fork's YOLO toggle to start from: one a pane holds
 * as that pane runs (`runsYolo`, its badge's answer), since its agent may have
 * changed mode after the launch the journal recorded; any other as the
 * journals remember it ([`recordedYolo`]). */
export function sessionYolo(
  deck: { workspaces: readonly Workspace[]; journal: JournalRecords },
  home: string,
  storeId: (agent: string) => string,
  runsYolo: (pane: Pane) => boolean,
): (session: Pick<SessionHandle, "agent" | "sessionId">) => boolean | undefined {
  const recorded = recordedYolo(deck.journal, home, storeId);
  return (session) => {
    // Held or not is all that is asked: whether the pane reads as stopped
    // has no say, so no blocked folder is looked up.
    const holder = sessionClaimant(deck.workspaces, session, () => false, storeId);
    return holder ? runsYolo(holder.pane) : recorded(session);
  };
}

/** Whether resuming `handle` as it stands would drop the YOLO its journal
 * remembers. A row found by search carries no mode, so it would start with
 * YOLO off and nobody would be told: such a resume is shown in the member
 * dialog first. Anything not known to have run in YOLO resumes at once. */
export function resumeDropsYolo(
  handle: SessionHandle,
  journal: JournalRecords,
  home: string,
  storeId: (agent: string) => string,
): boolean {
  return handle.yolo !== true && recordedYolo(journal, home, storeId)(handle) === true;
}

/** A session the member dialog opens with, already picked — a busy or
 * stalled card's own to fork, or one from an empty team's sessions list. */
export interface SessionPreset {
  mode: "resume" | "fork";
  handle: SessionHandle;
  /** Whether it ran in YOLO, undefined when KeepDeck never ran it. Always
   * stated: the handle's sparse `yolo` cannot tell "ran without" from
   * "never heard of". */
  ranYolo: boolean | undefined;
}

/** The pick a dialog opened with a preset starts on. */
export function presetPick({ handle, ranYolo }: SessionPreset): SessionPickRow {
  return { handle, mtime: 0, ranYolo };
}

/** One item of the "Start from" picker's list: a session, the loading tail
 * while the next page rides, or the line saying nothing matched. One list
 * of items, because the picker's list is windowed and the window positions
 * and measures every box it shows — the tail and the empty line included. */
export type SessionPickItem =
  | {
      kind: "session";
      key: string;
      row: SessionPickRow;
      name: string;
      meta: string;
      /** The row picked for the pane. */
      active: boolean;
      /** Not resumable here — dimmed, still clickable for its reason. */
      blocked: boolean;
      /** Held by a process outside the app — dimmed less: a fork is legal. */
      busy: boolean;
      /** A line under it: something follows in the list. */
      seam: boolean;
    }
  | { kind: "more"; key: string; label: string }
  | { kind: "empty"; key: string; text: string };

/** The picker's items, in list order. `blockOf` is null when the picker
 * offers forks (no resume gate); `pickedId` is the valid pick's session. */
export function sessionPickItems(
  rows: readonly SessionPickRow[],
  facts: {
    loadingMore: boolean;
    blockOf: ((row: SessionPickRow) => ResumeBlock) | null;
    pickedId: string | null;
    now: number;
  },
): SessionPickItem[] {
  const items: SessionPickItem[] = rows.map((row, index) => {
    const block = facts.blockOf ? facts.blockOf(row) : null;
    const active = facts.pickedId === row.handle.sessionId;
    // Nothing is said against a row until the check has answered.
    const checking = block === "checking";
    const reason = checking ? (active ? "checking…" : null) : resumeBlockReason(block);
    const where = baseName(row.handle.cwd) || "no directory";
    return {
      kind: "session",
      key: rowKeyOf(row.handle),
      row,
      name: row.handle.title ?? row.handle.sessionId,
      meta: `${where} · ${formatAge(row.mtime, facts.now)}${reason === null ? "" : ` · ${reason}`}`,
      active,
      blocked: block !== null && !checking,
      busy: block === "busy-outside",
      seam: index < rows.length - 1 || facts.loadingMore,
    };
  });
  if (facts.loadingMore) items.push({ kind: "more", key: "more", label: "Loading more sessions" });
  else if (rows.length === 0) items.push({ kind: "empty", key: "empty", text: "No sessions match" });
  return items;
}

/** The picker list's accessible name. */
export const SESSION_PICK_LIST_LABEL = "Sessions";

export const sessionPickKey = (item: SessionPickItem): string => item.key;

/** A picker item's first-paint height guess, before it is measured. */
export const SESSION_PICK_ESTIMATE_PX = 47;
