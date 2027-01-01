/**
 * PaneRunState: the launch state the lifecycle machine commands — a pane's
 * plan, built for one attempt, and what the machine asks of it. It keeps
 * the plans and the fork's scaffolding as the spawn-plan cache always has;
 * it decides nothing about when scaffolding goes, how long a fork may take,
 * or whether a launch is bound. Those are the machine's, and the binding
 * lane's.
 *
 * - A continued pane's plan — a fork's, a resume's — is built for its
 *   attempt (the operation's id). When the machine drops that attempt, its
 *   plan goes, and a build that lands after is refused — never installed for
 *   a launch nobody will make.
 * - The fork step only calls the plugin's hook and says how it went: the
 *   scaffolding it declared, or why not. That the call ended is said every
 *   time, in time or late, so the machine knows when the hook can no longer
 *   write.
 * - Whether a fork's launch is bound is the binding lane's verdict: the
 *   first binding it accepts for the pane, before or after the question.
 */
import { log } from "../../ipc/log";
import type { CommandId } from "../../ipc/generated/lifecycle/CommandId";
import type { Discard } from "../../ipc/generated/lifecycle/Discard";
import type { Outcome } from "../../ipc/generated/lifecycle/Outcome";
import { ownerRefused, sameCommand, type CommandOwner } from "../lifecycleSnapshot";
import type { Built, ContinuationPlans } from "./continuationPlans";
import type { StartSteps } from "./startSteps";

export interface RunStatePorts {
  seatOf: import("./reassign").AssignmentPort["observe"];
  /** Build the fork plan of `pane` from `source`, into `cwd`, as its own
   * ask's `draft` says, through the plugin's fork hook — the scaffolding it
   * declared, under its plugin; or why it was not built. */
  buildFork: ContinuationPlans["buildFork"];
  /** Build the plan that resumes `source` in `pane`, as its own ask's
   * `draft` says; or why it was not built. */
  buildResume: ContinuationPlans["buildResume"];
  due(id: CommandId): boolean;
  /** End a pane's plan and the secrets in it; a build still running for it
   * lands nowhere. */
  dropPlan(pane: string, expectedPlan?: CommandId): void;
  /** Let go of what the page holds for a pane's process, now that it is
   * over: its session slot, and — for a process replaced in place — the
   * terminal it was shown in. */
  letGo(args: { workspace: string; pane: string; replacedInPlace: boolean }): Promise<void>;
  /** The machine's command that opened the pane's process, while the page
   * holds it. */
  opened(pane: string): CommandId | null;
  /** Whether the pane's slot holds no process at all. */
  slotFree(pane: string): boolean;
  /** The bindings the binding lane accepted. */
  bindings: { subscribe(listener: (bound: { paneId: string }) => void): () => void };
  /** Tell the machine the fork step's hook call has ended. */
  hookEnded(op: number): void;
  /** The owner of a start's steps. */
  steps: Pick<StartSteps, "carry">;
}

export interface PaneRunState {
  /** The owner of the launch-state commands. */
  runState: CommandOwner;
  /** The owner of the fork step. */
  forkStep: CommandOwner;
}

const DONE: Outcome = { kind: "applied", revision: null };
/** Nothing of what the command names was there to act on. */
const UNCHANGED: Outcome = { kind: "unchanged", revision: null };
/** The launch the command ends is not the slot's: another took its place. */
const REPLACED: Outcome = ownerRefused({ kind: "gone", what: "agent" });

