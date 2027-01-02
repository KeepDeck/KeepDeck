import { errorMessage } from "@keepdeck/plugin-api";
import { useCallback, useEffect, useMemo, useState } from "react";
import type { TaskDetails } from "../../ipc/generated/tasks/TaskDetails";
import { isNotRead } from "../../ipc/tasks";
import { glanceViewOf, type GlanceFrom, type GlanceView } from "../../presentation/tasks";
import type { HeldBoard } from "../../presentation/tasks/boardView";
import type { BoardDoors } from "./useBoardDialog";

/** What a glance at a task is drawn from. */
export interface GlanceSource {
  /** Null for a task the board does not hold. */
  viewOf(id: string, details: TaskDetails | null): GlanceView | null;
  /** Its details; null when they were refused: the glance says what the page
   * holds, and why is the card's to say once it is opened. */
  read(id: string): Promise<TaskDetails | null>;
}

/** The glances from the card of a task of `teamId`, or from the list for undefined, on the board of `project`. */
export function useGlances({ doors, warn }: { doors: Pick<BoardDoors, "task">; warn(message: string): void }, project: string | null, board: HeldBoard | null, teamId: string | null | undefined, teams: GlanceFrom["teams"], now: number): GlanceSource {
  const door = doors.task;
  const read = useCallback(
    async (id: string) => {
      if (project === null) return null;
      try {
        const { answer } = await door(project, id, { kind: "details" });
        return answer.kind === "details" ? answer.task : null;
      } catch (error) {
        if (!isNotRead(error)) warn(`tasks: ${id} on ${project} was not read for a glance — ${errorMessage(error)}`);
        return null;
      }
    },
    [door, warn, project],
  );
  return useMemo(
    () => ({ read, viewOf: (id, details) => (board === null ? null : glanceViewOf(id, board, details, { open: teamId === undefined ? null : { teamId }, teams, now })) }),
    [read, board, teamId, teams, now],
  );
}

/** The task `id` at a glance, while it is looked at: its details are read
 * once, as the glance comes up, and an answer that comes after it is gone is
 * let go. */
export function useGlance(id: string, { read, viewOf }: GlanceSource): GlanceView | null {
  const [came, setCame] = useState<{ id: string; details: TaskDetails | null } | null>(null);
  useEffect(() => {
    let looked = true;
    void read(id).then((details) => {
      if (looked) setCame({ id, details });
    });
    return () => {
      looked = false;
    };
  }, [id, read]);
  // Of the task looked at before it, nothing is said.
  return viewOf(id, came?.id === id ? came.details : null);
}
