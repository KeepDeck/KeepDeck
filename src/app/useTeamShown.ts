import { useEffect } from "react";
import type { Deck } from "./useDeck";

/** Tells the deck of each team that comes on screen, at once: the way back
 * to the last one is good from the first moment. Null at the team cards. */
export function useTeamShown({ teamShown }: Pick<Deck, "teamShown">, teamId: string | null): void {
  useEffect(() => {
    if (teamId !== null) teamShown(teamId);
  }, [teamShown, teamId]);
}
