import { useEffect, useRef } from "react";
import { paneIsStuck, visibleWorkspaces } from "../domain/deck";
import type { PaneActivity } from "../domain/status";
import { isPaletteChord } from "../presentation/chords";
import type { GoToState } from "../presentation/goTo/goToStep";
import { goToView, type GoToPlace } from "../presentation/goTo/goToView";
import type { AgentRunView } from "./agentOrchestrator";
import type { ApplicationController } from "./applicationController";
import type { Deck } from "./useDeck";
import type { useModalRouter } from "./useModalRouter";
import { useTeamShown } from "./useTeamShown";

interface GoToDeps {
  deck: Pick<Deck, "workspaces" | "activeId" | "recentTeams" | "teamShown">;
  /** The team open on the stage, or null at the team cards. */
  openTeamId: string | null;
  activities: ReadonlyMap<string, PaneActivity>;
  /** What keeps a pane from coming up, as its tile is told. */
  runView: Pick<AgentRunView, "blocked" | "wakeFailed">;
  modal: Pick<ReturnType<typeof useModalRouter>, "goToOpen" | "openGoTo" | "closeGoTo">;
  /** A modal layer is over the window (`layering`). */
  blocked: boolean;
  /** The ways to a team and to an agent that every surface takes. */
  doors: Pick<ApplicationController, "activateTeam" | "showPane">;
}

/**
 * The main window's palette, the way to a team or an agent: ⌘K and the bar's
 * button open it while nothing modal is over the window, and a pick goes
 * through the doors there are. The order of its teams is kept here too, by
 * what comes on screen.
 */
export function useGoTo({ deck, openTeamId, activities, runView, modal, blocked, doors }: GoToDeps) {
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
      if (!isPaletteChord(event) || !latest.current.enabled) return;
      // Heard before the terminal it may be pressed in, which would send it
      // to its program.
      event.preventDefault();
      event.stopPropagation();
      latest.current.open();
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, []);
  return {
    /** The bar's button; null where there is nowhere to go. */
    door: offered ? { enabled, onOpen: open } : null,
    window: modal.goToOpen
      ? {
          viewOf: (state: GoToState) => goToView({ workspaces: deck.workspaces, activeId: deck.activeId, openTeamId, recentTeams: deck.recentTeams, activities, isStuck: (paneId) => paneIsStuck(paneId, runView) }, state),
          onGo: (place: GoToPlace) => {
            switch (place.kind) {
              case "team":
                return doors.activateTeam(place.wsId, place.teamId);
              case "agent":
                return doors.showPane(place.wsId, place.paneId);
            }
          },
          onClose: modal.closeGoTo,
        }
      : null,
  };
}
