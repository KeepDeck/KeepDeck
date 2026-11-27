/**
 * The task feature on the page, as ONE owner: the enable policy that turns
 * the boards' machines on and off, the feed every surface reads the boards
 * from, the task_* commands that exist while the boards are on AND the MCP
 * socket is up, and the human's notifications riding what the feed hears.
 * The composition root hands in ports and gets back a handle; nothing
 * about how the pieces fit lives there.
 *
 * The boards themselves are their machines': what a board holds, what it
 * refuses, what an Off still waits for and what a closing workspace drops.
 * The page holds none of it.
 *
 * The one rule this owner keeps of its own: the commands exist only for an
 * enable that answered THIS generation of the setting. A fast Off→On used
 * to trust the previous On's answer while the boards were still going off.
 * Every settings change forgets the last answer until the policy reports
 * again for the value that stands. The feed is told otherwise: the boards
 * are as the last call that went through left them, whichever value it
 * answered.
 */
import { errorMessage } from "@keepdeck/plugin-api";
import type { CommandRegistry } from "../../domain/commands";
import type { Workspace } from "../../domain/deck";
import { heldBoard, type HeldBoard, type Landed } from "../../presentation/tasks/boardView";
import { createEnablePolicy } from "../enablePolicy";
import type { EnableStatus } from "../enableStatus";
import { createBoardFeed, type BoardFeed, type BoardFeedDeps } from "./boardFeed";
import { registerTaskCommands, type TaskCommandDeps } from "./taskCommands";

export interface TasksFeatureDeps {
  registry: CommandRegistry;
  workspaces(): readonly Workspace[];
  /** The boards' doors the agents' task commands ask through. */
  doors: TaskCommandDeps["doors"];
  /** The one channel the boards publish on, a board's open, and the log. */
  channel: BoardFeedDeps;
  /** The toggle: null until the settings load settles. */
  settings: { tasks(): boolean | null; subscribe(listener: () => void): () => void };
  /** The deck's MCP socket — the agents' door to the commands. */
  socket: { up(): boolean; subscribe(listener: () => void): () => void };
  /** The boards' machines turned on and off. Off returns once every board
   * has let go. */
  boards: { enable(): Promise<unknown>; disable(): Promise<unknown> };
  /** What landed, on its board as it stands once it landed — told to the
   * person. */
  announce(landed: Landed, board: HeldBoard | null): void;
  /** The last enable transition, kept for the surfaces that say WHY. */
  status: EnableStatus;
}

export interface TasksFeature {
  /** The boards as the page holds them, for every surface that shows one. */
  feed: BoardFeed;
  /** Whether the boards are on, and the signal that they were switched —
   * and nothing else of them. */
  boards: { on(): boolean; subscribe(listener: () => void): () => void };
  /** Stops reconciling and takes the commands down. Does NOT turn the
   * boards off: their life follows the setting and the process, never the
   * page (`beforeunload` fires on every dev reload). */
  dispose(): void;
}

export function createTasksFeature(deps: TasksFeatureDeps): TasksFeature {
  /** Whether the boards are on for the setting that stands NOW — null
   * while no answer for the current value has arrived. */
  let boardsOn: boolean | null = null;
  /** The setting's generation: bumped only when its VALUE changes. The
   * settings feed fires for every setting, and forgetting the boards'
   * answer on an unrelated change took the commands down for good — the
   * policy saw nothing to do and never reported again. */
  let generation = 0;
  let lastValue: boolean | null = deps.settings.tasks();
  /** The generations whose backend call has not started yet, in order.
   * The policy queues one call per change of value; each call takes the
   * generation it was QUEUED for, not the one standing when it runs — in
   * one turn On, Off, On queues three calls, and the first must not carry
   * the third's number. A report is believed only when its generation is
   * still the one that stands. */
  const intents: number[] = [];
  let calledFor = generation;
  let unregister: (() => void) | null = null;
  let disposed = false;
  const switchedListeners = new Set<() => void>();

  const feed = createBoardFeed(deps.channel);
  // The page subscribes once in its life, the boards on or off.
  feed.start().catch((error: unknown) => {
    deps.channel.warn(`tasks: the page could not subscribe to the boards — ${errorMessage(error)}`);
  });
  const unlisten = feed.listen((landed) => deps.announce(landed, heldBoard(feed.view(landed.ws))));

  const reconcile = () => {
    if (disposed) return;
    const wanted = (deps.settings.tasks() ?? false) && boardsOn === true && deps.socket.up();
    if (wanted && unregister === null) {
      unregister = registerTaskCommands(deps.registry, { workspaces: deps.workspaces, doors: deps.doors });
    } else if (!wanted && unregister !== null) {
      unregister();
      unregister = null;
    }
  };

  const policy = createEnablePolicy(
    { desired: deps.settings.tasks, subscribe: deps.settings.subscribe },
    {
      enable: () => {
        calledFor = intents.shift() ?? generation;
        return deps.boards.enable();
      },
      disable: () => {
        calledFor = intents.shift() ?? generation;
        return deps.boards.disable();
      },
    },
    (transition) => {
      deps.status.record(transition);
      // A call that went through left the boards as it asked; one that
      // failed left them as they were.
      if (transition.ok && transition.desired !== feed.on()) {
        feed.switched(transition.desired);
        for (const listener of [...switchedListeners]) listener();
      }
      // An answer counts for the commands only for the generation that
      // stands now.
      if (calledFor !== generation) return;
      boardsOn = transition.ok && transition.desired;
      reconcile();
    },
    { target: "web:tasks", feature: "tasks" },
  );

  const stop = [
    deps.settings.subscribe(() => {
      // Only a change of THIS setting is a new generation: whatever the
      // boards answered, they answered for the old value, and nothing is
      // known until the policy reports again. Any other setting moving is
      // nothing to us.
      const value = deps.settings.tasks();
      if (value === lastValue) return;
      lastValue = value;
      generation += 1;
      // The policy queues a call for this change; it takes this number.
      if (value !== null) intents.push(generation);
      boardsOn = null;
      reconcile();
    }),
    deps.socket.subscribe(reconcile),
  ];
  reconcile();

  return {
    feed,
    boards: {
      on: feed.on,
      subscribe(listener) {
        switchedListeners.add(listener);
        return () => {
          switchedListeners.delete(listener);
        };
      },
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      for (const s of stop) s();
      unregister?.();
      unregister = null;
      unlisten();
      switchedListeners.clear();
      policy.dispose();
    },
  };
}
