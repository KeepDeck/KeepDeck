/**
 * What the deck tells the lifecycle machine at the boot handshake: every
 * workspace, team and pane as the deck holds them, so the machine reconciles
 * its journal against the person's deck and nothing else. The deck's own
 * spelling of each row stays the deck's; this is the one projection the
 * machine reads.
 */
import type { Pane } from "../deck/panes/model";
import { remoteEndpointOf } from "../deck/panes/model";
import { normalizePath } from "../deck/teams/claims";
import type { Team } from "../deck/teams/model";
import type { ProjectFolder, Workspace } from "../deck/workspaces";

/** Where the deck says a team runs — every team runs somewhere. */
export type TeamAtFacts =
  | { kind: "attached"; cwd: string; branch: string | null }
  | { kind: "provisioning"; repo: string | null; path: string; branch: string | null; base: string | null };

export interface TeamFacts {
  id: string;
  at: TeamAtFacts;
}

export interface PaneFacts {
  start?: string;
  id: string;
  /** Every agent is on a team: the deck holds no pane without one. */
  team: string;
  /** A remote pane runs on an endpoint, in no folder of ours. */
  remote: boolean;
  suspended: boolean;
}

export interface WorkspaceFacts {
  id: string;
  name: string;
  cwd: string;
  folders?: ProjectFolder[];
  mark: string | null;
  /** Where its new worktrees go; none: a new worktree needs a place typed by
   * hand. */
  worktreeBase: string | null;
  archived: boolean;
  /** The deck's archive marker says an archive was under way. */
  archiving: boolean;
  teams: TeamFacts[];
  panes: PaneFacts[];
}

export interface DeckFacts {
  workspaces: WorkspaceFacts[];
}

function teamAt(team: Team): TeamAtFacts {
  const location = team.location;
  if (location.kind === "attached") return { kind: "attached", cwd: location.cwd, branch: location.branch ?? null };
  const { repo, path, branch, base } = location.intent;
  return { kind: "provisioning", repo, path, branch: branch ?? null, base: base ?? null };
}

function paneFacts(pane: Pane): PaneFacts {
  return {
    id: pane.id,
    team: pane.team.teamId,
    ...(pane.start?.kind === "fixed" && { start: pane.start.cwd }),
    remote: remoteEndpointOf(pane) !== null,
    suspended: pane.idle?.reason === "suspended",
  };
}

/** Only the fields the host reads. The deck keeps the original records,
 * including fields written by newer versions. */
export function folderFactsOf(folders: readonly ProjectFolder[]): ProjectFolder[] {
  return folders.map(({ id, path, identity, gitIdentity, sessionOrigins }) => ({
    id, path: normalizePath(path),
    ...(identity !== undefined && { identity }),
    ...(sessionOrigins && { sessionOrigins: sessionOrigins.map(({ conversation: { agent, session }, cwd, otherFolderIds }) => ({
      conversation: { agent, session }, cwd: normalizePath(cwd),
      ...(otherFolderIds !== undefined && { otherFolderIds }),
    })) }),
    ...(gitIdentity && { gitIdentity: {
      root: normalizePath(gitIdentity.root), common: normalizePath(gitIdentity.common),
      ...(gitIdentity.identity !== undefined && { identity: gitIdentity.identity }),
    } }),
  }));
}

/** The deck as the handshake hands it over. */
export function deckFactsOf(workspaces: readonly Workspace[]): DeckFacts {
  return {
    workspaces: workspaces.map((ws) => ({
      id: ws.id,
      name: ws.name,
      cwd: ws.folders?.[0]?.path ?? ws.cwd,
      ...(ws.folders && { folders: folderFactsOf(ws.folders) }),
      mark: ws.mark ?? null,
      worktreeBase: ws.worktreeBaseDir,
      archived: ws.archived?.phase === "archived",
      archiving: ws.archived?.phase === "archiving",
      teams: (ws.teams ?? []).map((team) => ({ id: team.id, at: teamAt(team) })),
      panes: ws.panes.map(paneFacts),
    })),
  };
}
