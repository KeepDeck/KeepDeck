import type { Settings } from "../../domain/settings";
import type { Workspace } from "../../domain/deck";
import { backTo } from "../../presentation/tasks/dialogState";
import type { ApplicationController } from "../applicationController";
import type { PaneTook } from "../typeIntoPane";
import type { useModalRouter } from "../useModalRouter";
import { tasksDoorOpen } from "./door";

type TasksRouter = Pick<
  ReturnType<typeof useModalRouter>,
  "openTasks" | "openTeamBoard" | "openTasksFromArtifacts" | "closeTasks" | "canCloseDialog" | "tasksCameFrom"
>;

/** The way from a board to an agent's pane. */
export interface PaneDoors {
  /** Tasks closed, then that pane in front of the person. */
  goTo(workspaceId: string, paneId: string): void;
  /** Text into that pane's input line, not sent. */
  typeInto(paneId: string, text: string): Promise<PaneTook>;
}

/**
 * The ways into the Tasks dialog and the way back out of it, over the modal
 * router. While the app offers no board they are null, so what would show
 * one shows none.
 */
export function tasksDoorsOf(
  settings: Settings | null,
  router: TasksRouter,
  deck: { workspaces: readonly Workspace[]; activeId: string | null },
  { selectWorkspace, showPane, typeInto, openTask }: Pick<ApplicationController, "selectWorkspace" | "showPane" | "typeInto" | "openTask">,
) {
  const offered = tasksDoorOpen(settings);
  const back = backTo(router.tasksCameFrom, deck.workspaces, deck.activeId);
  return {
    offered,
    /** The bar's and the menu's. */
    open: offered ? () => void router.openTasks() : null,
    /** A team card's line. */
    openTeamBoard: offered ? (workspaceId: string, teamId: string) => void router.openTeamBoard({ workspaceId, teamId }) : null,
    /** An agent's task, from its pane's header: that task, not the list. */
    openFromPane: offered ? (workspaceId: string, taskId: string) => openTask(workspaceId, taskId, true) : null,
    /** A task that holds an artifact, from its row: that window gives way. */
    openFromArtifacts: offered ? (workspaceId: string, taskId: string) => router.openTasksFromArtifacts({ workspaceId, taskId }) : null,
    /** The workspace a notification took the person from, by name. */
    back: back?.name ?? null,
    /** Tasks closed, that workspace on screen. */
    goBack() {
      if (back === null || !router.canCloseDialog) return;
      router.closeTasks();
      selectWorkspace(back.id);
    },
    panes: {
      goTo(workspaceId, paneId) {
        if (!router.canCloseDialog) return;
        router.closeTasks();
        showPane(workspaceId, paneId);
      },
      typeInto,
    } satisfies PaneDoors,
  };
}
