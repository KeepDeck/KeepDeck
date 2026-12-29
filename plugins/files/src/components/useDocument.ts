import type { FsPreview } from "@keepdeck/plugin-api";
import { useEffect, useState } from "react";
import { getRuntime } from "../runtime";

export function previewError(reason: unknown) {
  switch (reason) {
    case "locked": return "This PDF is password protected. Open it in the default app to unlock it.";
    case "changed": return "The file changed. Reopen it to see the new version.";
    case "tooLarge": return "This file exceeds the preview limits.";
    case "denied": return "This file is outside the available working directories.";
    case "unsupported": return "This format is not supported.";
    case "invalid": return "The file could not be decoded.";
    case "busy": return "The preview service is busy. Try again shortly.";
    default: return "This preview is unavailable.";
  }
}

type Opened = { path: string; serial: number } & (
  | { document: FsPreview; error?: never } | { error: string; document?: never }
);

export function useDocument(path: string, serial: number) {
  const [result, receive] = useState<Opened>();
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    receive(undefined);
    const open = getRuntime().services.fs.preview;
    if (!open) {
      receive({ path, serial, error: previewError("unavailable") });
      return;
    }
    void open(path, signal).then(document => {
      if (!signal.aborted) receive({ path, serial, document });
    }, reason => {
      if (!signal.aborted) receive({ path, serial, error: previewError(reason) });
    });
    return () => controller.abort();
  }, [path, serial]);
  return result?.path === path && result.serial === serial ? result : undefined;
}
