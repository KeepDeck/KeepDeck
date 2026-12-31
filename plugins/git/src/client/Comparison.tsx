import { useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type Ref, type RefObject } from "react";
import { langFor } from "@keepdeck/code-kit";
import type { GitComparison, GitFileVersion, GitOperations, PaneSnapshot } from "@keepdeck/plugin-api";
import { Button, ChevronDownIcon, ChevronUpIcon, CloseIcon } from "@keepdeck/ui-kit";
import { DiffView, type DiffMode, type StepChange } from "@keepdeck/ui-kit/DiffView";
import { Markdown, type Components } from "@keepdeck/ui-kit/Markdown";
import { Segmented } from "@keepdeck/ui-kit/Segmented";
import { createReview, type AssignmentChanges, type ReviewInputs, type ReviewModel } from "./reviewModel";
import { ReviewPanel } from "./ReviewPanel";
import { gitName } from "./names";
import { LineTools, useChangeGutter, type LineControls } from "./LineTools";
import "./comparison.css";

// A Git revision has no live assets. Even an ordinary image must not fetch a URL.
const imageDescription: Components["img"] = ({ alt }) => <em>{alt?.trim() || "Image"}</em>;
const documentParts: Components = {
  a: ({ children }) => <span>{children}</span>,
};
const ignoreLink = () => {};
// Unlike the virtualized source, the whole document is parsed and mounted at once.
const previewLimit = 128 * 1024;

const modes: { value: DiffMode; label: string }[] = [
  { value: "hunks", label: "Hunks" },
  { value: "inline", label: "Inline" },
  { value: "split", label: "Split" },
  { value: "file", label: "File" },
];

function bytes(size: number) {
  return size + (size === 1 ? " byte" : " bytes");
}

export function describeFile(file: GitFileVersion | null) {
  if (!file) return "Absent";
  const { content, oid } = file;
  switch (content.kind) {
    case "binary": return "Binary · " + bytes(content.size);
    case "tooLarge": return "Too large to display · " + bytes(content.size);
    case "symlink": return "Symbolic link";
    case "gitlink": return oid ? "Submodule · " + oid : "Submodule";
    case "text": return "Text · " + bytes(new TextEncoder().encode(content.text).length);
  }
}

function markdownOf(file: GitFileVersion | null) {
  return file?.content.kind === "text" && typeof file.path === "string" && langFor(file.path) === "markdown"
    ? file.content.text : undefined;
}

/** The document the reader asked to preview. It outlives a re-read of the
 * comparison, which passes through having none. */
interface Previewed {
  scope: string;
  side: "before" | "after";
  path: string;
  filePath: GitFileVersion["path"];
  versionLabel: string;
  top: number;
}

function details({ before, after, edits }: GitComparison) {
  const notes: string[] = [];
  if (!before && after) notes.push("Added");
  if (before && !after) notes.push("Deleted");
  if (before && after) {
    if (JSON.stringify(before.path) !== JSON.stringify(after.path)) {
      notes.push(gitName(before.path) + " → " + gitName(after.path));
    }
    if (before.mode !== null && after.mode !== null && before.mode !== after.mode) {
      notes.push("Mode " + before.mode.toString(8) + " → " + after.mode.toString(8));
    }
    if (edits?.length === 0) notes.push("No line changes");
    else if (edits && textOf(before) === "") notes.push("Empty before");
    else if (edits && textOf(after) === "") notes.push("Empty after");
  }
  return notes.join(" · ");
}

function textOf(file: GitFileVersion | null) {
  if (!file) return "";
  return file.content.kind === "text" ? file.content.text : undefined;
}

type DiscussionTools = {
  inputs: ReviewInputs;
  changes?: AssignmentChanges;
  git: Pick<GitOperations, "review">;
  panes: PaneSnapshot[];
  copy(text: string): Promise<void>;
};

interface ComparisonProps {
  diffMode: DiffMode;
  wrap: boolean;
  setDiffMode(mode: DiffMode): void;
  setWrap(wrap: boolean): void;
  position?: { top: number; left: number };
  discussion?: DiscussionTools;
  comparison: GitComparison | undefined;
  controls?: LineControls;
  path: string;
  versionLabel: string;
  closeRef: Ref<HTMLButtonElement>;
  stepRef: RefObject<StepChange | null>;
  onClose(): void;
}

