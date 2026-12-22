import { errorMessage } from "@keepdeck/plugin-api";
import { useEffect, useState } from "react";
import type { TextAnswer } from "../../presentation/tasks/foundView";
import type { BoardAccess } from "./useBoardDialog";

/** How long after the last key the board is asked. */
export const SEARCH_DELAY_MS = 150;

/**
 * What the search of `ws`'s tasks found for `text`, as a person types it:
 * asked once they pause, and again when the `board` changes — another
 * object, a change of what is saved too, for the search sees what is saved.
 * Only the answer to what was asked last is taken. The one before stands
 * until then, so what is shown does not blink from key to key. Null with no
 * text, and until the first answer.
 */
export function useTaskSearch({ doors, warn }: Pick<BoardAccess, "doors" | "warn">, ws: string | null, text: string, board: unknown): TextAnswer | null {
  const [answer, setAnswer] = useState<TextAnswer | null>(null);
  const asked = text.trim();
  useEffect(() => {
    if (ws === null || asked === "") {
      setAnswer(null);
      return;
    }
    let live = true;
    const timer = setTimeout(() => {
      doors.search(ws, asked).then(
        (read) => {
          if (live) setAnswer({ text: asked, matches: read.answer });
        },
        (error: unknown) => {
          warn(`tasks: a search of ${ws} was not answered — ${errorMessage(error)}`);
          if (live) setAnswer({ text: asked, matches: null });
        },
      );
    }, SEARCH_DELAY_MS);
    return () => {
      live = false;
      clearTimeout(timer);
    };
  }, [doors, warn, ws, asked, board]);
  return asked === "" ? null : answer;
}
