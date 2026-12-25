import type { Workspace } from "../../domain/deck";
import { backTo } from "../../presentation/tasks/dialogState";
import type { ApplicationController } from "../applicationController";
import type { PaneTook } from "../typeIntoPane";
import type { useModalRouter } from "../useModalRouter";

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
 * router.
 */
export function tasksDoorsOf(
  router: TasksRouter,
  deck: { workspaces: readonly Workspace[]; activeId: string | null },
  { selectWorkspace, showPane, typeInto, openTask }: Pick<ApplicationController, "selectWorkspace" | "showPane" | "typeInto" | "openTask">,
) {
  const back = backTo(router.tasksCameFrom, deck.workspaces, deck.activeId);
  return {
    /** The bar's and the menu's. */
    open: () => void router.openTasks(),
    /** A team card's line. */
    openTeamBoard: (workspaceId: string, teamId: string) => void router.openTeamBoard({ workspaceId, teamId }),
    /** An agent's task, from its pane's header: that task, not the list. */
    openFromPane: (workspaceId: string, taskId: string) => openTask(workspaceId, taskId, true),
    /** A task that holds an artifact, from its row: that window gives way. */
    openFromArtifacts: (workspaceId: string, taskId: string) => router.openTasksFromArtifacts({ workspaceId, taskId }),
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
