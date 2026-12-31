import type { GitOperations } from "@keepdeck/plugin-api";
import { RangeFiles } from "./CommitFiles";
import type { FileNavigation } from "./FileSteps";
import type { OpenFile } from "./filePreview";
import type { GraphModel } from "./graphModel";
import type { Session } from "./session";
import { tagLabel } from "./tagComparison";
import type { BranchHistoryState } from "./branchHistory";

type HistoryRange = NonNullable<ReturnType<GraphModel["getSnapshot"]>>;

interface Props {
  git: GitOperations;
  session: Session;
  scope: string;
  version: string;
  search: HistoryRange;
  branch: BranchHistoryState;
  open: OpenFile;
  navigation?: FileNavigation;
  expired: boolean;
}

// Count, graph and comparison can finish in any order. Never mix a new
// walk with the merge base of an earlier pair of commits.
export function historyComparison(search: HistoryRange, branch: BranchHistoryState) {
  if (search.query.kind === "tagRange") return search.tagComparison?.choice;
  if (search.query.kind === "branchRange" && search.query.target === branch.target) {
    const base = branch.summary?.mergeBase;
    if (base?.kind === "unique") return {
      kind: "branch" as const, left: base.oid, right: branch.target.head, base: branch.target.base,
    };
  }
}

function notice({ query, tagComparison, revision, failure }: HistoryRange, branch: BranchHistoryState) {
  if (query.kind === "tagRange") {
    if (revision === undefined || !tagComparison) return !failure ? "Reading tag history…"
      : failure === "stale" ? "This tag comparison expired. Reopen the tag or press Esc to return to history."
      : "Couldn’t read this tag history. Press Esc to return to history.";
    if (!tagComparison.range.from) return (query.from.kind === "auto" ? "No earlier tag." : "From the beginning.")
      + " Showing all history leading to this tag. Choose a starting tag to compare files.";
  } else if (query.kind === "branchRange") {
    if (revision === undefined && failure) return "Couldn’t read this branch history. Retry or select another base.";
    if (branch.failure) return "Couldn’t find the merge base. Retry the count or select another base.";
    if (!branch.summary || revision === undefined) return "Reading branch history…";
    if (branch.summary.mergeBase.kind === "multiple") return "There are several merge bases. Choose a starting commit to compare files.";
    if (branch.summary.mergeBase.kind === "none") return branch.summary.shallow
      ? "No common ancestor in the local history. Fetch more history to compare files."
      : "These histories have no common ancestor. Choose another base to compare files.";
  }
}

export function HistoryFiles({ git, session, scope, version, search, branch, open, navigation, expired }: Props) {
  const { query, tagComparison, revision } = search;
  const from = tagComparison?.range.from;
  const choice = historyComparison(search, branch);
  const message = expired ? "This file list expired. Close the diff to reload the changes." : notice(search, branch);
  const tag = query.kind === "tagRange";
  return (
    <section className="kdg-detail" aria-label={tag ? "Tag changes" : "Branch changes"}>
      <header className="kdg-meta kd-selectable">
        <strong>{tag ? <>{from && <><bdi>{tagLabel(from)}</bdi> → </>}<bdi>{tagLabel(query.to)}</bdi></>
          : "Branch changes · Merge base → HEAD"}</strong>
        {choice && <code>{choice.left.slice(0, 10)} → {choice.right.slice(0, 10)}</code>}
        {!tag && branch.summary?.shallow && <span>Counts and changes use local history only.</span>}
      </header>
      {message ? <p className="kdg-clean" role="status">{message}</p>
        : revision !== undefined && choice && choice.left !== choice.right ? (
          <RangeFiles key={revision} git={git} session={session} scope={scope} version={version}
            choice={choice} invalidate={session.invalidate} navigation={navigation}
            open={source => { if (source.kind === "commit") open({ ...source, rangeRevision: revision }); }} />
        ) : <p className="kdg-clean" role="status">No file changes</p>}
    </section>
  );
}