export function Comparison({ comparison, discussion, controls, path, versionLabel, closeRef, stepRef, onClose, position,
  diffMode, setDiffMode, wrap, setWrap }: ComparisonProps) {
  // A line review needs a gutter. Only an explicit tab choice changes the preference.
  const [reviewHunks, setReviewHunks] = useState(false);
  const mode = reviewHunks && diffMode === "file" ? "hunks" : diffMode;
  const left = textOf(comparison?.before ?? null);
  const right = textOf(comparison?.after ?? null);
  const available = !!comparison?.edits && left !== undefined && right !== undefined && !!(left || right);
  const git = discussion?.git;
  const inputs = discussion?.inputs;
  const changes = discussion?.changes;
  const opener = useRef<HTMLButtonElement>(null);
  const review = useMemo(() => available && comparison && git ? createReview(git, comparison, inputs, changes) : undefined,
    [available, comparison, git, inputs, changes]);
  const [side, setSide] = useState<"before" | "after" | null>(null);
  const [preview, setPreview] = useState<Previewed | null>(null);
  const file = available && mode === "file" && side ? comparison[side] : null;
  const markdown = markdownOf(file);
  const tooLarge = markdown !== undefined && markdown.length > previewLimit;
  let rendered: string | undefined;
  if (preview) {
    const next = comparison?.[preview.side] ?? null;
    const text = markdownOf(next);
    const moved = preview.path !== path || preview.versionLabel !== versionLabel;
    // Only a comparison that has arrived can tell that the document is gone.
    const gone = comparison && (comparison.scope !== preview.scope || !available || mode !== "file" ||
      next?.path !== preview.filePath || text === undefined || text.length > previewLimit);
    if (moved || gone) setPreview(null);
    else rendered = text;
  }
  const canStep = available && mode !== "file" && !!comparison.edits?.length;

  return (
    <>
      <header className="kdg-toolbar">
        <bdi dir="ltr" className="kdg-target" title={path}>{path}</bdi>
        {available && <Segmented className="kdg-modes" ariaLabel="Diff view" size="sm"
          options={modes} value={mode} onChange={value => {
            setReviewHunks(false);
            setDiffMode(value);
          }} />}
        <div className="kdg-options">
          {canStep && (
            <div className="kdg-change-steps" role="group" aria-label="Change navigation">
              <Button size="sm" variant="ghost" label="Previous change" title="Previous change (⌥↑)"
                keyShortcuts="Alt+ArrowUp" onClick={() => stepRef.current?.(-1)}>
                <ChevronUpIcon />
              </Button>
              <Button size="sm" variant="ghost" label="Next change" title="Next change (⌥↓)"
                keyShortcuts="Alt+ArrowDown" onClick={() => stepRef.current?.(1)}>
                <ChevronDownIcon />
              </Button>
            </div>
          )}
          {review && <ReviewToggle model={review} opener={opener} />}
          {available && <Button className="kdg-wrap" size="sm" pressed={wrap} disabled={rendered !== undefined}
            onClick={() => setWrap(!wrap)}>Wrap</Button>}
          {markdown !== undefined && (
            <Button className="kdg-markdown-toggle" size="sm" pressed={!!preview} disabled={tooLarge}
              label={tooLarge ? "Preview Markdown unavailable for large files" : "Preview Markdown"}
              title={tooLarge ? "Too large for Markdown preview" : undefined}
              onClick={() => setPreview(preview || !comparison || !side || !file ? null
                : { scope: comparison.scope, side, path, filePath: file.path, versionLabel, top: 0 })}>Preview</Button>
          )}
          <span className="kdg-version">{versionLabel}</span>
        </div>
        <Button className="kdg-close" ref={closeRef} size="sm" variant="ghost" title="Close diff" onClick={onClose}>
          <CloseIcon />
        </Button>
      </header>
      {controls && (mode !== "file" || controls.status) && (
        <LineTools controls={controls} onReview={() => {
          if (mode === "file") setReviewHunks(true);
          controls.review();
        }} />
      )}
      {comparison && <Content key={path} comparison={comparison} left={left} right={right} mode={mode} wrap={wrap}
        onFileSide={setSide} preview={preview} rendered={rendered} controls={controls} review={review} stepRef={canStep ? stepRef : null} position={position} />}
      {review && discussion && <Discussion model={review} tools={discussion} opener={opener} />}
    </>
  );
}

