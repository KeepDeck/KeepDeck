import type { FsPreview, FsPreviewResult } from "@keepdeck/plugin-api";
import { useEffect, useState } from "react";
import { ImageView } from "./ImageView";
import { previewError } from "./useDocument";

export function Rendered({ document, mode }: { document: FsPreview; mode: "html" | "image" }) {
  const [result, receive] = useState<Exclude<FsPreviewResult, { kind: "pdf" }> | string>();
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    void document.render(mode, signal).then(value => {
      if (!signal.aborted) receive(value.kind === mode ? value : previewError("invalid"));
    }, reason => {
      if (!signal.aborted) receive(previewError(reason));
    });
    return () => controller.abort();
  }, [document, mode]);

  if (!result) return <p className="peek__note" role="status">Preparing preview…</p>;
  if (typeof result === "string") return <p className="peek__note peek__note--bad" role="alert">{result}</p>;
  if (result.kind === "image") return <ImageView image={result} />;
  return <iframe className="files__html" sandbox="" referrerPolicy="no-referrer"
    title="Static HTML preview" tabIndex={-1} srcDoc={result.html} />;
}
