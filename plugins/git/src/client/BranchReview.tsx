import { useCallback, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ComponentProps, type ReactNode } from "react";
import type { GitHead, GitName, GitReference, GitSnapshot, PaneSnapshot, ReviewProvenance, ReviewRound, TeamSnapshot } from "@keepdeck/plugin-api";
import { BackIcon, Button } from "@keepdeck/ui-kit";
import { BaseButton } from "./BranchRange";
import { BranchReviewStream, type Arrival, type ReviewView } from "./BranchReviewStream";
import type { CopyReviewText } from "./BranchReviewNotes";
import type { BranchHistoryState } from "./branchHistory";
import { createBranchReviewFiles, recordedRound, type BranchComparison, type RoundGit } from "./branchReviewFiles";
import { BranchReviewInputs, createBranchReview, type BranchInput, type ReviewAttempts } from "./branchReviewModel";
import { createBranchDiscussions } from "./discussionStore";
import { ReviewNotificationMemory } from "./branchReviewNotifications";
import type { GraphModel } from "./graphModel";
import { gitName } from "./names";
import { AssignmentChanges } from "./reviewModel";
import { NextReviewRound } from "./NextReviewRound";

type Pair = { choice: BranchComparison; label: string; branch: string;
  /** As Git names it. Null with a detached HEAD. */
  ref: GitName | null;
  /** The round this is the record of, when the checkout has left it. */
  recorded?: ReviewRound;
  /** The comparison left for a round of this one, and the place in it. */
  from?: { pair: Pair; arrive: Arrival } };
type Reading = { inputs: BranchReviewInputs; attempts: ReviewAttempts; view: ReviewView };
const recentComparisons = 32;

export class BranchReviewMemory {
  readonly inputs = new BranchReviewInputs();
  private readonly comparisons = new Map<string, Reading>();
  private readonly pendingDrafts: ReviewAttempts["drafts"] = new Map();
  readonly notifications = new ReviewNotificationMemory();
  private readonly pendingPublications = new Map<string, NonNullable<ReviewAttempts["publication"]>>();

  reading(key: string) {
    const saved = this.comparisons.get(key);
    const publications = this.pendingPublications;
    const value: Reading = saved ?? { inputs: this.inputs,
      attempts: {
        drafts: this.pendingDrafts, locations: new Map(),
        get publication() { return publications.get(key); },
        set publication(value) {
          if (value) publications.set(key, value);
          else publications.delete(key);
        },
      },
      view: { filter: "", hideViewed: false, mode: "inline", viewed: new Set(), closed: new Set(), collapseAll: false } };
    if (saved) this.comparisons.delete(key);
    this.comparisons.set(key, value);
    if (this.comparisons.size > recentComparisons) {
      const oldest = this.comparisons.keys().next();
      if (!oldest.done) this.comparisons.delete(oldest.value);
    }
    return value;
  }
}

function pairFor(branch: BranchHistoryState, snapshot: GitSnapshot): Pair | undefined {
  const { target, summary, label } = branch;
  const merge = summary?.mergeBase;
  if (!target || !summary || summary.scope !== snapshot.scope || summary.version !== snapshot.repository?.graphVersion ||
      merge?.kind !== "unique" || snapshot.head.kind === "unborn" || target.head !== snapshot.head.oid) return;
  return {
    choice: { kind: "branch", left: merge.oid, right: target.head, base: target.base },
    label: label ?? "Comparison base",
    branch: snapshot.head.kind === "branch" ? gitName(snapshot.head.branch) : "HEAD",
    ref: snapshot.head.kind === "branch" ? snapshot.head.branch : null,
  };
}

const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
/** Recorded bytes as Git's reader would name them: text wherever it can. */
function nameOf(bytes: number[]): GitName {
  try {
    return decoder.decode(Uint8Array.from(bytes));
  } catch {
    return { bytes };
  }
}

