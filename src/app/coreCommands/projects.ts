import { CommandRefusal } from "../../presentation/commandFailure";
import { modelReported } from "../../presentation/modelCommandView";
import type { CommandRegistry } from "../../domain/commands";
import {
  createFailed,
  createIsOut,
  membersOf,
  paneDisplayTitle,
  paneExecutionCwd,
  sameDirectory,
  teamOfPane,
  teamsOf,
  type AgentLifecycle,
  type Team,
} from "../../domain/deck";
import type { PaneActivity } from "../../domain/status";
import { teamOf } from "../../domain/mail";
import { rawStr, requiredStr } from "./args";
import type { CoreCommandDeps } from ".";
import { targetProject } from "./targets";
import { intentOutcomeText, worktreesUnavailable } from "../../presentation/lifecycleWords";
import type { ProjectPatch } from "../../ipc/generated/lifecycle/ProjectPatch";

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

function teamTargetCwd(team: Team): string | null {
  return team.location.kind === "attached" ? team.location.cwd : null;
}

/**
 * The `project.*` area of the core set: what the deck holds — projects,
 * their teams and panes — and which project is on screen.
 */
export function registerProjectCommands(
  registry: CommandRegistry,
  deps: Pick<CoreCommandDeps, "deck" | "agents" | "activityOf" | "reachOf" | "reportedModelOf" | "updateProject" | "mcpWorktrees">,
): (() => void)[] {
  return [
    registry.register({
      id: "project.list",
      // Says what `activity` means, because nothing else does: a lead asked
      // to correct a stuck teammate had this answer in front of it and was
      // never told the field was there.
      title:
        "List projects, their teams and agents. `folders` are the project's own, all equal and possibly none. `teams[].cwd` is the team's target for new launches and is null until its directory is ready. `panes[].cwd` gives the pane's known launch directory when it differs from the team's target or the target is null. An absent pane `cwd` can mean either a match or an unknown launch directory. " +
        "Each agent's `activity` is what it is doing now: `working` (a turn is running, `since` when), `waiting` (on its user — a permission or a question), `done` (its last turn ended; `interrupted` if cut short), `failed` (its last turn died on an API error), `started` or `ready` (up, no turn yet), `starting`, `restarting`, or why its agent is not running (`suspended`, `exited`, `project-archived`, …) — mail to it is then refused. A null activity means the deck has no current report. Each agent's `lastReported` is the model and effort its main conversation last reported in this run, and `observedAt` when KeepDeck received that; they may have changed since. A null `lastReported` means no report, a null `effort` that it is unknown. A model may be reported by its full name where `agent.models` lists a short id with that name as `resolvedId`. `team.role` is its address on its team. `archived`: the project is put away — nothing in it runs, and only the user can restore it",
      args: [{
        name: "worktrees",
        type: "string",
        description: "Project id or name. Include absolute paths of existing linked worktrees with one matching source in that project’s worktrees array. Omit to skip Git.",
      }],
      run: async (args) => {
        const ref = rawStr(args, "worktrees") === undefined ? undefined : requiredStr(args, "worktrees");
        const requestedProject = ref === undefined ? undefined : targetProject(deps.deck(), ref);
        const paths = requestedProject && await deps.mcpWorktrees(requestedProject);
        const deck = deps.deck();
        if (paths === null || (ref !== undefined && targetProject(deck, ref).instance !== requestedProject?.instance)) {
          throw new CommandRefusal(worktreesUnavailable);
        }
        const agents = deps.agents();
        return deck.projects.map((project) => ({
          id: project.id,
          name: project.name,
          folders: project.folders.map(({ id, path }) => ({ id, path })),
          ...(project.id === requestedProject?.id && { worktrees: paths }),
          active: project.id === deck.activeId,
          archived: project.archived !== undefined,
          teams: teamsOf(project).map((team) => ({
            id: team.id,
            name: team.name,
            status: teamStatus(team),
            cwd: teamTargetCwd(team),
            branch:
              team.location.kind === "attached"
                ? (team.location.branch ?? null)
                : (team.location.intent.branch ?? null),
            members: membersOf(project, team.id).map((pane) => pane.id),
          })),
          panes: project.panes.map((p, i) => {
            const cwd = paneExecutionCwd(project, p);
            const target = teamTargetCwd(teamOfPane(project, p));
            const hasOwnCwd = cwd !== null && (target === null || !sameDirectory(cwd, target));
            return {
              id: p.id,
              title: paneDisplayTitle(p, i, agents),
              agentType: p.agentType,
              activity: rosterActivity(deps.reachOf(p.id), deps.activityOf(p.id)),
              lastReported: modelReported(
                deps.reachOf(p.id)?.kind === "running" && p.session ? deps.reportedModelOf(p.id, p.session.id) : undefined,
              ),
              team: teamOf(project, p),
              ...(hasOwnCwd ? { cwd } : {}),
            };
          }),
        }));
      },
    }),
    registry.register({
      id: "project.switch",
      title: "Switch to a project",
      args: [
        {
          name: "project",
          type: "string",
          required: true,
          description: "Project name or id",
        },
      ],
      run: (args) => {
        const deck = deps.deck();
        // requiredStr, not str: `project` is declared required, and the
        // optional reader turns a blank one into "omitted" — which
        // targetProject answers with the ACTIVE project, so a caller that
        // sent nothing usable got a report of a successful switch to where it
        // already was.
        const project = targetProject(deck, requiredStr(args, "project"));
        deck.selectProject(project.id);
        return { projectId: project.id };
      },
    }),
    registry.register({
      id: "project.update",
      // Only the person can change the project's folders.
      title: "Change a project's name, its mark's letters, or the folder its new teams' worktrees go under",
      args: [
        {
          name: "project",
          type: "string",
          description: "Project name or id; omit it for the active project",
        },
        { name: "name", type: "string", description: "New project name, required to be nonblank" },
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
      run: async (args) => {
        const deck = deps.deck();
        // Present-but-blank is refused, not read as "omitted": targetProject
        // answers an omitted one with the ACTIVE project, and a caller that
        // sent a blank name must not edit a project it never named.
        const named = rawStr(args, "project");
        const project = targetProject(deck, named === undefined ? undefined : requiredStr(args, "project"));
        // Verbatim, and absent only when not sent: blank means something for
        // each of these, and the domain is what says what.
        const patch: ProjectPatch = {};
        const name = rawStr(args, "name");
        const mark = rawStr(args, "mark");
        const worktreeBaseDir = rawStr(args, "worktreeBaseDir");
        if (name !== undefined) patch.name = name;
        if (mark !== undefined) patch.mark = mark;
        if (worktreeBaseDir !== undefined) patch.worktreeBaseDir = worktreeBaseDir;
        if (Object.keys(patch).length === 0) {
          throw new CommandRefusal("nothing to change — pass name, mark or worktreeBaseDir");
        }
        const why = intentOutcomeText(await deps.updateProject(project, patch));
        if (why !== null) throw new CommandRefusal(why);
        const updated = deps.deck().projects.find((candidate) => candidate.instance === project.instance);
        if (!updated) throw new CommandRefusal("the project is gone");
        return {
          projectId: updated.id,
          name: updated.name,
          // Null: its letters come from the name.
          mark: updated.mark ?? null,
          worktreeBaseDir: updated.worktreeBaseDir,
        };
      },
    }),
  ];
}
