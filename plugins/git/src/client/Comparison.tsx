import { useRef, useState } from "react";
import { langFor } from "@keepdeck/code-kit";
import type { GitComparison, GitFileVersion } from "@keepdeck/plugin-api";
import { Button, Dropdown } from "@keepdeck/ui-kit";
import { DiffView, type DiffMode } from "@keepdeck/ui-kit/DiffView";
import { gitName } from "./names";
import "./comparison.css";

const modes: { value: DiffMode; label: string }[] = [
  { value: "hunks", label: "Hunks" },
  { value: "inline", label: "Inline" },
  { value: "split", label: "Split" },
  { value: "file", label: "File" },
];

function bytes(size: number) {
  return size + (size === 1 ? " byte" : " bytes");
}

function describe(file: GitFileVersion | null) {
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

function details({ before, after }: GitComparison) {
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
  }
  return notes.join(" · ");
}

function textOf(file: GitFileVersion | null) {
  if (!file) return "";
  return file.content.kind === "text" ? file.content.text : undefined;
}

export function Comparison({ comparison }: { comparison: GitComparison | undefined }) {
  const [mode, setMode] = useState<DiffMode>("hunks");
  const [wrap, setWrap] = useState(true);
  const scroll = useRef<HTMLDivElement>(null);
  // Keep view preferences while the new snapshot is being read.
  if (!comparison) return null;
  const { before, after, edits } = comparison;
  const left = textOf(before);
  const right = textOf(after);
  const summary = details(comparison);

  if (!edits || left === undefined || right === undefined || (!before && !after)) {
    return (
      <div className="kdg-comparison-info">
        {summary && <bdi dir="ltr">{summary}</bdi>}
        <strong>Line comparison unavailable</strong>
        <div>Before · {describe(before)}</div>
        <div>After · {describe(after)}</div>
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
      <div className="kdg-comparison-controls">
        <Dropdown ariaLabel="Diff view" size="sm" options={modes} value={mode} onChange={value => {
          const option = modes.find(item => item.value === value);
          if (option) setMode(option.value);
        }} />
        <Button size="sm" pressed={wrap} onClick={() => setWrap(value => !value)}>Wrap</Button>
        {!edits.length && <span>No line changes</span>}
        {before && !left && <span>Empty before</span>}
        {after && !right && <span>Empty after</span>}
      </div>
      <div className="kdg-comparison-scroll" role="region" aria-label="File comparison" tabIndex={0} ref={scroll}>
        <DiffView before={left} after={right} changes={edits} mode={mode} wrap={wrap} lang={lang} scrollRef={scroll} />
      </div>
    </div>
  );
}
