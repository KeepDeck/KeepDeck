import { CommandRefusal } from "../../presentation/commandFailure";
import { modelReported } from "../../presentation/modelCommandView";
import type { CommandRegistry } from "../../domain/commands";
import {
  createFailed,
  createIsOut,
  membersOf,
  paneDisplayTitle,
  teamsOf,
  type AgentLifecycle,
  type Team,
  type WorkspacePatch,
  type WorkspaceUpdateRefusal,
} from "../../domain/deck";
import type { PaneActivity } from "../../domain/status";
import { teamOf } from "../../domain/mail";
import { rawStr, requiredStr } from "./args";
import type { CoreCommandDeps } from ".";
import { targetWorkspace, workspaceArchivedMessage } from "./targets";

/** A refused edit in a command's words. The domain decided the refusal; the
 * Workspaces window words the same kinds its own way. A directory is never
 * this command's to change, so its refusals never come here. */
function updateRefusalText(refusal: WorkspaceUpdateRefusal, name: string): string {
  switch (refusal.kind) {
    case "unknown-workspace":
      return "the workspace is gone";
    case "archived":
      return workspaceArchivedMessage({ name });
    case "mark-too-long":
      return 'argument "mark" holds at most two characters';
    case "blank-cwd":
    case "relative-cwd":
    case "cwd-not-empty":
      return "the working directory is not this command's to change";
  }
}

/** Activity belongs to the confirmed run. A missing view or missing
 * activity for that run leaves the roster without a report. */
export function rosterActivity(
  reach: AgentLifecycle | null,
  activity: PaneActivity | undefined,
): PaneActivity | { state: Exclude<AgentLifecycle["kind"], "running"> } | null {
  if (!reach) return null;
  if (reach.kind !== "running") return { state: reach.kind };
  return activity ?? null;
}

/** A team's state, folded to one word for a roster reader: its worktree
 * still being created, the create failed (Retry is on offer), or ready —
 * through the domain's own two questions, so this word and the card's rim
 * cannot disagree. */
function teamStatus(team: Team): "creating" | "failed" | "ready" {
  if (createFailed(team.location)) return "failed";
  return createIsOut(team.location) ? "creating" : "ready";
}

/**
 * The `workspace.*` area of the core set: what the deck holds — workspaces,
 * their teams and panes — and which workspace is on screen.
 */
