import { useEffect, useState } from "react";
import type { PaletteView } from "../../presentation/tasks";
import { PickWindow, type PickWindowProps } from "./PickWindow";

interface BlockersPickWindowProps extends Omit<PickWindowProps, "view" | "onText"> {
  /** The epic picked for the new task, or null. */
  epic: string | null;
  viewOf(offered: readonly string[] | null): PaletteView;
  /** What a task made now under `epic` could wait on; null when the board
   * would not say. */
  read(epic: string | null): Promise<readonly string[] | null>;
}

/** The pick of what a task not made yet waits on: the board is asked as the
 * window opens, for the epic picked by then. */
export function BlockersPickWindow({ epic, viewOf, read, ...pick }: BlockersPickWindowProps) {
  const [offered, setOffered] = useState<readonly string[] | null>(null);
  useEffect(() => {
    let current = true;
    void read(epic).then((keys) => {
      if (current) setOffered(keys);
    });
    return () => {
      current = false;
    };
  }, [read, epic]);
  return <PickWindow {...pick} view={viewOf(offered)} />;
}
