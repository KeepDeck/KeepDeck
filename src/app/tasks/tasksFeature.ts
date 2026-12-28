/**
 * The task feature on the page, as ONE owner: the boards opened once with
 * the page, the feed every surface reads them from with the doors a
 * person's surfaces ask them through, the task_* commands that exist while
 * the MCP socket is up, and the human's notifications riding what the feed
 * hears. The composition root hands in ports and gets back a handle;
 * nothing about how the pieces fit lives there.
 *
 * The boards themselves are their machines': what a board holds, what it
 * refuses and what a closing workspace drops. The page holds none of it.
 *
 * The boards may not open: another KeepDeck owns them, or the disk refuses.
 * The reason is kept for the surfaces that say it, and the next one who
 * needs them, the dialog opened or an agent's command, tries again.
 */
import { errorMessage } from "@keepdeck/plugin-api";
import type { CommandRegistry } from "../../domain/commands";
import type { Workspace } from "../../domain/deck";
import { isEnabling } from "../../ipc/tasks";
import { heldBoard, type HeldBoard, type Landed } from "../../presentation/tasks/boardView";
import { CommandRefusal } from "../../presentation/commandFailure";
import { enablingWords, commandOpenFailure } from "../../presentation/tasks/boardWords";
import { refusalOf, type EnableStatus } from "../enableStatus";
import { log } from "../../ipc/log";
import { createBoardFeed, type BoardFeed, type BoardFeedDeps } from "./boardFeed";
import { createBoardMemory } from "./boardMemory";
import type { AgentDoors } from "./taskCommands";
import { registerTaskCommands } from "../systemCommands";
import type { BoardAccess, BoardDoors } from "./useBoardDialog";

export interface TasksFeatureDeps {
  registry: CommandRegistry;
  workspaces(): readonly Workspace[];
  /** Every door of the boards' machines: the agents' commands ask through
   * some, a person's surfaces through others. */
  doors: AgentDoors & BoardDoors;
  /** The one channel the boards publish on, a board's open, and the log. */
  channel: BoardFeedDeps;
  /** The deck's MCP socket — the agents' door to the commands. */
  socket: { up(): boolean; subscribe(listener: () => void): () => void };
  /** Opens the boards' store; refused with an `Enabling`. Open already is
   * what was asked. */
  enable(): Promise<unknown>;
  /** What landed, on its board as it stands once it landed — told to the
   * person. */
  announce(landed: Landed, board: HeldBoard | null): void;
  /** How the last try to open the boards ended, for the surfaces that say
   * WHY they are not. */
  status: EnableStatus;
}

export interface TasksFeature {
  /** The boards as a person's surfaces reach them: the feed, the doors
   * they ask through and what is kept for them — one object for the page's life. */
  access: BoardAccess;
  /** Takes the commands down. The boards stay open: their life is the
   * process's, never the page's (`beforeunload` fires on every dev
   * reload). */
  dispose(): void;
}

export function createTasksFeature(deps: TasksFeatureDeps): TasksFeature {
  let unregister: (() => void) | null = null;
  let disposed = false;
  let opening: Promise<void> | null = null;
  let agentFailure = commandOpenFailure(null);
  const { doors } = deps;

  const feed: BoardFeed = createBoardFeed(deps.channel);
  const memory = createBoardMemory(feed);
  // The page subscribes once in its life, the boards open or not.
  feed.start().catch((error: unknown) => {
    deps.channel.warn(`tasks: the page could not subscribe to the boards — ${errorMessage(error)}`);
  });
  const unlisten = feed.listen((landed) => deps.announce(landed, heldBoard(feed.view(landed.ws))));

  /** The boards opened, unless they are: one try at a time, and never
   * refused — how it ended is the status's. */
  const open = (): Promise<void> => {
    if (feed.on() || disposed) return Promise.resolve();
    opening ??= deps
      .enable()
      .then(
        () => {
          if (disposed) return;
          deps.status.record({ desired: true, ok: true, detail: null });
          feed.opened();
        },
        (error: unknown) => {
          agentFailure = commandOpenFailure(isEnabling(error) ? error : null);
          const detail = isEnabling(error) ? enablingWords(error) : errorMessage(error);
          log.warn("web:tasks", `the boards did not open: ${detail}`);
          if (!disposed) deps.status.record({ desired: true, ok: false, detail });
        },
      )
      .finally(() => {
        opening = null;
      });
    return opening;
  };

  /** An agent's ask, once the boards are open — refused with why they are
   * not. */
  const opened = <A extends unknown[], R>(ask: (...args: A) => Promise<R>) =>
    async (...args: A): Promise<R> => {
      await open();
      const refusal = refusalOf(deps.status.last());
      if (!feed.on() && refusal !== null) throw new CommandRefusal(agentFailure);
      return ask(...args);
    };

  const reconcile = () => {
    if (disposed) return;
    const wanted = deps.socket.up();
    if (wanted && unregister === null) {
      unregister = registerTaskCommands(deps.registry, {
        workspaces: deps.workspaces,
        doors: { read: opened(doors.read), find: opened(doors.find), intent: opened(doors.intent) },
      });
    } else if (!wanted && unregister !== null) {
      unregister();
      unregister = null;
    }
  };

  const unsubscribe = deps.socket.subscribe(reconcile);
  reconcile();
  void open();

  return {
    access: {
      feed,
      open,
      doors: {
        intent: doors.intent,
        task: doors.task,
        newBlockers: doors.newBlockers,
        search: doors.search,
        paletteSearch: doors.paletteSearch,
        measure: doors.measure,
        measureLabel: doors.measureLabel,
        status: doors.status,
        restoreBackup: doors.restoreBackup,
        startEmpty: doors.startEmpty,
      },
      memory,
      warn: deps.channel.warn,
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      unsubscribe();
      unregister?.();
      unregister = null;
      unlisten();
    },
  };
}
