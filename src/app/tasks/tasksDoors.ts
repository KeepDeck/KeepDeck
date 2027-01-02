import type { Project } from "../../domain/deck";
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
  goTo(projectId: string, paneId: string): void;
  /** Text into that pane's input line, not sent. */
  typeInto(paneId: string, text: string): Promise<PaneTook>;
}

/**
 * The ways into the Tasks dialog and the way back out of it, over the modal
 * router.
 */
export function tasksDoorsOf(
  router: TasksRouter,
  deck: { projects: readonly Project[]; activeId: string | null },
  { selectProject, showPane, typeInto, openTask }: Pick<ApplicationController, "selectProject" | "showPane" | "typeInto" | "openTask">,
) {
  const back = backTo(router.tasksCameFrom, deck.projects, deck.activeId);
  return {
    /** The bar's and the menu's. */
    open: () => void router.openTasks(),
    /** A team card's line. */
    openTeamBoard: (projectId: string, teamId: string) => void router.openTeamBoard({ projectId, teamId }),
    /** An agent's task, from its pane's header: that task, not the list. */
    openFromPane: (projectId: string, taskId: string) => openTask(projectId, taskId, true),
    /** A task that holds an artifact, from its row: that window gives way. */
    openFromArtifacts: (projectId: string, taskId: string) => router.openTasksFromArtifacts({ projectId, taskId }),
    /** The project a notification took the person from, by name. */
    back: back?.name ?? null,
    /** Tasks closed, that project on screen. */
    goBack() {
      if (back === null || !router.canCloseDialog) return;
      router.closeTasks();
      selectProject(back.id);
    },
    panes: {
      goTo(projectId, paneId) {
        if (!router.canCloseDialog) return;
        router.closeTasks();
        showPane(projectId, paneId);
      },
      typeInto,
    } satisfies PaneDoors,
  };
}
