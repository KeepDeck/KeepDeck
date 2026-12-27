import { useMemo } from "react";
import type { WorkspaceRef } from "@keepdeck/plugin-api";
import { isRunPreset, type RunPreset } from "../domain";
import { useWorkspaceValue } from "./useWorkspaceValue";

export function usePresets(
  workspace: WorkspaceRef,
): [RunPreset[], (next: RunPreset[]) => void, boolean] {
  const [stored, save, ready] = useWorkspaceValue<unknown[]>(workspace, "presets", Array.isArray);
  const presets = useMemo(() => stored?.filter(isRunPreset) ?? [], [stored]);
  return [presets, save, ready];
}
