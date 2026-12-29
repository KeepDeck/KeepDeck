import { langFor } from "@keepdeck/code-kit";
import type { FsPreview } from "@keepdeck/plugin-api";

export type Viewer = "markdown" | "html" | "source" | "image" | "binary" | "pdf";

export function viewerFor(path: string, document: FsPreview): Viewer {
  if (document.kind !== "text") return document.kind;
  // The native renderer accepts these suffixes even when the basename
  // selects a different grammar for the source editor.
  if (/\.html?$/i.test(path)) return document.file.truncated ? "source" : "html";
  return langFor(path) === "markdown" ? "markdown" : "source";
}