/** No name of Git's holds a NUL, so text and bytes never meet. */
const nameKey = (name: GitName) => typeof name === "string" ? name : "\0" + name.bytes.join();

function branchKey(ref: GitName | null) {
  return ref === null ? null : nameKey(ref);
}

/** Refs by name. The list is gone through once, when first asked. */
function refLookup(refs: readonly GitReference[] = []) {
  let byName: Map<string, GitReference> | undefined;
  return (name: GitName) => {
    byName ??= new Map(refs.map(ref => [nameKey(ref.name), ref]));
    return byName.get(nameKey(name));
  };
}

/** The comparison a round recorded. */
function pairOf({ kind, before, after, base, branch }: ReviewProvenance): Pair | undefined {
  if (kind !== "branch" || !before || !after || !base) return;
  const name = base.reference && nameOf(base.reference);
  const ref = branch && nameOf(branch);
  return {
    choice: { kind: "branch", left: before, right: after, base: name ? { kind: "ref", name, oid: base.oid } : { kind: "commit", oid: base.oid } },
    label: name ? gitName(name) : base.oid.slice(0, 8),
    branch: ref ? gitName(ref) : "HEAD",
    ref,
  };
}

/** Whether the checkout is still where a round was made. Only then does Git
 * open its comparison as the branch's own. */
function stands({ choice: { right, base }, ref }: Pair, head: GitHead, refNamed: ReturnType<typeof refLookup>) {
  if (head.kind === "unborn" || head.oid !== right) return false;
  if (branchKey(ref) !== branchKey(head.kind === "branch" ? head.branch : null)) return false;
  return base.kind === "commit" || refNamed(base.name)?.oid === base.oid;
}

function comparisonKey(identity: string, { choice, ref, recorded }: Pair) {
  const key = [identity, branchKey(ref), choice.left, choice.right, choice.base];
  return JSON.stringify(recorded ? [...key, recorded.reviewUid, recorded.number] : key);
}

function baseStatus(branch: BranchHistoryState) {
  if (branch.failure) return "Couldn’t read the branch comparison.";
  if (branch.missing === "default") return "Choose a base to review this branch.";
  if (branch.missing) return "This base is unavailable. Choose a review base.";
  const base = branch.summary?.mergeBase;
  if (!base || branch.loading || base.kind === "unique") return "Finding merge base…";
  if (base.kind === "multiple") return "Multiple merge bases. Choose a review base.";
  return branch.summary?.shallow ? "No local merge base." : "No common ancestor.";
}

type Props = {
  identity: string;
  checkout: string;
  memory: BranchReviewMemory;
  git: Parameters<typeof createBranchReviewFiles>[0] & RoundGit;
  graph: Pick<GraphModel, "referenceGroups"> & { branch: Pick<GraphModel["branch"], "choose" | "retry"> };
  snapshot: GitSnapshot;
  branch: BranchHistoryState;
  panes: PaneSnapshot[];
  teams?: TeamSnapshot[];
  changes?: AssignmentChanges;
  copy: CopyReviewText;
  invalidate: Parameters<typeof createBranchReviewFiles>[4];
  back(): void;
};

