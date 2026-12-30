/**
 * How an agent's pane launches — spawn, resume and fork — written once.
 *
 * Every agent's three plan hooks are the same shape: everything a launch of
 * that CLI carries (skills, permission mode, injected MCP servers, its
 * reporters, a remote target), then, for a resume or a fork, the CLI's way
 * to name the session it opens — after the store surgery a fork needs. Each
 * plugin used to write that shape three times, and a carrier added to one
 * hook and forgotten in another is no visible mistake: that pane simply comes
 * up without it. The shape lives here; a plugin supplies its [`LaunchAdapter`].
 */
import type {
  AgentHooks,
  ForkDiscard,
  ForkPlanInput,
  ModelChoice,
  ResumePlanInput,
  SpawnPlanInput,
  SpawnPlanOutput,
} from "./agents.ts";

/** One CLI's launch, in its own flags and env. */
export interface LaunchAdapter {
  /**
   * What EVERY launch of this CLI carries, pushed onto `output` (args, env,
   * env defaults). Answers `true` when it settled the launch whole — a
   * remote attach that replaces the invocation — so no session is named
   * after it and no fork surgery runs. A resume and a fork come with what
   * their conversation last ran on, when the host knows it.
   */
  stage(
    input: SpawnPlanInput & Pick<ResumePlanInput, "lastModel">,
    output: SpawnPlanOutput,
  ): boolean | void | Promise<boolean | void>;
  /** API 105. Makes the new conversation on the chosen model before the terminal, for
   * a CLI whose flags cannot carry it, and answers with what opens it. Asked
   * only when a model is chosen, with the staged plan at hand. Resolves once
   * the CLI itself confirmed the pair; throwing stops the launch. */
  start?(
    input: SpawnPlanInput & { modelChoice: ModelChoice },
    staged: Readonly<SpawnPlanOutput>,
  ): ResumeLaunch | Promise<ResumeLaunch>;
  /** What opens a recorded session: its arguments, or its arguments and
   * the environment that tells the agent's own reporter which session it is
   * — for a CLI whose reporter cannot read the arguments it was started with.
   * Throwing refuses the resume: the session cannot be opened here, and the
   * message says why. */
  resume(input: ResumePlanInput): ResumeLaunch | Promise<ResumeLaunch>;
  /** The store surgery a fork needs, then the arguments that open the fork —
   * with what of that surgery only the start needs, when there is any.
   * The staged plan is already available for operations that need the
   * same server as the eventual terminal. Throwing must leave the store untouched. */
  fork(input: ForkPlanInput, staged: Readonly<SpawnPlanOutput>): ForkLaunch | Promise<ForkLaunch>;
}

/** How a recorded session opens: its arguments, or its arguments and the
 * environment that goes with them. */
export type ResumeLaunch =
  | readonly string[]
  | { args: readonly string[]; env?: readonly (readonly [string, string])[] };

/** How a fork opens: its arguments, or its arguments and the scaffolding
 * the host removes around its start ([`ForkDiscard`]). */
export type ForkLaunch =
  | readonly string[]
  | { args: readonly string[]; discard?: ForkDiscard };

function isArgs(launch: ForkLaunch | ResumeLaunch): launch is readonly string[] {
  return Array.isArray(launch);
}

/**
 * A CLI's own YOLO switch for a launch that was asked for YOLO: the
 * arguments to place wherever the CLI wants them — none when it was not
 * asked — with the plan's word that it starts in YOLO set in the same breath,
 * so no plan can carry the switch without saying so, nor say so without it.
 */
export function yoloSwitch(
  input: Pick<SpawnPlanInput, "yolo">,
  output: Pick<SpawnPlanOutput, "yolo">,
  args: readonly string[],
): string[] {
  if (!input.yolo) return [];
  output.yolo = true;
  return [...args];
}

/**
 * A `bare.plan` that carries the CLI's YOLO switch: the floor a
 * launch keeps when its plan threw, so a pane asked for YOLO is not started
 * without it — and says it starts in it, through [`yoloSwitch`]. A plugin
 * whose floor carries more puts `yoloSwitch` into its own instead.
 */
export function yoloFloor(args: readonly string[]): NonNullable<AgentHooks["bare.plan"]> {
  return (input, output) => {
    output.args.push(...yoloSwitch(input, output, args));
  };
}

/** Put what opens a session onto the plan. */
function open(launch: ResumeLaunch, output: SpawnPlanOutput): void {
  if (isArgs(launch)) {
    output.args.push(...launch);
    return;
  }
  output.args.push(...launch.args);
  for (const [key, value] of launch.env ?? []) output.env.push([key, value]);
}

/** The three plan hooks over one adapter. */
export function launchPlans(
  adapter: LaunchAdapter,
): Required<Pick<AgentHooks, "spawn.plan" | "resume.plan" | "fork.plan">> {
  return {
    "spawn.plan": async (input, output) => {
      if (await adapter.stage(input, output)) return;
      const { modelChoice } = input;
      if (!modelChoice || !adapter.start) return;
      open(await adapter.start({ ...input, modelChoice }, output), output);
      output.modelDelivery = { choice: modelChoice, via: "process" };
    },
    "resume.plan": async (input, output) => {
      if (await adapter.stage(input, output)) return;
      open(await adapter.resume(input), output);
    },
    "fork.plan": async (input, output) => {
      if (await adapter.stage(input, output)) return;
      const launch = await adapter.fork(input, output);
      if (isArgs(launch)) {
        output.args.push(...launch);
        return;
      }
      output.args.push(...launch.args);
      if (launch.discard) output.discard = launch.discard;
    },
  };
}