export function createPaneRunState(ports: RunStatePorts): PaneRunState {
  /** Each build's pane, by the operation's id. */
  const attempts = new Map<number, { pane: string; plan: CommandId }>();
  /** Attempts the machine dropped. */
  const dropped = new Set<number>();
  /** A fork may have created a copy before its pane is bound. */
  type Preparation = {
    op: number;
    undo?: (unbound: () => boolean) => Promise<void>;
    release?: () => Promise<void>;
  };
  const preparations = new Map<string, Preparation>();
  async function release(fork: Preparation) {
    try {
      await fork.release?.();
    } catch {
      log.warn("web:agents", "Could not release the fork service");
    }
  }
  /** Panes the binding lane bound, and the questions waiting on one. */
  const bound = new Set<string>();
  const waiting = new Map<string, (() => void)[]>();
  ports.bindings.subscribe(({ paneId }) => {
    const fork = preparations.get(paneId);
    if (fork) {
      preparations.delete(paneId);
      void release(fork);
    }
    bound.add(paneId);
    for (const answer of waiting.get(paneId) ?? []) answer();
    waiting.delete(paneId);
  });

  function whenBound(pane: string): Promise<void> {
    if (bound.has(pane)) return Promise.resolve();
    return new Promise((resolve) => waiting.set(pane, [...(waiting.get(pane) ?? []), resolve]));
  }

  /** A late build cannot publish or drop a newer plan. The cache checks
   * ownership again after the plugin finishes, including a fork whose
   * scaffolding still has to be reported for rollback. */
  function begin(plan: CommandId, pane: string) {
    const stands = () => !dropped.has(plan.op) && ports.due(plan);
    if (!stands()) return null;
    attempts.set(plan.op, { pane, plan });
    return stands;
  }

  /** What a command named by the launch it ends finds in the pane's slot,
   * to act on only that launch: none, when no process is there at all —
   * nothing to act on; or the refusal of one another launch replaced. */
  function notOwn(pane: string, expected: CommandId | undefined): Outcome | null {
    if (expected === undefined || sameCommand(ports.opened(pane), expected)) return null;
    return ports.slotFree(pane) ? UNCHANGED : REPLACED;
  }

  const runState: CommandOwner = {
    async carry(due) {
      const step = ports.steps.carry(due);
      if (step) return step;
      const { id, cmd } = due;
      switch (cmd.kind) {
        case "retireSeat": {
          // No await between the comparison and retirement. The machine
          // only authorizes the exact idle observation in this command.
          const current = ports.seatOf(cmd.pane);
          if (!current || current.terminal !== cmd.terminal || current.activity !== cmd.activity ||
              !sameCommand(ports.opened(cmd.pane), cmd.expectedOpen)) return REPLACED;
          ports.dropPlan(cmd.pane);
          return DONE;
        }
        case "retire": {
          const other = notOwn(cmd.pane, cmd.expectedOpen);
          if (other) return other;
          ports.dropPlan(cmd.pane);
          // The lifecycle retires a failed fork under the same operation,
          // after the hook and its PTY have settled. A later stop owns no copy.
          const rollback = preparations.get(cmd.pane);
          if (rollback?.op === id.op) {
            preparations.delete(cmd.pane);
            try {
              await rollback.undo?.(() => !bound.has(cmd.pane));
            } finally {
              await release(rollback);
            }
          }
          return DONE;
        }
        case "release": {
          const other = notOwn(cmd.pane, cmd.expectedOpen);
          if (other) return other;
          await ports.letGo({ workspace: cmd.workspace, pane: cmd.pane, replacedInPlace: cmd.inPlace });
          return DONE;
        }
        case "prepareResume": {
          const stands = begin(id, cmd.pane);
          if (!stands) return ownerRefused({ kind: "notAsked" });
          const built = await ports.buildResume({ start: cmd.start, workspace: cmd.workspace, pane: cmd.pane, source: cmd.source, draft: cmd.draft, plan: id, stands });
          return built.kind === "refused" ? ownerRefused(built.why) : DONE;
        }
        case "dropBuild": {
          dropped.add(cmd.op);
          const attempt = attempts.get(cmd.op);
          attempts.delete(cmd.op);
          if (attempt) ports.dropPlan(attempt.pane, attempt.plan);
          return DONE;
        }
        case "reportBinding":
          await whenBound(cmd.pane);
          return DONE;
        default:
          return ownerRefused({ kind: "wrongOwner", command: cmd.kind });
      }
    },
  };

  const forkStep: CommandOwner = {
    async carry({ id, cmd }) {
      if (cmd.kind !== "fork") return ownerRefused({ kind: "wrongOwner", command: cmd.kind });
      // What the hook made, even for a dropped attempt, is still there: the
      // machine's rollback takes it back from these lists.
      let built: Built<Discard>;
      let accepting = true;
      try {
        const pending: Preparation = { op: id.op };
        const stands = begin(id, cmd.pane);
        if (!stands) return ownerRefused({ kind: "notAsked" });
        built = await ports.buildFork({
          workspace: cmd.workspace, pane: cmd.pane, source: cmd.source,
          cwd: cmd.cwd, draft: cmd.draft, plan: id, stands,
          preparation: {
            handoff: crypto.randomUUID(),
            cancelled: () => !stands(),
            onFinish(releaseService) {
              pending.release = releaseService;
              if (!accepting || bound.has(cmd.pane)) void release(pending);
              else preparations.set(cmd.pane, pending);
            },
            onRollback(undo) {
              if (!accepting || bound.has(cmd.pane)) return;
              if (pending.undo) throw new Error("Fork rollback already registered");
              pending.undo = undo;
              preparations.set(cmd.pane, pending);
            },
          },
        });
      } finally {
        accepting = false;
        ports.hookEnded(id.op);
      }
      return built.kind === "refused" ? ownerRefused(built.why) : { kind: "forked", discard: built.value };
    },
  };

  return { runState, forkStep };
}
