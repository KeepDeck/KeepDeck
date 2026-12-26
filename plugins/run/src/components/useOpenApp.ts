import { useCallback } from "react";
import type { WorkspaceRef } from "@keepdeck/plugin-api";
import { openInFailed } from "../domain";
import { useRunRuntime } from "../runtime";
import { useWorkspaceValue } from "./useWorkspaceValue";

function isApp(value: unknown): value is string {
  return typeof value === "string";
}

/**
 * The workspace's "Open in" application pick, out of the plugin's
 * per-workspace storage slot — each workspace remembers its own editor.
 * The raw pick, NOT validated against the settings list here: the caller
 * resolves it via `resolveOpenApp`, so a pick temporarily missing from the
 * list survives in storage and comes back when the app is re-added.
 */
export function useOpenApp(workspace: WorkspaceRef): {
  pick: string | null;
  setPick(app: string): void;
  open(target: string, app: string): void;
} {
  const { ctx } = useRunRuntime();
  const [pick, setPick] = useWorkspaceValue(workspace, "openApp", isApp);

  const open = useCallback(
    (target: string, app: string) => {
      void ctx.services.opener
        .openPathWith(target, app)
        .catch((error) => ctx.log.warn(openInFailed(target, app, error)));
    },
    [ctx],
  );

  return { pick: pick ?? null, setPick, open };
}
