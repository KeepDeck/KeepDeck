import { errorMessage } from "@keepdeck/plugin-api";
import { useEffect, useRef, useState } from "react";
import type { TextAnswer } from "../../presentation/tasks/foundView";
import type { BoardAccess } from "./useBoardDialog";

/** How long after the last key the board is asked. */
export const SEARCH_DELAY_MS = 150;

/** The asks for one text. */
interface Search {
  text: string;
  timer: ReturnType<typeof setTimeout> | null;
  /** How many were asked, and which of them was answered last. */
  asked: number;
  answered: number;
}

/**
 * What the search of `ws`'s tasks found for `text`, as a person types it:
 * asked once they pause, and again when the `board` changes — another
 * object, a change of what is saved too, for the search sees what is saved.
 * An answer is taken for the text as it is now, and never over a newer
 * one: on a board that changes all the time an answer of a moment ago is
 * better than none. The last one stands until then, so what is shown does not blink from key to key. Null with no
 * text, and until the first answer.
 */
export function useTaskSearch({ doors, warn }: Pick<BoardAccess, "doors" | "warn">, ws: string | null, text: string, board: unknown): TextAnswer | null {
  const [answer, setAnswer] = useState<TextAnswer | null>(null);
  const asked = text.trim();
  const search = useRef<Search | null>(null);
  useEffect(() => {
    if (ws === null || asked === "") {
      setAnswer(null);
      return;
    }
    const one: Search = { text: asked, timer: null, asked: 0, answered: 0 };
    search.current = one;
    return () => {
      if (one.timer !== null) clearTimeout(one.timer);
      search.current = null;
    };
  }, [doors, warn, ws, asked]);
  // After the one above: for a new text, too.
  useEffect(() => {
    const one = search.current;
    // An ask that waits already will see this board.
    if (ws === null || one === null || one.timer !== null) return;
    one.timer = setTimeout(() => {
      one.timer = null;
      const turn = ++one.asked;
      const land = (matches: TextAnswer["matches"]) => {
        if (search.current !== one || turn < one.answered) return;
        one.answered = turn;
        setAnswer({ text: one.text, matches });
      };
      doors.search(ws, one.text).then(
        (read) => land(read.answer),
        (error: unknown) => {
          warn(`tasks: a search of ${ws} was not answered — ${errorMessage(error)}`);
          land(null);
        },
      );
    }, SEARCH_DELAY_MS);
  }, [doors, warn, ws, asked, board]);
  return asked === "" ? null : answer;
}