export function registerWorkspaceCommands(
  registry: CommandRegistry,
  deps: Pick<CoreCommandDeps, "deck" | "agents" | "activityOf" | "reachOf" | "reportedModelOf" | "updateWorkspace">,
): (() => void)[] {
  return [
    registry.register({
      id: "workspace.list",
      // Says what `activity` means, because nothing else does: a lead asked
      // to correct a stuck teammate had this answer in front of it and was
      // never told the field was there.
      title:
        "List workspaces, their teams and agents. Each agent's `activity` is what it is doing now: `working` (a turn is running, `since` when), `waiting` (on its user — a permission or a question), `done` (its last turn ended; `interrupted` if cut short), `failed` (its last turn died on an API error), `started` or `ready` (up, no turn yet), `starting`, `restarting`, or why its agent is not running (`suspended`, `exited`, `workspace-archived`, …) — mail to it is then refused. A null activity means the deck has no current report. Each agent's `lastReported` is the model and effort its main conversation last reported in this run, and `observedAt` when KeepDeck received that; they may have changed since. A null `lastReported` means no report, a null `effort` that it is unknown. A model may be reported by its full name where `agent.models` lists a short id with that name as `resolvedId`. `team.role` is its address on its team. `archived`: the workspace is put away — nothing in it runs, and only the user can restore it",
      args: [],
      run: () => {
        const deck = deps.deck();
        const agents = deps.agents();
        return deck.workspaces.map((ws) => ({
          id: ws.id,
          name: ws.name,
          cwd: ws.cwd,
          active: ws.id === deck.activeId,
          archived: ws.archived !== undefined,
          // The teams and where each runs — the ONE place a directory is
          // answered. A pane runs where its team runs, and saying so again
          // per member answered twice, and differently while a worktree
          // was being created: the team named the branch it was heading
          // for, the pane said null. `cwd` is null while the team's
          // worktree is still being created — never the workspace root,
          // which is a directory the team will not run in.
          teams: teamsOf(ws).map((team) => ({
            id: team.id,
            name: team.name,
            status: teamStatus(team),
            cwd: team.location.kind === "attached" ? team.location.cwd : null,
            branch:
              team.location.kind === "attached"
                ? (team.location.branch ?? null)
                : (team.location.intent.branch ?? null),
            members: membersOf(ws, team.id).map((pane) => pane.id),
          })),
          panes: ws.panes.map((p, i) => ({
            id: p.id,
            title: paneDisplayTitle(p, i, agents),
            agentType: p.agentType,
            activity: rosterActivity(deps.reachOf(p.id), deps.activityOf(p.id)),
            lastReported: modelReported(
              deps.reachOf(p.id)?.kind === "running" && p.session ? deps.reportedModelOf(p.id, p.session.id) : undefined,
            ),
            // Who this agent is on its team. The roster is where an agent
            // learns the roles it may write to, so the field is here rather
            // than behind a command of its own.
            team: teamOf(ws, p),
          })),
        }));
      },
    }),
    registry.register({
      id: "workspace.switch",
      title: "Switch to a workspace",
      args: [
        {
          name: "workspace",
          type: "string",
          required: true,
          description: "Workspace name or id",
        },
      ],
      run: (args) => {
        const deck = deps.deck();
        // requiredStr, not str: `workspace` is declared required, and the
        // optional reader turns a blank one into "omitted" — which
        // targetWorkspace answers with the ACTIVE workspace, so a caller that
        // sent nothing usable got a report of a successful switch to where it
        // already was.
        const ws = targetWorkspace(deck, requiredStr(args, "workspace"));
        deck.selectWorkspace(ws.id);
        return { workspaceId: ws.id };
      },
    }),
    registry.register({
      id: "workspace.update",
      // The directory is not offered: moving a workspace is the person's, in
      // the Workspaces window, where nothing else can be open against it.
      title: "Change a workspace's name, its mark's letters, or the folder its new teams' worktrees go under",
      args: [
        {
          name: "workspace",
          type: "string",
          description: "Workspace name or id; omit it for the active workspace",
        },
        { name: "name", type: "string", description: "New name; blank resets it to its folder's name" },
        {
          name: "mark",
          type: "string",
          description: "One or two characters for its mark in the strip; blank goes back to letters from the name",
        },
        {
          name: "worktreeBaseDir",
          type: "string",
          description: "Folder new team worktrees are suggested under; blank clears it",
        },
      ],
      run: (args) => {
        const deck = deps.deck();
        // Present-but-blank is refused, not read as "omitted": targetWorkspace
        // answers an omitted one with the ACTIVE workspace, and a caller that
        // sent a blank name must not edit a workspace it never named.
        const named = rawStr(args, "workspace");
        const ws = targetWorkspace(deck, named === undefined ? undefined : requiredStr(args, "workspace"));
        // Verbatim, and absent only when not sent: blank means something for
        // each of these, and the domain is what says what.
        const patch: WorkspacePatch = {};
        const name = rawStr(args, "name");
        const mark = rawStr(args, "mark");
        const worktreeBaseDir = rawStr(args, "worktreeBaseDir");
        if (name !== undefined) patch.name = name;
        if (mark !== undefined) patch.mark = mark;
        if (worktreeBaseDir !== undefined) patch.worktreeBaseDir = worktreeBaseDir;
        if (Object.keys(patch).length === 0) {
          throw new CommandRefusal("nothing to change — pass name, mark or worktreeBaseDir");
        }
        const result = deps.updateWorkspace({ id: ws.id, instance: ws.instance }, patch);
        if (!result.ok) throw new CommandRefusal(updateRefusalText(result.refusal, ws.name));
        const updated = result.workspaces.find((candidate) => candidate.instance === ws.instance);
        if (!updated) throw new CommandRefusal("the workspace is gone");
        return {
          workspaceId: updated.id,
          name: updated.name,
          // Null: its letters come from the name.
          mark: updated.mark ?? null,
          worktreeBaseDir: updated.worktreeBaseDir,
        };
      },
    }),
  ];
}
