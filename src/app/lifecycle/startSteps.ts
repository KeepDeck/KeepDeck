/**
 * StartSteps: the steps of a pane's start the lifecycle machine commands of
 * the page's run state — probe the folder it wakes in, build its plan,
 * measure its first size, hand its launch to the terminal, read the
 * registry of its conversation. Each step is carried for the pane its
 * target names, and only while the target still names the pane as the
 * page's facts show it and the command is still the machine's: checked
 * before the step and after each wait in it. A target the facts moved past
 * is answered stale, with the set of facts that shows it, and the machine
 * decides again. Nothing here decides whether, when or how a pane starts.
 *
 * A launch handed over is remembered with what the machine named it by, so
 * its process's end is reported as that launch's — and only while the
 * pane's slot still holds it.
 */
import { ownerRefused, sameCommand, type CommandOwner } from "../lifecycleSnapshot";
import type { CommandId } from "../../ipc/generated/lifecycle/CommandId";
import type { Dir } from "../../ipc/generated/lifecycle/Dir";
import type { ExitReport } from "../../ipc/generated/lifecycle/ExitReport";
import type { LaunchOwner } from "../../ipc/generated/lifecycle/LaunchOwner";
import type { MeasureResult } from "../../ipc/generated/lifecycle/MeasureResult";
import type { ModelChoice } from "../../ipc/generated/lifecycle/ModelChoice";
import type { Outcome } from "../../ipc/generated/lifecycle/Outcome";
import type { PermitId } from "../../ipc/generated/lifecycle/PermitId";
import type { PlanMode } from "../../ipc/generated/lifecycle/PlanMode";
import type { PlanResult } from "../../ipc/generated/lifecycle/PlanResult";
import type { RegistryResult } from "../../ipc/generated/lifecycle/RegistryResult";
import type { RunId } from "../../ipc/generated/lifecycle/RunId";
import type { SessionKey } from "../../ipc/generated/lifecycle/SessionKey";
import type { StartResult } from "../../ipc/generated/lifecycle/StartResult";
import type { StartTarget } from "../../ipc/generated/lifecycle/StartTarget";
import type { TileAnswer } from "../../ipc/arrangement";
import type { AskedPlan, StartPlanBuilt } from "../spawnSpecs";
import { staleStep, type StartFactsPort } from "./startFacts";

/** What a live-session registry says of a conversation: open in a process,
 * not, not known — or the agent keeps no registry. */
export type RegistryAnswer = "live" | "absent" | "unknown" | null;

export interface StartStepPorts {
  facts: StartFactsPort;
  /** The command is still the machine's: in its newest snapshot. */
  due(id: CommandId): boolean;
  /** The permit the machine shows the pane's launch let in under, before
   * the page has it. */
  permitOf(pane: string): PermitId | null;
  /** Whether `dir` is there. */
  probe(dir: Dir): Promise<{ exists: boolean }>;
  /** Build the pane's plan in `cwd` for the machine's command `plan`, of
   * its attempt `run`: fresh, on the model of `choice` when one is asked
   * for, or resuming `resume` — installed only while it `stands`. */
  build(args: {
    workspace: string;
    pane: string;
    run: RunId;
    cwd: string;
    resume: { source: SessionKey; origin: "restore" | "manual"; retry: boolean } | null;
    choice: ModelChoice | null;
    plan: CommandId;
    stands: () => boolean;
  }): Promise<StartPlanBuilt>;
  /** The plan the machine asked for, as the pane's plan was built — by
   * whichever command built it — while it stands. */
  planOf(pane: string): AskedPlan | null;
  deliverContinuation(pane: string, plan: CommandId, command: CommandId, landing: () => string | null, stands: () => boolean): Promise<void>;
  /** Settles once this page life's terminals are claimed: a session opened
   * before has no screen for good. */
  claimed(): Promise<void>;
  /** The first size of the pane's tile as the facts stand now. */
  measure(workspace: string, pane: string): Promise<TileAnswer>;
  /** Whether the pane's slot holds no process. */
  slotFree(pane: string): boolean;
  /** Open the pane's process with its plan, in `cwd`, at `cols`×`rows`,
   * under the machine's permit and open — a resumed one's plan marked with
   * whose resume it is now: the plan's own mark of the conversation's
   * messages, as it was opened; none when there was nothing to open. `choice`
   * is the model this open asks for, never the plan's word of it. */
  launch(args: {
    workspace: string;
    pane: string;
    cwd: string;
    cols: number;
    rows: number;
    permit: PermitId;
    owner: LaunchOwner;
    open: CommandId;
    afterTerminal?: number;
    origin: "restore" | "manual" | null;
    choice: ModelChoice | null;
  }): { postbackMark: number } | null;
  /** The machine's command that opened the pane's process, while the page
   * holds it. */
  opened(pane: string): CommandId | null;
  /** The pane's own messages counted so far. */
  postbacks(pane: string): number;
  /** What the agent's live-session registry says of `source`. */
  registry(source: SessionKey): Promise<RegistryAnswer>;
}

