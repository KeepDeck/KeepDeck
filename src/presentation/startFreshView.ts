/**
 * "Start fresh" on a pane whose directory is gone moves it onto the team
 * holding the workspace root, and the pane keeps its role — the role
 * catalog's answer to carrying it there. When that role cannot come along
 * — a singleton the root's team already holds, or a shape that team cannot
 * take — the card asks for the role it takes there instead of the move
 * failing.
 */
import { teamWorkingIn, type Pane, type Workspace } from "../domain/deck";
import { seatOf, seatsOnTeam, type TeamSeat } from "../domain/mail";
import type { Admission } from "../ipc/generated/roles/Admission";
import { roleChoiceView, type RoleChoice } from "./roleChoiceView";

export const START_FRESH_WORDS = {
  action: "Start fresh in the workspace folder",
  /** Over the role picker, when the pane's role cannot come along. */
  pickRole: "Its role cannot come along to the workspace folder's team — pick the one it takes there",
} as const;

/** What the card asks before the move: nothing yet while the catalog has
 * not answered, nothing when the pane's role carries, else a pick. */
export type StartFreshRoles = { kind: "reading" } | { kind: "carries" } | { kind: "pick"; roles: RoleChoice };

/** What the catalog is asked for the move: the seats the root's team holds
 * but the pane's own — a root no team here works on gets a team made for
 * the pane, with nobody on it — and the seat the pane carries. */
export function startFreshAsk(ws: Workspace, pane: Pane): { held: TeamSeat[]; seat: TeamSeat } {
  const root = teamWorkingIn(ws, ws.cwd);
  return { held: root ? seatsOnTeam(ws, root.id, pane.id) : [], seat: seatOf(pane) };
}

/** The asks for every pane of `workspaces` that `blocked` names — a pane
 * whose directory is gone — by pane id. */
export function startFreshAsks(
  workspaces: readonly Workspace[],
  blocked: Readonly<Record<string, string>>,
): Map<string, { held: TeamSeat[]; seat: TeamSeat }> {
  const asks = new Map<string, { held: TeamSeat[]; seat: TeamSeat }>();
  for (const ws of workspaces) {
    for (const pane of ws.panes) if (blocked[pane.id]) asks.set(pane.id, startFreshAsk(ws, pane));
  }
  return asks;
}

/** The card's ask from the catalog's answer to carrying the pane's role
 * (`carried`, none until it is in), each role labelled from `roles`. */
export function startFreshRolesOf(carried: Admission | undefined, roles: readonly { id: string; label: string }[]): StartFreshRoles {
  if (carried === undefined) return { kind: "reading" };
  if (carried.kind === "admitted") return { kind: "carries" };
  return { kind: "pick", roles: roleChoiceView(carried.refusal.open, roles) };
}

/** The pick as the card holds it: kept while the catalog is asked — only
 * an answer says whether the team is open to it — and let go once one
 * that is in excludes it. */
export function startFreshPickOf(fresh: StartFreshRoles, picked: string): string {
  return fresh.kind === "pick" ? fresh.roles.pickOf(picked) : picked;
}

/** Whether Start fresh may be pressed, and the role it asks the pane moved
 * under — by its id, for the catalog to seat at its place: not while the
 * catalog is still asked; at once when the pane's role carries; else once a
 * role is picked. */
export function startFreshPick(fresh: StartFreshRoles, picked: string): { ready: boolean; role: string | undefined } {
  switch (fresh.kind) {
    case "reading":
      return { ready: false, role: undefined };
    case "carries":
      return { ready: true, role: undefined };
    case "pick": {
      const ask = fresh.roles.askFor(picked);
      return { ready: ask !== null, role: ask ?? undefined };
    }
  }
}
