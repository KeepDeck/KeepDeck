import { useMemo } from "react";
import type { ProjectRef } from "@keepdeck/plugin-api";
import { isRunPreset, type RunPreset } from "../domain";
import { useProjectValue } from "./useProjectValue";

export function usePresets(
  project: ProjectRef,
): [RunPreset[], (next: RunPreset[]) => void, boolean] {
  const [stored, save, ready] = useProjectValue<unknown[]>(project, "presets", Array.isArray);
  const presets = useMemo(() => stored?.filter(isRunPreset) ?? [], [stored]);
  return [presets, save, ready];
}
