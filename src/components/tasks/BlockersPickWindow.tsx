import { useEffect, useState } from "react";
import type { PaletteView } from "../../presentation/tasks";
import { PickWindow, type PickWindowProps } from "./PickWindow";

interface BlockersPickWindowProps extends Omit<PickWindowProps, "view" | "onText"> {
  /** The parent picked for the new task, or null. */
  parent: string | null;
  viewOf(offered: readonly string[] | null): PaletteView;
  /** What a task made now under `parent` could wait on; null when the board
   * would not say. */
  read(parent: string | null): Promise<readonly string[] | null>;
}

/** The pick of what a task not made yet waits on: the board is asked as the
 * window opens, for the parent picked by then. */
export function BlockersPickWindow({ parent, viewOf, read, ...pick }: BlockersPickWindowProps) {
  const [offered, setOffered] = useState<readonly string[] | null>(null);
  useEffect(() => {
    let current = true;
    void read(parent).then((keys) => {
      if (current) setOffered(keys);
    });
    return () => {
      current = false;
    };
  }, [read, parent]);
  return <PickWindow {...pick} view={viewOf(offered)} />;
}