export function BranchReview({ identity, checkout, memory, git, graph, snapshot, branch, panes, teams, changes, copy, invalidate, back }: Props) {
  const live = pairFor(branch, snapshot);
  // The pane holds its comparison through Git updates. Each new opening
  // starts with the live comparison, while readings keep their own state.
  const [pinned, setPinned] = useState<Pair>();
  const [reload, setReload] = useState(0);
  const pair = pinned ?? live;
  // Each discussion drawn asks whether its round can be opened.
  const refs = snapshot.repository?.refs;
  const refNamed = useMemo(() => refLookup(refs), [refs]);
  const backButton = useRef<HTMLButtonElement>(null);
  useLayoutEffect(() => { backButton.current?.focus({ preventScroll: true }); }, []);
  useLayoutEffect(() => {
    if (pair && !pinned) setPinned(pair);
  }, [pair, pinned]);

  const key = pair && comparisonKey(identity, pair);
  const latest = live && comparisonKey(identity, live);
  const currentRef = snapshot.head.kind === "branch" ? snapshot.head.branch : null;
  const previousBranch = pinned && branchKey(pinned.ref) !== branchKey(currentRef);
  const previousComparison = !!pinned && (live ? latest !== key
    : !!pinned.recorded || !stands(pinned, snapshot.head, refNamed));
  const header = <>
    <Button ref={backButton} size="sm" variant="ghost" title="Back to graph" onClick={back}><BackIcon /></Button>
    <BaseButton purpose="review" graph={graph} snapshot={snapshot} state={branch}
      label={pair?.label ?? branch.label ?? "Choose base"} title="Change review base"
      choose={choice => {
        if (JSON.stringify(choice) === JSON.stringify(branch.choice) && key === latest) return;
        graph.branch.choose(choice);
        setPinned(undefined);
      }} />
    {pair && <details className="kdg-stream-range">
      <summary title={pair.choice.left + " → " + pair.choice.right}><span className="kdg-compare" aria-hidden="true">→</span> <bdi dir="ltr">{pair.branch}</bdi></summary>
      <dl>
        <dt>Merge base</dt><dd><code>{pair.choice.left}</code></dd>
        <dt>Tip</dt><dd><code>{pair.choice.right}</code></dd>
      </dl>
    </details>}
    {previousComparison && <Button size="sm" onClick={() => {
      if (!previousBranch && latest && key) {
        const current = memory.reading(key).view.published;
        memory.reading(latest).view.current ??= current;
      }
      setPinned(live);
    }}>Review latest{(previousBranch || !live) && <> · <bdi dir="ltr">{currentRef === null ? "HEAD" : gitName(currentRef)}</bdi></>}</Button>}
    {pair?.from && <Button size="sm" title={pair.from.pair.label + " → " + pair.from.pair.choice.right.slice(0, 8)}
      onClick={() => {
        if (!pair.from) return;
        const { pair: previous, arrive } = pair.from;
        memory.reading(comparisonKey(identity, previous)).view.arrive = arrive;
        setPinned(previous);
      }}>Back to previous comparison</Button>}
  </>;
  function openRound(round: ReviewProvenance, current: ReviewRound) {
    const found = pairOf(round);
    if (!pair || !found) return;
    if (!stands(found, snapshot.head, refNamed)) {
      if (!recordedRound(git, current)) return;
      found.recorded = current;
    }
    const wanted = comparisonKey(identity, found);
    if (wanted === key) return;
    return (arrive: Arrival, left: Arrival) => {
      const next = memory.reading(wanted).view;
      next.arrive = arrive;
      next.current = current;
      // One step back, or going to and fro would keep every one of them.
      const opened: Pair = { ...live && wanted === latest ? live : found, from: { pair: { ...pair, from: undefined }, arrive: left } };
      setPinned(opened);
    };
  }
  const version = snapshot.repository?.graphVersion;
  if (!pair || !version || !key) return <section className="kdg-branch-review kdg-review" aria-label="Branch review"
    onKeyDown={event => {
      if (event.key !== "Escape" || event.defaultPrevented || event.nativeEvent.isComposing) return;
      event.stopPropagation();
      back();
    }}>
    <header className="kdg-stream-bar">{header}</header>
    <p className="kdg-stream-empty" role="status">{baseStatus(branch)}</p>
    {branch.failure && <div className="kdg-stream-empty"><Button size="sm" onClick={graph.branch.retry}>Retry</Button></div>}
  </section>;
  return <ReviewPair key={JSON.stringify([key, checkout, snapshot.scope, reload])} reading={memory.reading(key)}
    notifications={memory.notifications} checkout={checkout} comparison={key} choice={pair.choice} branch={pair.ref} recorded={pair.recorded}
    scope={snapshot.scope} version={version} git={git} invalidate={invalidate} panes={panes} teams={teams} changes={changes}
    comparisonLabel={pair.label + " → " + pair.branch} previousComparison={previousComparison}
    copy={copy} back={back} header={header} openRound={openRound} restart={() => setReload(value => value + 1)} />;
}

