/**
 * The launch plans of continued sessions. The lifecycle machine continues a
 * recorded session into a pane it mints, and asks for that pane's plan by
 * command — `prepareResume`, or the fork step — before the pane is on the
 * deck.
 *
 * A plan is built from two things, each from its one owner. What the person
 * asked for THIS continuation — its member's draft, YOLO included — rides
 * the command: the machine holds it for the ask it took, and two
 * continuations of one conversation are each built from their own. A history
 * resume also carries its verified start. A fork uses the transcript noted
 * here by the door before its intent goes.
 */
import { paneDraftOf, type OwnerRefusal } from "../../domain/lifecycle";
import { launchRole } from "../spawnSpecs/role";
import type { CommandId } from "../../ipc/generated/lifecycle/CommandId";
import type { SessionKey } from "../../ipc/generated/lifecycle/SessionKey";
import type { ResumeStart } from "../../ipc/generated/lifecycle/ResumeStart";
import { workspaceInstanceOf, type WorkspaceRef } from "../../domain/workspaceInstance";
import type { SpawnContextSource } from "../spawnContextSource";
import {
  buildForkSpec,
  buildResumeSpec,
  type CwdArmAsk,
  type DeclaredDiscard,
  type ForkScope,
  type McpAccessAsk,
  type SpawnPluginAccess,
} from "../spawnSpecs";
import type { StagedSkillsAsk } from "../agentOrchestrator";

/** What is known of a continued conversation, whichever ask continues it. */
export interface ContinuationFacts {
  workspace: WorkspaceRef;
  /** Where a resume runs: the folder the session was recorded in. */
  cwd: string;
  branch?: string;
  /** The transcript a fork copies, when it is known. */
  transcriptPath?: string;
}

/** A plan built — or why it was not, as the owner says it. */
export type Built<T> = { kind: "built"; value: T } | { kind: "refused"; why: OwnerRefusal };

export interface ContinuationPlansDeps {
  plugins: SpawnPluginAccess;
  spawnContext: SpawnContextSource;
  skillsAsk: StagedSkillsAsk;
  mcpAccess: McpAccessAsk;
  armCwd: CwdArmAsk;
}

export interface ContinuationPlans {
  /** Note what is known of `source` in workspace `workspace` — before the
   * intent goes, so its command never arrives first. */
  expect(workspace: string, source: SessionKey, facts: ContinuationFacts): void;
  /** `draft`: the member the command's own ask carried. */
  /** `plan`: the machine's command the plan is built for. */
  buildResume(args: { workspace: string; pane: string; source: SessionKey; start?: ResumeStart; draft: unknown; plan: CommandId; stands?: () => boolean }): Promise<Built<null>>;
  buildFork(args: { workspace: string; pane: string; source: SessionKey; cwd: string; draft: unknown; plan: CommandId; stands?: () => boolean; preparation?: ForkScope }): Promise<Built<DeclaredDiscard>>;
}

const keyOf = (workspace: string, source: SessionKey) => `${workspace}\u0000${source.agent}\u0000${source.session}`;

export function createContinuationPlans(deps: ContinuationPlansDeps): ContinuationPlans {
  /** What is known of each conversation continued in this run. Kept, not
   * taken by a build: another continuation of the same conversation, and the
   * machine's retry of the same step, read it too. */
  const known = new Map<string, ContinuationFacts>();

  /** The command supplies the member and, on history resumes, the start.
   * Older commands and forks use the source noted at their door. */
  function inputsOf(workspace: string, source: SessionKey, draft: unknown, start?: ResumeStart): { facts: ContinuationFacts; yolo: boolean | undefined; role: string } | OwnerRefusal {
    // A later request for the same key cannot replace a history resume's start.
    const facts = start ? {
      workspace: { id: workspace, instance: workspaceInstanceOf(start.instance) },
      cwd: start.cwd, branch: start.branch,
    } : known.get(keyOf(workspace, source));
    if (!facts || facts.workspace.id !== workspace) return { kind: "notAsked" };
    const member = paneDraftOf(draft);
    if (!member || member.agentType !== source.agent || member.location || (start && !member.session) || (member.session && member.session.id !== source.session)) {
      return { kind: "unreadable", what: "agent" };
    }
    return { facts, yolo: member.yolo, role: member.role };
  }

  function context() {
    const ctx = deps.spawnContext.get();
    if (!ctx) throw new Error("the agent spawn context is not there yet");
    return ctx;
  }

  return {
    expect(workspace, source, facts) {
      // A note adds to what is known and never takes a field away: a resume
      // knows no transcript, and must not take a fork's from it.
      const key = keyOf(workspace, source);
      const previous = known.get(key);
      const was = previous?.workspace.instance === facts.workspace.instance ? previous : undefined;
      const branch = facts.branch ?? was?.branch;
      const transcriptPath = facts.transcriptPath ?? was?.transcriptPath;
      known.set(key, {
        workspace: facts.workspace,
        cwd: facts.cwd,
        ...(branch !== undefined && { branch }),
        ...(transcriptPath !== undefined && { transcriptPath }),
      });
    },
    async buildResume({ workspace, pane, source, draft, plan, stands, start }) {
      const inputs = inputsOf(workspace, source, draft, start);
      if ("kind" in inputs) return { kind: "refused", why: inputs };
      const { facts, yolo } = inputs;
      const built = await buildResumeSpec(
        deps.plugins,
        source.agent,
        {
          paneId: pane,
          workspace: facts.workspace,
          cwd: facts.cwd,
          branch: facts.branch,
          ...launchRole(inputs.role),
          yolo,
          stagedSkills: deps.skillsAsk(facts.workspace),
          mcpAccess: deps.mcpAccess,
          armCwd: deps.armCwd,
        },
        context(),
        source.session,
        "manual",
        false,
        plan,
        stands,
      );
      if (!built) throw new Error("the agent could not prepare a resume plan");
      return { kind: "built", value: null };
    },
    async buildFork({ workspace, pane, source, cwd, draft, plan, stands, preparation }) {
      const inputs = inputsOf(workspace, source, draft);
      if ("kind" in inputs) return { kind: "refused", why: inputs };
      const { facts, yolo } = inputs;
      const discard = await buildForkSpec(
        deps.plugins,
        source.agent,
        {
          paneId: pane,
          workspace: facts.workspace,
          cwd,
          ...launchRole(inputs.role),
          yolo,
          stagedSkills: deps.skillsAsk(facts.workspace),
          mcpAccess: deps.mcpAccess,
          armCwd: deps.armCwd,
        },
        context(),
        { sessionId: source.session, sourceCwd: facts.cwd, ...(preparation && { preparation }), ...(facts.transcriptPath !== undefined && { transcriptPath: facts.transcriptPath }) },
        plan,
        stands,
      );
      return { kind: "built", value: discard };
    },
  };
}