export interface StartSteps {
  /** Carry a start step out; null for a command that is none. */
  carry(due: Parameters<CommandOwner["carry"]>[0]): Promise<Outcome> | null;
  /** The pane's process ended with `code`: the report of the launch the
   * machine opened it under, or none for a process the machine did not
   * open — or one its slot no longer holds. The same end told again while
   * the slot still holds its launch is the same report, read as it first
   * ended: the machine answers it as it did. */
  exitReport(pane: string, code: number | null): ExitReport | null;
}

const REGISTRY: Record<Exclude<RegistryAnswer, null>, RegistryResult> = { live: "live", absent: "free", unknown: "unknown" };

const PLANNED: Record<Extract<StartPlanBuilt, "unavailable" | "unsupported">, PlanResult> = {
  unavailable: { kind: "unavailable" },
  unsupported: { kind: "unsupported" },
};

/** A command the machine sends a data owner. */
type Command = Parameters<CommandOwner["carry"]>[0]["cmd"];

function start(result: StartResult): Outcome {
  return { kind: "start", result };
}

/** The model a command asks its pane to start on: a new conversation's only. */
function choiceOf(mode: PlanMode): ModelChoice | null {
  return mode.kind === "fresh" ? (mode.choice ?? null) : null;
}

export function createStartSteps(ports: StartStepPorts): StartSteps {
  /** Each launch handed over, by pane, until its end is reported: what it
   * is reported under. */
  const launches = new Map<string, { workspace: string; run: RunId; open: CommandId; postbackMark: number; ended?: ExitReport }>();

  /** The step goes on: its command is the machine's, its target the pane's
   * — and, for a step of a size, the pane's size still measured from the
   * same facts. Otherwise its answer: stale, as of the newest facts. */
  function held(id: CommandId, target: StartTarget, epoch?: number): Outcome | null {
    const stale = staleStep(ports.facts, ports.due(id), target);
    if (stale || epoch === undefined || ports.facts.sizeEpoch(target.pane) === epoch) return stale;
    return start({ kind: "stale", seq: ports.facts.seq() });
  }

  async function probeDir(id: CommandId, target: StartTarget, dir: Dir): Promise<Outcome> {
    let probed: { exists: boolean };
    try {
      probed = await ports.probe(dir);
    } catch {
      return held(id, target) ?? start({ kind: "probed", result: "fault" });
    }
    return held(id, target) ?? start({ kind: "probed", result: probed.exists ? "present" : "missing" });
  }

  async function preparePlan(id: CommandId, cmd: Extract<Command, { kind: "preparePlan" }>): Promise<Outcome> {
    const { target, mode, cwd } = cmd;
    // A fork's plan is the fork step's, built before this pane's start.
    if (mode.kind === "fork") return ownerRefused({ kind: "notAsked" });
    const resume = mode.kind === "resume" ? { source: mode.source, origin: mode.origin, retry: mode.retry } : null;
    const built = await ports.build({ workspace: target.workspace, pane: target.pane, run: target.run, cwd, resume, choice: choiceOf(mode), plan: id, stands: () => held(id, target) === null });
    const stale = held(id, target);
    if (stale) return stale;
    if (built === "superseded") return start({ kind: "stale", seq: ports.facts.seq() });
    if (built === "ready") return start({ kind: "prepared", result: { kind: "ready", plan: id } });
    if (typeof built === "object") return start({ kind: "prepared", result: { kind: "failed" } });
    return start({ kind: "prepared", result: PLANNED[built] });
  }

  /** The pane's first size for `epoch`, while the pane's size is still
   * measured from what `epoch` names. A size known before the permit waits
   * for this page life's terminals too — a session opened before they are
   * claimed has no screen for good — and is checked again after. */
  async function measure(id: CommandId, target: StartTarget, plan: CommandId, before: boolean, epoch: number): Promise<Outcome> {
    const measured = (result: MeasureResult) => held(id, target, epoch) ??
      (sameCommand(ports.planOf(target.pane)?.command ?? null, plan)
        ? start({ kind: "measured", result })
        : start({ kind: "stale", seq: ports.facts.seq() }));
    let answer: TileAnswer;
    try {
      answer = await ports.measure(target.workspace, target.pane);
    } catch {
      return measured({ kind: "fault", code: "ask", epoch });
    }
    if (answer.kind === "fault") return measured({ kind: "fault", code: "ask", epoch });
    const { size } = answer;
    if (size.kind === "notYet") return measured({ kind: "notYet", missing: size.missing.kind, epoch });
    if (before) {
      const stale = held(id, target, epoch);
      if (stale) return stale;
      try {
        await ports.claimed();
        await ports.deliverContinuation(target.pane, plan, id,
          () => held(id, target, epoch) ? null : ports.facts.localCwd(target.pane),
          () => held(id, target) === null);
      } catch {
        return measured({ kind: "fault", code: "claimed", epoch });
      }
    }
    return measured({ kind: "grid", cols: size.grid.cols, rows: size.grid.rows, epoch });
  }

  function openPane(id: CommandId, cmd: Extract<Command, { kind: "openPane" }>): Outcome {
    const { target } = cmd;
    const pane = target.pane;
    const plan = ports.planOf(pane);
    // Read last, with nothing between them and the open: its size still the
    // pane's, its permit still the one the machine shows, its plan still the
    // one the machine named, and its slot empty.
    const stands =
      held(id, target, cmd.epoch) === null &&
      ports.permitOf(pane) === cmd.permit &&
      plan !== null &&
      sameCommand(plan.command, cmd.plan) &&
      ports.slotFree(pane);
    const stale = start({ kind: "stale", seq: ports.facts.seq() });
    if (!plan || !stands) return stale;
    const origin = cmd.mode.kind === "resume" ? cmd.mode.origin : null;
    // In the folder the machine's permit is for: a continued conversation's
    // plan is built where it was recorded, and its pane can land elsewhere.
    // A remote pane's permit names no folder; it runs where its plan was
    // built for.
    const cwd = cmd.dir ?? plan.cwd;
    const launched = ports.launch({ workspace: target.workspace, pane, cwd, cols: cmd.cols, rows: cmd.rows, permit: cmd.permit, owner: cmd.owner, open: id, afterTerminal: cmd.afterTerminal, origin, choice: choiceOf(cmd.mode) });
    if (!launched) return stale;
    // A launch whose slot no longer holds it has ended: told or not, no
    // end of it is reported any more.
    for (const [other, launch] of launches) {
      if (!sameCommand(ports.opened(other), launch.open)) launches.delete(other);
    }
    launches.set(pane, { workspace: target.workspace, run: target.run, open: id, postbackMark: launched.postbackMark });
    return start({ kind: "handedOff", open: id });
  }

  async function readRegistry(id: CommandId, target: StartTarget, source: SessionKey): Promise<Outcome> {
    let said: RegistryAnswer;
    try {
      said = await ports.registry(source);
    } catch {
      said = "unknown";
    }
    return held(id, target) ?? start({ kind: "registry", result: said === null ? "noRegistry" : REGISTRY[said] });
  }

  /** A step that waits: checked right before it starts too. */
  const waits = (id: CommandId, target: StartTarget, step: () => Promise<Outcome>, epoch?: number) =>
    Promise.resolve().then(() => held(id, target, epoch) ?? step());

  return {
    carry({ id, cmd }) {
      switch (cmd.kind) {
        case "probeDir":
          return waits(id, cmd.target, () => probeDir(id, cmd.target, cmd.dir));
        case "preparePlan":
          return waits(id, cmd.target, () => preparePlan(id, cmd));
        case "measure":
          return waits(id, cmd.target, () => measure(id, cmd.target, cmd.plan, cmd.pass.kind === "before", cmd.epoch), cmd.epoch);
        case "openPane":
          return Promise.resolve(openPane(id, cmd));
        case "readRegistry":
          return waits(id, cmd.target, () => readRegistry(id, cmd.target, cmd.source));
        default:
          return null;
      }
    },
    exitReport(pane, code) {
      const launch = launches.get(pane);
      if (!launch) return null;
      if (!sameCommand(ports.opened(pane), launch.open)) {
        launches.delete(pane);
        return null;
      }
      // Read once, as it ended: told again, the same report, whatever was
      // said or counted since.
      launch.ended ??= { workspace: launch.workspace, pane, run: launch.run, open: launch.open, code, postbackMark: launch.postbackMark, postbacks: ports.postbacks(pane) };
      return launch.ended;
    },
  };
}
