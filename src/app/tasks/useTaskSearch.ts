import { errorMessage } from "@keepdeck/plugin-api";
import { useEffect, useRef, useState } from "react";
import type { TextAnswer } from "../../presentation/tasks/foundView";
import type { PaletteRange } from "../../ipc/generated/tasks/PaletteRange";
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
 * What the search of `project`'s tasks found for `text`, as a person types it:
 * asked once they pause, and again when the `board` changes — another
 * object, a change of what is saved too, for the search sees what is saved.
 * An answer is taken for the text as it is now, and never over a newer
 * one: on a board that changes all the time an answer of a moment ago is
 * better than none. The last one stands until then, so what is shown does
 * not blink from key to key. Null with no text, and until the first answer.
 */
export function useTaskSearch(
  { doors, warn }: Pick<BoardAccess, "doors" | "warn">,
  project: string | null,
  text: string,
  board: unknown,
  palette?: { teams: Record<string, string>; life: number; range?: PaletteRange },
  version?: number,
): (TextAnswer & { version?: number }) | null {
  const [answer, setAnswer] = useState<{ project: string; scope: typeof palette; version?: number; value: TextAnswer } | null>(null);
  const asked = text.trim();
  const search = useRef<Search | null>(null);
  useEffect(() => {
    if (project === null || asked === "") {
      setAnswer(null);
      return;
    }
    const one: Search = { text: asked, timer: null, asked: 0, answered: 0 };
    search.current = one;
    return () => {
      if (one.timer !== null) clearTimeout(one.timer);
      search.current = null;
    };
  }, [doors, warn, project, asked, palette]);
  // After the one above: for a new text, too.
  useEffect(() => {
    const one = search.current;
    // An ask that waits already will see this board.
    if (project === null || one === null || one.timer !== null) return;
    one.timer = setTimeout(() => {
      one.timer = null;
      const turn = ++one.asked;
      const land = (matches: TextAnswer["matches"], version?: number) => {
        if (search.current !== one || turn < one.answered) return;
        one.answered = turn;
        setAnswer({ project, scope: palette, version, value: { text: one.text, matches } });
      };
      const pending = !palette ? doors.search(project, one.text)
        : palette.range ? doors.paletteSearch(project, one.text, palette.teams, palette.range)
        : doors.paletteSearch(project, one.text, palette.teams);
      pending.then(
        (read) => land(palette && read.life !== palette.life ? null : read.answer, read.version),
        (error: unknown) => {
          warn(`tasks: a search of ${project} was not answered — ${errorMessage(error)}`);
          land(null);
        },
      );
    }, palette?.range?.start ? 0 : SEARCH_DELAY_MS);
  }, [doors, warn, project, asked, board, palette, version]);
  if (!asked || answer?.project !== project || answer.scope !== palette) return null;
  // Unlike the board's live filter the palette can act on its current result.
  if (palette && answer.value.text !== asked) return null;
  if (palette && version !== undefined && answer.version !== undefined && answer.version < version) return null;
  return palette ? { ...answer.value, version: answer.version } : answer.value;
}
