import { useId, useMemo, useRef, useState, useSyncExternalStore } from "react";
import type { GitSnapshot } from "@keepdeck/plugin-api";
import { BackIcon, Button, ChevronDownIcon } from "@keepdeck/ui-kit";
import { branchChoices, type BranchChoice, type BranchHistoryState, type BranchOption } from "./branchHistory";
import type { GraphModel } from "./graphModel";
import { gitName } from "./names";
import { HistoryPicker } from "./HistoryPicker";
import "./branchRange.css";

interface Props {
  graph: GraphModel;
  snapshot: GitSnapshot;
}

function detail({ choice, detail }: BranchOption) {
  return choice.kind === "creation" || choice.kind === "commit" ? detail?.slice(0, 10) : detail;
}

export function BaseButton({ graph, snapshot, state, choose, label, title, purpose = "history" }: {
  graph: Pick<GraphModel, "referenceGroups">;
  snapshot: GitSnapshot;
  state: BranchHistoryState;
  choose(value: BranchChoice): void;
  label: string;
  title: string;
  purpose?: "history" | "review";
}) {
  const anchor = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const id = useId();
  const groups = graph.referenceGroups();
  const choices = useMemo(() => open ? branchChoices(groups, snapshot, state.choice) : [], [open, groups, snapshot, state.choice]);
  return <>
    <Button size="sm" ref={anchor} className="kdg-branch-base" label={`Choose ${purpose} base · ${label}`}
      title={title} expanded={open} controls={open ? id : undefined} onClick={() => setOpen(!open)}>
      <bdi dir="ltr">{label}</bdi><ChevronDownIcon />
    </Button>
    {open && <HistoryPicker id={id} anchor={anchor} choices={choices} pick={option => choose(option.choice)}
      name={purpose === "review" ? "Review bases" : "History bases"} prompt={`Find a ${purpose} base`} placeholder="Find a branch" empty="No matching branches"
      detail={detail} close={() => setOpen(false)} />}
  </>;
}

export function BranchCounter({ graph, snapshot, state, active, open }: Props & {
  state: BranchHistoryState;
  active: boolean;
  open(choice?: BranchChoice): void;
}) {
  if (state.missing === "unborn" || (!state.target && !state.missing)) return null;
  if (!state.target) {
    const title = state.missing === "default" ? "No default branch found. Choose a history base."
      : "This history base is unavailable. Choose another branch.";
    return <BaseButton graph={graph} snapshot={snapshot} state={state} choose={open} label="Choose base" title={title} />;
  }
  const { summary, target, label } = state;
  const after = target.base.kind === "commit" && summary?.mergeBase.kind === "unique" && summary.mergeBase.oid === target.base.oid;
  const count = summary ? summary.headOnly.toLocaleString("en-US") + (summary.headOnly === 1 ? " commit" : " commits") : "Branch history";
  const relation = after ? " after " : target.base.kind === "ref" ? " not on " : " vs ";
  const limit = summary?.shallow ? " · local history" : "";
  const full = summary ? count + relation + label + limit : count + " · " + label;
  return <Button className="kdg-branch-counter" size="sm" pressed={active} label={full}
    title={(active ? "Return to full history" : "Open branch history") + " · " + full}
    onClick={() => open()}>
    <span>{count}</span>{summary && <span className="kdg-relation">{relation.trim()}</span>}
    <bdi dir="ltr">{label}</bdi>{summary?.shallow && <span>local</span>}
  </Button>;
}

export function BranchRangeBar({ graph, snapshot, selected }: Props & { selected: boolean }) {
  const state = useSyncExternalStore(graph.branch.subscribe, graph.branch.getSnapshot);
  const current = snapshot.head.kind === "branch" ? gitName(snapshot.head.branch) : "HEAD";
  return <div className="kdg-branch-range" role="group" aria-label="Branch history">
    <Button size="sm" variant="ghost" title="Back to history" onClick={graph.workingTree}><BackIcon /></Button>
    <BaseButton graph={graph} snapshot={snapshot} state={state} choose={graph.openBranch} label={state.label ?? "Choose base"}
      title={"Change history base · " + (state.label ?? "")} />
    <span aria-hidden="true">→</span>
    <bdi dir="ltr" title={current}>{current}</bdi>
    {selected && <Button size="sm" onClick={() => graph.history.select(null)}>All changes</Button>}
  </div>;
}

export function BranchBoundary({ graph }: { graph: GraphModel }) {
  const { summary, label, failure } = useSyncExternalStore(graph.branch.subscribe, graph.branch.getSnapshot);
  const base = summary?.mergeBase;
  const behind = summary && summary.baseOnly.toLocaleString("en-US") + " only on " + label;
  return <div className="kdg-boundary">
    {base?.kind === "unique" ? <Button size="sm" variant="ghost" title={"Show merge base in history · " + base.oid}
      onClick={graph.openMergeBase}>Merge base <code>{base.oid.slice(0, 9)}</code></Button>
      : failure ? <Button size="sm" onClick={graph.branch.retry}>Retry count</Button>
      : <span>{!base ? "Finding merge base…" : base.kind === "multiple" ? "Multiple merge bases"
        : summary?.shallow ? "No local merge base" : "No common ancestor"}</span>}
    {behind && <span title={behind}>{behind}</span>}
  </div>;
}
