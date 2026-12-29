import { langFor } from "@keepdeck/code-kit";
import type { FsPreview } from "@keepdeck/plugin-api";

export type Viewer = "markdown" | "html" | "source" | "image" | "binary" | "pdf";

export function viewerFor(path: string, document: FsPreview): Viewer {
  if (document.kind !== "text") return document.kind;
  switch (langFor(path)) {
    case "markdown": return "markdown";
    case "html": return document.file.truncated ? "source" : "html";
    default: return "source";
  }
}
