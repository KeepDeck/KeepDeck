/**
 * The task feature on the page, as ONE owner: the enable policy that turns
 * the boards' machines on and off, the feed every surface reads the boards
 * from with the doors a person's surfaces ask them through, the task_*
 * commands that exist while the boards are on AND the MCP socket is up,
 * and the human's notifications riding what the feed hears. The
 * composition root hands in ports and gets back a handle; nothing about
 * how the pieces fit lives there.
 *
 * The boards themselves are their machines': what a board holds, what it
 * refuses, what an Off still waits for and what a closing workspace drops.
 * The page holds none of it.
 *
 * The commands exist only for an answer that stands for the setting's
 * value now: no call is still queued or under way behind it. A fast Off→On
 * does not register them on the previous On's answer while the boards are
 * still going off. The feed is told otherwise: the boards are as the last
 * call that went through left them, whichever value it answered.
 */
import { errorMessage } from "@keepdeck/plugin-api";
import type { CommandRegistry } from "../../domain/commands";
import type { Workspace } from "../../domain/deck";
import { isEnabling } from "../../ipc/tasks";
import { heldBoard, type HeldBoard, type Landed } from "../../presentation/tasks/boardView";
import { enablingWords } from "../../presentation/tasks/boardWords";
import { createEnablePolicy } from "../enablePolicy";
import type { EnableStatus } from "../enableStatus";
import { createBoardFeed, type BoardFeed, type BoardFeedDeps } from "./boardFeed";
import { createBoardMemory } from "./boardMemory";
import { registerTaskCommands, type AgentDoors } from "./taskCommands";
import type { BoardAccess, BoardDoors } from "./useBoardDialog";

export interface TasksFeatureDeps {
  registry: CommandRegistry;
  workspaces(): readonly Workspace[];
  /** Every door of the boards' machines: the agents' commands ask through
   * some, a person's surfaces through others. */
  doors: AgentDoors & BoardDoors;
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
  /** The boards as a person's surfaces reach them: the feed, the doors
   * they ask through and what is kept for them — one object for the page's life. */
  access: BoardAccess;
  /** Whether the boards are on, and the signal that they were switched —
   * and nothing else of them. */
  boards: { on(): boolean; subscribe(listener: () => void): () => void };
  /** Stops reconciling and takes the commands down. Does NOT turn the
   * boards off: their life follows the setting and the process, never the
   * page (`beforeunload` fires on every dev reload). */
  dispose(): void;
}

export function createTasksFeature(deps: TasksFeatureDeps): TasksFeature {
  /** Whether the boards are on, as the last answer said: believed for the
   * commands only while no call is behind it (`policy.pending()`). */
  let boardsOn = false;
  let unregister: (() => void) | null = null;
  let disposed = false;
  const switchedListeners = new Set<() => void>();
  const { doors } = deps;

  const feed: BoardFeed = createBoardFeed(deps.channel);
  const memory = createBoardMemory(feed);
  // The page subscribes once in its life, the boards on or off.
  feed.start().catch((error: unknown) => {
    deps.channel.warn(`tasks: the page could not subscribe to the boards — ${errorMessage(error)}`);
  });
  const unlisten = feed.listen((landed) => deps.announce(landed, heldBoard(feed.view(landed.ws))));

  const reconcile = () => {
    if (disposed) return;
    const wanted = deps.settings.tasks() === true && !policy.pending() && boardsOn && deps.socket.up();
    if (wanted && unregister === null) {
      unregister = registerTaskCommands(deps.registry, {
        workspaces: deps.workspaces,
        doors: { read: doors.read, find: doors.find, intent: doors.intent },
      });
    } else if (!wanted && unregister !== null) {
      unregister();
      unregister = null;
    }
  };

  const policy = createEnablePolicy(
    { desired: deps.settings.tasks, subscribe: deps.settings.subscribe },
    { enable: deps.boards.enable, disable: deps.boards.disable },
    (transition) => {
      deps.status.record(transition);
      // A call that went through left the boards as it asked; one that
      // failed left them as they were.
      if (transition.ok && transition.desired !== feed.on()) {
        feed.switched(transition.desired);
        for (const listener of [...switchedListeners]) listener();
      }
      boardsOn = transition.ok && transition.desired;
      reconcile();
    },
    { target: "web:tasks", feature: "tasks", failureDetail: (error) => (isEnabling(error) ? enablingWords(error) : null) },
  );

  // Subscribed after the policy: a change of value has queued its call by
  // the time this hears of it, so the commands go until that call answers.
  const stop = [deps.settings.subscribe(reconcile), deps.socket.subscribe(reconcile)];
  reconcile();

  return {
    access: {
      feed,
      doors: {
        intent: doors.intent,
        task: doors.task,
        newBlockers: doors.newBlockers,
        search: doors.search,
        measure: doors.measure,
        measureLabel: doors.measureLabel,
        status: doors.status,
        restoreBackup: doors.restoreBackup,
        startEmpty: doors.startEmpty,
      },
      memory,
      warn: deps.channel.warn,
    },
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
