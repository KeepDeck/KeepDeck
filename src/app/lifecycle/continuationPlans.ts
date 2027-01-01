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

/** The source a fork copies, as read by its door. */
export interface ContinuationFacts {
  workspace: WorkspaceRef;
  cwd: string;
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

  function inputsOf(source: SessionKey, draft: unknown, how: "resume" | "fork"): { yolo: boolean | undefined; role: string } | OwnerRefusal {
    const member = paneDraftOf(draft);
    if (!member || member.agentType !== source.agent || member.location || (how === "resume" && !member.session) || (member.session && member.session.id !== source.session)) {
      return { kind: "unreadable", what: "agent" };
    }
    return { yolo: member.yolo, role: member.role };
  }

  function context() {
    const ctx = deps.spawnContext.get();
    if (!ctx) throw new Error("the agent spawn context is not there yet");
    return ctx;
  }

  return {
    expect(workspace, source, facts) {
      // A later fork may have missed the transcript the first one found.
      const key = keyOf(workspace, source);
      const previous = known.get(key);
      const was = previous?.workspace.instance === facts.workspace.instance ? previous : undefined;
      const transcriptPath = facts.transcriptPath ?? was?.transcriptPath;
      known.set(key, {
        workspace: facts.workspace,
        cwd: facts.cwd,
        ...(transcriptPath !== undefined && { transcriptPath }),
      });
    },
    async buildResume({ workspace, pane, source, draft, plan, stands, start }) {
      // An older command without a verified start cannot borrow a fork's source.
      if (!start) return { kind: "refused", why: { kind: "notAsked" } };
      const inputs = inputsOf(source, draft, "resume");
      if ("kind" in inputs) return { kind: "refused", why: inputs };
      const at = { id: workspace, instance: workspaceInstanceOf(start.instance) };
      const built = await buildResumeSpec(
        deps.plugins,
        source.agent,
        {
          paneId: pane,
          workspace: at,
          cwd: start.cwd,
          branch: start.branch,
          ...launchRole(inputs.role),
          yolo: inputs.yolo,
          stagedSkills: deps.skillsAsk(at),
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
      const facts = known.get(keyOf(workspace, source));
      if (!facts || facts.workspace.id !== workspace) return { kind: "refused", why: { kind: "notAsked" } };
      const inputs = inputsOf(source, draft, "fork");
      if ("kind" in inputs) return { kind: "refused", why: inputs };
      const discard = await buildForkSpec(
        deps.plugins,
        source.agent,
        {
          paneId: pane,
          workspace: facts.workspace,
          cwd,
          ...launchRole(inputs.role),
          yolo: inputs.yolo,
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
