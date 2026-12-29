import { useRef, useState } from "react";
import { CodeView } from "@keepdeck/ui-kit/CodeView";
import { Peek } from "@keepdeck/ui-kit/Peek";
import { Segmented } from "@keepdeck/ui-kit";
import { langFor } from "@keepdeck/code-kit";
import type { PreviewScope } from "../openRequests";
import { getRuntime } from "../runtime";
import { baseName } from "../domain/tree";
import { previewKey } from "../domain/identity";
import { viewerFor } from "../domain/preview";
import { CodeIcon, OpenExternalIcon, WrapIcon } from "../icons";
import { MarkdownView } from "./MarkdownView";
import { useDocument } from "./useDocument";
import { PdfView } from "./PdfView";
import { Rendered } from "./Rendered";

const modes = [
  { value: "source", label: "Source" },
  { value: "html", label: "Preview" },
] as const;

export function FileViewer({ path, root, serial = 0, scope, onClose }: {
  scope?: PreviewScope;
  path: string;
  root: string;
  serial?: number;
  onClose: () => void;
}) {
  const opened = useDocument(path, serial, scope);
  const doc = opened?.document;
  const file = doc?.file;
  const [wrap, setWrap] = useState(false);
  const [choice, choose] = useState<{ path: string; serial: number; rendered: boolean }>();
  const viewer = doc && viewerFor(path, doc);
  const documentMode = choice?.path === path && choice.serial === serial ? choice.rendered : viewer === "markdown";
  const showRendered = (viewer === "markdown" || viewer === "html") && documentMode;
  const bodyRef = useRef<HTMLDivElement>(null);
  const headerRef = useRef<HTMLDivElement>(null);
  const openExternally = () => {
    if (!scope || scope.current()) void getRuntime().services.opener.openPath(path);
  };
  const hasText = file?.text != null;

  return (
    <Peek
      ariaLabel={`Preview of ${baseName(path)}`}
      name={baseName(path)}
      meta={
        file ? <span className="peek__meta">{formatBytes(file.size)}</span> : null
      }
      actions={
        <>
          {viewer === "html" && (
            <Segmented<"source" | "html"> size="sm" ariaLabel="HTML view"
              value={showRendered ? "html" : "source"} options={modes}
              onChange={mode => choose({ path, serial, rendered: mode === "html" })} />
          )}
          {viewer === "markdown" && (
            <button
              type="button"
              className={`peek__act${!showRendered ? " peek__act--on" : ""}`}
              onClick={() => choose({ path, serial, rendered: !showRendered })}
              title={!showRendered ? "Show rendered Markdown" : "Show Markdown source"}
              aria-label="Toggle Markdown source view"
              aria-pressed={!showRendered}
            >
              <CodeIcon />
            </button>
          )}
          {hasText && !showRendered && (
            <button
              type="button"
              className={`peek__act${wrap ? " peek__act--on" : ""}`}
              onClick={() => setWrap((on) => !on)}
              title={wrap ? "Don't wrap lines" : "Wrap lines"}
              aria-label="Toggle line wrapping"
              aria-pressed={wrap}
            >
              <WrapIcon />
            </button>
          )}
          <button
            type="button"
            className="peek__act"
            onClick={openExternally}
            title="Open in the default app"
            aria-label={`Open ${baseName(path)} in the default app`}
          >
            <OpenExternalIcon />
          </button>
        </>
      }
      path={breadcrumb(root, path)}
      // One viewer serves every open request, so a second file opened over the
      // first would otherwise inherit its offset.
      scrollKey={serial + ":" + previewKey(path, showRendered)}
      bodyRef={bodyRef}
      headerRef={headerRef}
      onClose={onClose}
    >
      {!opened && <p className="peek__note">Loading…</p>}
      {opened?.error && <p className="peek__note peek__note--bad" role="alert">{opened.error}</p>}
      {doc && (viewer === "image" || (viewer === "html" && showRendered)) &&
        <Rendered key={serial + ":" + path} document={doc} mode={viewer}
          onSource={() => choose({ path, serial, rendered: false })} />}
      {doc && viewer === "pdf" && <PdfView key={serial + ":" + path} document={doc} />}
      {file && viewer === "binary" && (
        <div className="files__binary">
          <p className="peek__note">Binary file · {formatBytes(file.size)}</p>
          <button type="button" className="form__create" onClick={openExternally}>
            Open in the default app
          </button>
        </div>
      )}
      {file?.text != null && <>
        {showRendered ? viewer === "markdown" &&
          <MarkdownView key={file.path} documentPath={file.path} text={file.text} /> :
          <CodeView text={file.text} lang={langFor(path)} wrap={wrap} scrollRef={bodyRef} controlsRef={headerRef} />}
        {file.truncated && <TruncatedNote size={file.size} />}
      </>}
    </Peek>
  );
}

/** The read stopped at the fs cap — say so under either view, in one voice. */
function TruncatedNote({ size }: { size: number }) {
  return (
    <p className="peek__note peek__note--bad">
      Preview truncated — file is {formatBytes(size)}. Open it in the default
      app to see the rest.
    </p>
  );
}

/** The file's path relative to the tree root — best effort. Falls back to the
 * tail from the root folder's name (canonicalization can make the two disagree)
 * and finally the absolute path. No root at all (a terminal-link open, which
 * has no tree) shows the absolute path verbatim — NOT the leading-slash-
 * stripped remainder a `""` base would otherwise produce. */
function breadcrumb(root: string, path: string): string {
  const base = root.replace(/[/\\]+$/, "");
  if (!base) return path;
  if (path === base) return "";
  if (path.startsWith(`${base}/`)) return path.slice(base.length + 1);
  const marker = `/${baseName(base)}/`;
  const at = path.indexOf(marker);
  return at >= 0 ? path.slice(at + marker.length) : path;
}

/** Human byte size: B / KB / MB with one decimal above a kilobyte. */
function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
}
