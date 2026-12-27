import { useEffect, useRef, useState } from "react";
import { visibleWorkspaces, type RunningTeams } from "../domain/deck";
import type { MarkOf } from "../presentation/agentMark";
import { isPaletteChord } from "../presentation/chords";
import type { GoToPlace } from "../presentation/goTo/goToView";
import type { AgentOrchestrator } from "./agentOrchestrator";
import type { ApplicationController } from "./applicationController";
import type { Deck } from "./useDeck";
import type { useModalRouter } from "./useModalRouter";
import { useTeamShown } from "./useTeamShown";

interface GoToDeps {
  deck: Pick<Deck, "workspaces" | "activeId" | "recentTeams" | "teamShown" | "renameTeam">;
  /** The team open on the stage, or null at the team cards. */
  openTeamId: string | null;
  markOf: MarkOf;
  runningTeams: RunningTeams;
  teamActs: AgentOrchestrator["teamActs"];
  requestSuspendTeam(wsId: string, teamId: string): void;
  modal: Pick<ReturnType<typeof useModalRouter>, "goToOpen" | "openGoTo" | "closeGoTo" | "openTasksFromGoTo" | "canCloseDialog" | "closeTasks" | "tasksOpen">;
  /** A modal layer is over the window (`layering`). */
  blocked: boolean;
  /** The ways to a team and to an agent that every surface takes. */
  doors: Pick<ApplicationController, "activateTeam" | "showPane" | "selectWorkspace" | "openTask" | "resumeTeam">;
  pushAlert(title: string, message: string): void;
}

/**
 * The main window's palette, the way to a team or an agent: ⌘K and the bar's
 * button open it while nothing modal is over the window, and a pick goes
 * through the doors there are. The order of its teams is kept here too, by
 * what comes on screen.
 */
export function useGoTo({ deck, openTeamId, markOf, runningTeams, teamActs, requestSuspendTeam, modal, blocked, doors, pushAlert }: GoToDeps) {
  const [onlyRunning, setOnlyRunning] = useState(true);
  useTeamShown(deck, openTeamId);
  // With no workspace there is nowhere to go.
  const offered = visibleWorkspaces(deck.workspaces).length > 0;
  const enabled = offered && !blocked;
  const open = () => {
    if (enabled) modal.openGoTo();
  };
  const latest = useRef({ enabled, open });
  latest.current = { enabled, open };
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.repeat || event.isComposing || !isPaletteChord(event) || !latest.current.enabled) return;
      // Heard before the terminal it may be pressed in, which would send it
      // to its program.
      event.preventDefault();
      event.stopPropagation();
      latest.current.open();
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, []);
  const navigation = {
    facts: { workspaces: deck.workspaces, activeId: deck.activeId, openTeamId, recentTeams: deck.recentTeams, markOf, teamActs, teamFilter: onlyRunning ? runningTeams : null },
    toggle: () => setOnlyRunning((value) => !value),
    rename: (ws: string, team: string, name: string) => void deck.renameTeam(ws, team, name),
    alert: pushAlert,
    controlTeam: (ws: string, team: string, action: "suspend" | "resume") => {
      if (!modal.canCloseDialog) return;
      if (modal.tasksOpen) modal.closeTasks();
      else modal.closeGoTo();
      if (action === "suspend") requestSuspendTeam(ws, team);
      else doors.resumeTeam(ws, team);
    },
    onGo: (place: GoToPlace) => {
      if (!modal.canCloseDialog) return;
      if (modal.tasksOpen) modal.closeTasks();
      else modal.closeGoTo();
      if (place.kind === "team") doors.activateTeam(place.wsId, place.teamId);
      else doors.showPane(place.wsId, place.paneId);
    },
    onTask: (workspaceId: string, taskId: string) => {
      if (!modal.canCloseDialog) return;
      if (modal.tasksOpen) return doors.openTask(workspaceId, taskId, true);
      if (modal.openTasksFromGoTo({ workspaceId, taskId, expanded: true }, deck.activeId) && workspaceId !== deck.activeId) {
        doors.selectWorkspace(workspaceId);
      }
    },
  };
  return {
    door: offered ? { enabled, onOpen: open } : null,
    navigation,
    window: modal.goToOpen ? { navigation, onClose: modal.closeGoTo } : null,
  };
}

export type PaletteNavigation = ReturnType<typeof useGoTo>["navigation"];
