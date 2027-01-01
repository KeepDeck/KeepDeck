import { invoke } from "@tauri-apps/api/core";
import type { PreviewFailure } from "./generated/filePreview/PreviewFailure";
import type { PreviewOpen } from "./generated/filePreview/PreviewOpen";
import type { PreviewMode } from "./generated/filePreview/PreviewMode";
import type { PreviewRender } from "./generated/filePreview/PreviewRender";

export type { PreviewFailure, PreviewOpen, PreviewMode, PreviewRender };

function failure(reason: unknown): PreviewFailure {
  switch (reason) {
    case "busy": case "cancelled": case "changed": case "denied": case "symlink":
    case "invalid": case "locked": case "tooLarge": case "unsupported": return reason;
    default: return "unavailable";
  }
}

/** Cancel the host work when possible and always discard a late answer. */
async function request<T>(command: string, args: Record<string, unknown>, signal?: AbortSignal): Promise<T> {
  if (signal?.aborted) throw "cancelled";
  const requestId = crypto.randomUUID();
  const cancel = () => {
    void invoke("project_preview_cancel", { requestId }).catch(() => {});
  };
  signal?.addEventListener("abort", cancel, { once: true });
  try {
    const value = await invoke<T>(command, { ...args, requestId });
    if (signal?.aborted) throw "cancelled";
    return value;
  } catch (reason) {
    throw signal?.aborted ? "cancelled" : failure(reason);
  } finally {
    signal?.removeEventListener("abort", cancel);
  }
}

export interface PreviewTarget {
  workspace: string;
  instance: string;
  team: string | null;
  assignedAt: number;
  /** The directory of a pane whose team has moved on, when that is the owner. */
  start?: string;
}

export function projectPreviewOpen(path: string, signal?: AbortSignal, target?: PreviewTarget): Promise<PreviewOpen> {
  return request("project_preview_open", { path, target }, signal);
}

export function projectPreviewRender(
  path: string, version: string, mode: PreviewMode, signal?: AbortSignal, target?: PreviewTarget,
): Promise<PreviewRender> {
  return request("project_preview_render", { path, version, mode, target }, signal);
}
