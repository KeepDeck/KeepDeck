import { useSyncExternalStore } from "react";
import { useRuntimePart } from "./runtimeContext";
import type { ChipPreview, TrayPreview } from "./trayPreview";

/** A chip's preview as the stage reads it: the one shown, and the pointer's
 * coming onto a chip and leaving it. */
export interface TrayPreviewRead {
  preview: ChipPreview | null;
  enter: TrayPreview["enter"];
  leave: TrayPreview["leave"];
}

/** A chip's preview, from the runtime's owner of it — read again on each
 * change. */
export function useTrayPreview(): TrayPreviewRead {
  const tray = useRuntimePart("trayPreview");
  const preview = useSyncExternalStore(tray.subscribe, tray.getSnapshot);
  return { preview, enter: tray.enter, leave: tray.leave };
}