type ReviewProps = { model: ReviewModel; opener: RefObject<HTMLButtonElement | null> };

function ReviewToggle({ model, opener }: ReviewProps) {
  const { open } = useSyncExternalStore(model.subscribe, model.getSnapshot);
  return (
    <Button ref={opener} className="kdg-open-notes" size="sm" label="Code review" title="Code review"
      variant="ghost" expanded={open} onClick={() => open ? model.close() : model.show()}>
      <svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true" fill="none" stroke="currentColor">
        <path strokeLinejoin="round" d="M2 2.5h12v8H7L3 14v-3.5H2zM5 5.5h6M5 8h4" />
      </svg>
    </Button>
  );
}

function Discussion({ model, opener, tools }: ReviewProps & { tools: DiscussionTools }) {
  const { open } = useSyncExternalStore(model.subscribe, model.getSnapshot);
  return open ? (
    <ReviewPanel model={model} copy={tools.copy} panes={tools.panes} close={() => {
      model.close();
      opener.current?.focus({ preventScroll: true });
    }} />
  ) : null;
}

function Content({ comparison, controls, review, left, right, mode, wrap, stepRef, position, onFileSide, preview, rendered }: {
  onFileSide(side: "before" | "after" | null): void;
  preview: Previewed | null;
  rendered?: string;
  position?: ComparisonProps["position"];
  review?: ReviewModel;
  controls?: LineControls;
  comparison: GitComparison; left?: string; right?: string; mode: DiffMode; wrap: boolean; stepRef: Ref<StepChange>;
}) {
  const scroll = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const node = scroll.current;
    if (!position || !node) return;
    node.scrollTop = position.top;
    node.scrollLeft = position.left;
    const remember = () => {
      position.top = node.scrollTop;
      position.left = node.scrollLeft;
    };
    node.addEventListener("scroll", remember);
    return () => node.removeEventListener("scroll", remember);
  }, [position]);
  const page = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    if (page.current && preview) page.current.scrollTop = preview.top;
  }, [preview]);
  const { before, after, edits } = comparison;
  const changeGutter = useChangeGutter(edits, controls, review);
  const summary = details(comparison);

  if (!edits || left === undefined || right === undefined || (!before && !after)) {
    return (
      <div className="kdg-comparison-info">
        {summary && <bdi dir="ltr">{summary}</bdi>}
        <strong>Line comparison unavailable</strong>
        <div>Before · {describeFile(before)}</div>
        <div>After · {describeFile(after)}</div>
      </div>
    );
  }
  if (!left && !right) {
    return <p className="kdg-comparison-info" role="status">{summary && <bdi dir="ltr">{summary}</bdi>}Empty file</p>;
  }

  // DiffView uses one grammar for both sides, even after switching to File.
  const original = typeof before?.path === "string" ? langFor(before.path) : null;
  const updated = typeof after?.path === "string" ? langFor(after.path) : null;
  const lang = left && right && original !== updated ? null : left ? original : updated;

  return (
    <div className="kdg-comparison">
      {summary && <bdi className="kdg-comparison-summary" title={summary} dir="ltr">{summary}</bdi>}
      <div className="kdg-comparison-body">
        <div inert={rendered !== undefined} className="kdg-comparison-scroll" data-picking={changeGutter ? true : undefined} data-notes={review ? true : undefined}
          role="region" aria-label="File comparison" tabIndex={0} ref={scroll}>
          <DiffView before={left} after={right} changes={edits} mode={mode} wrap={wrap} lang={lang}
            scrollRef={scroll} stepRef={stepRef} initialSide={preview?.side} onFileSide={onFileSide} changeGutter={changeGutter} />
        </div>
        {preview && rendered !== undefined && (
          <div className="kdg-document kd-selectable" role="region" aria-label="Markdown preview" tabIndex={0}
            ref={page} onScroll={event => { preview.top = event.currentTarget.scrollTop; }}>
            <Markdown className="kdg-markdown" text={rendered} documentImage={imageDescription}
              components={documentParts} onOpenUrl={ignoreLink} />
          </div>
        )}
      </div>
    </div>
  );
}
