/**
 * The words the board's commands say to an agent beside a write's answer:
 * where a task landed and who is told — the board tells nobody — what a
 * copy left at its default, and a write not saved yet. One home, so every
 * command says them the same.
 */
import { listed } from "../../domain/listed";
import type { NotCarried } from "../../ipc/generated/tasks/NotCarried";

/** A task made, or handed over, as its answer says where it went. */
export function placedNote(task: { id: string; assignee: string | null }): string {
  return task.assignee === null
    ? "in the team's pool — anyone on the team may take it; nobody is told by the board"
    : `assigned to ${task.assignee} — the board tells nobody; you can tell them with mail.send, naming ${task.id}`;
}

/** A copy made: what it was copied from, where it waits, and what it left
 * at its default. */
export function copiedNote(source: string, parked: boolean, left: readonly NotCarried[]): string {
  const where = parked ? "parked in the team's backlog" : "in the team's pool";
  const notCarried = notCarriedText(left);
  return `copied from ${source}, ${where}` + (notCarried ? `; ${notCarried}` : "");
}

/** A task handed to another team: on their board, unassigned, and nobody
 * told — not the members there who run that board, nor whoever held it.
 * The asker was never briefed on that team, so they are named by the
 * addresses it writes to them at, `runners`, as the mail's grammar spells
 * them. */
export function handedNote(team: string, id: string, heldBy: string | null, runners: readonly string[]): string {
  const tell = runners.length > 0 ? `tell ${listed(runners, "or")} with mail.send` : `nobody on ${team} runs it right now, so tell your user`;
  return (
    `on ${team}'s board now, unassigned — the board tells nobody; ${tell}, naming ${id}` +
    (heldBy !== null ? `, and ${heldBy}, who held it` : "")
  );
}

/** The one sentence a caller hears when its change is held but not yet on
 * disk, and why; empty when it landed. Whether the board tries it again
 * is the board's word. */
export function unsavedNote(saved: boolean, reason: string | null, retrying: boolean): string {
  if (saved) return "";
  return ` — NOT saved to disk yet (${reason ?? "unknown"}); the board keeps it in memory` + (retrying ? " and retries" : ", and nothing tries it again");
}

/** What a copy left at its default, said to the agent that asked for it
 * (task.duplicate), or null when it carried everything. */
export function notCarriedText(left: readonly NotCarried[]): string | null {
  if (left.length === 0) return null;
  const said = left.map((item) => {
    switch (item.field) {
      case "priority":
        return `priority (${item.was}) — yours to set at creation is normal`;
      case "labels":
        return `labels (${item.was}) — a pool task's are set by whoever runs the team's board`;
      case "parent":
        return `the epic ${item.was} — it is closed, and open work enters no closed epic`;
    }
  });
  return `not carried over: ${said.join("; ")}`;
}
