import type { FsPreview, FsPreviewResult } from "@keepdeck/plugin-api";
import { useEffect, useState } from "react";
import { ImageView } from "./ImageView";
import { previewError } from "./useDocument";

export function Rendered({ document, mode, onSource }: {
  document: FsPreview; mode: "html" | "image"; onSource(): void;
}) {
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
  // The opaque frame owns its scroll keys. Tab exits to this host control,
  // Shift+Tab to the Peek body. Escape works again on either side.
  return <div className="files__pagePreview">
    <iframe className="files__html" sandbox="" referrerPolicy="no-referrer"
      title="Static HTML preview" tabIndex={0} srcDoc={result.html} />
    <button type="button" className="files__return" onClick={onSource}>
      Return to Source <span>Esc to close</span>
    </button>
  </div>;
}