function ReviewPair({ reading, notifications, checkout, comparison, choice, branch, recorded, scope, version, git, invalidate, panes, teams, changes, comparisonLabel, previousComparison, copy, back, header, openRound, restart }: {
  reading: Reading; notifications: ReviewNotificationMemory; checkout: string; comparison: string; choice: BranchComparison; branch: GitName | null; recorded?: ReviewRound;
  scope: string; version: string; git: Props["git"]; invalidate: Props["invalidate"];
  panes: PaneSnapshot[]; teams?: TeamSnapshot[]; changes?: AssignmentChanges; comparisonLabel: string; copy: CopyReviewText; back(): void; header: ReactNode; restart(): void;
  previousComparison: boolean;
  openRound: ComponentProps<typeof BranchReviewStream>["openRound"];
}) {
  const [files] = useState(() => {
    const source = recorded && recordedRound(git, recorded);
    return createBranchReviewFiles(source?.git ?? git, scope, version, choice, invalidate, source?.round);
  });
  const [assignmentChanges] = useState(() => changes ?? new AssignmentChanges());
  // What is being written here is private, and no business of a recorded round.
  const [inputs] = useState(() => recorded ? new BranchReviewInputs() : reading.inputs);
  const [model] = useState(() => createBranchReview(
    files, comparison, inputs, reading.view.current, reading.attempts, checkout, assignmentChanges, notifications,
  ));
  const [discussions] = useState(() => createBranchDiscussions(
    files.reviewAccess, { kind: "branch", head: choice.right, branch, base: choice.base }, assignmentChanges,
  ));
  const fileList = useSyncExternalStore(files.subscribe, files.getSnapshot);
  const review = useSyncExternalStore(model.subscribe, model.getSnapshot);
  useLayoutEffect(() => {
    const stopReview = model.start();
    const stopFiles = files.start();
    const stopDiscussions = discussions.start();
    const { arrive } = reading.view;
    if (arrive) discussions.bring?.(arrive.key, arrive.item);
    return () => { stopReview(); stopFiles(); stopDiscussions(); };
  }, [files, model, discussions, reading]);
  useLayoutEffect(() => { void model.refresh(files.readVersion(version)); }, [files, model, version]);
  // What was published from here, or found published by others.
  const { roots, receiptId } = review;
  useLayoutEffect(() => { void discussions.refresh(); }, [discussions, version, roots, receiptId]);
  const failure = fileList.failure;
  // The stream groups its notes again when this changes.
  const related = useCallback((input: BranchInput) => input.checkout === checkout, [checkout]);
  useLayoutEffect(() => {
    if (failure === "revoked" || failure === "changed" || failure === "notCheckout") {
      model.comparisonLost();
      discussions.comparisonLost();
    }
  }, [failure, model, discussions]);
  return <BranchReviewStream comparison={comparison} files={files} model={model} inputs={inputs} discussions={discussions}
    related={related}
    view={reading.view} panes={panes} teams={teams} changes={assignmentChanges} comparisonLabel={comparisonLabel} previousComparison={previousComparison} copy={copy} restart={restart}
    nextRound={review.snapshot && review.current && <NextReviewRound snapshot={review.snapshot} current={review.current} requestVersion={version}
      request={(snapshot, action) => files.review(undefined, snapshot, action)}
      disabled={!review.ready || review.loading || !!review.publication || !!failure}
      onPresented={current => void model.select(current)} onNewReview={() => void model.select()} />}
    back={back} header={header} openRound={openRound} />;
}
