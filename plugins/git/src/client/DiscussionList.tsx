import { useLayoutEffect, useRef, type ReactNode, type RefObject } from "react";
import type { PaneSnapshot, ReviewRecipient } from "@keepdeck/plugin-api";
import { Button, Checkbox, Dropdown } from "@keepdeck/ui-kit";
import { BranchPost, commentDeleted, reviewLineLabel, type CopyReviewText } from "./BranchReviewNotes";
import { authorName, reviewErrors } from "./ReviewPanel";
import { threadStatus } from "./ReviewThreadActions";
import type { BranchDiscussions, DiscussionListView, ListedThread, ReadThread, ReviewChoice } from "./discussionStore";
import { gitName } from "./names";
import { ThreadRun } from "./BranchReviewThread";
import { lastReplyOf, type DeleteComment, type ThreadKey, type ThreadLayout } from "./branchReviewThreads";

type People = { seats: ReviewRecipient[]; panes: PaneSnapshot[]; remove?: DeleteComment };
/** What holds the thread read here in its place, as in the diff. */
type Quotation = {
  panel: RefObject<HTMLElement | null>;
  onScroll(): void;
  layout?: ThreadLayout;
  room?: boolean;
  keepLayout(key: ThreadKey, layout: ThreadLayout): void;
  load(key: ThreadKey, where: "open" | "earlier" | "later"): void;
};
type Props = People & {
  quotation: Quotation;
  store: BranchDiscussions;
  view: DiscussionListView;
  /** The comparison in the diff. */
  snapshot?: string;
  copy: CopyReviewText;
  /** The thread read here, because the diff has no line for it. */
  picked?: ThreadKey;
  /** The one a person came back from. */
  last?: ThreadKey;
  pick(key?: ThreadKey): void;
  /** Show a thread under its line. False when there is none. */
  openThread(key: ThreadKey): boolean;
  /** The steps that may be taken in a thread. Nothing here knows the rights. */
  actions(item: ReadThread): ReactNode;
  /** The answer being written in a thread, or the way to begin one. */
  answer(item: ReadThread): ReactNode;
};

const unrecorded = "unrecorded";

function counted(count: number, one: string, many: string) {
  return `${count} ${count === 1 ? one : many}`;
}

/** What tells one review from another before it is opened. */
export function reviewChoiceLabel({ number, round, author, open, snapshot, commit }: ReviewChoice, current: string | undefined, people: People) {
  const version = snapshot === current ? "this version" : commit ? commit.slice(0, 8) : "branch not recorded";
  return `Review #${number} · Round ${round} · ${authorName(author, people.seats, people.panes)} · ${open} open · ${version}`;
}

function Place({ item: { span, round, snapshot }, current }: { item: ListedThread; current?: string }) {
  return <>
    {span ? <><bdi dir="ltr" title={gitName(span.path)}>{gitName(span.path)}</bdi>
      <small>{reviewLineLabel({ side: span.side, first: span.lines.start, end: span.lines.end })}</small></> : <strong>Whole review</strong>}
    {snapshot !== current && <small className="kdg-listed-version">Another version · Round {round}</small>}
  </>;
}

/** The first line of a comment, which shows when there is more of it. */
function preview({ preview, cut, deleted }: ListedThread) {
  if (deleted) return commentDeleted;
  const [line, ...others] = preview.split("\n");
  return cut && !others.length ? line + "…" : line;
}

/** Published discussions of this branch and base, whichever review and
 * version they were started in. */
export function DiscussionList({ store, view, snapshot, copy, picked, last, pick, openThread, actions, answer, quotation, ...people }: Props) {
  const heading = useRef<HTMLHeadingElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const thread = picked && view.thread(picked);
  const reading = picked !== undefined;
  const back = useRef(last);
  back.current = last;
  // Only when the panel opens or turns to the list or to another thread.
  useLayoutEffect(() => {
    const row = reading || !back.current ? undefined
      : [...list.current?.querySelectorAll<HTMLElement>("[data-listed]") ?? []].find(node => node.dataset.listed === back.current);
    if (row) row.focus();
    else heading.current?.focus({ preventScroll: true });
  }, [reading, picked]);

  const { panel, onScroll, ...quoting } = quotation;
  if (picked) return <section ref={panel} onScroll={onScroll} className="kdg-stream-discussions" aria-label="Published discussions">
    <div className="kdg-review-row">
      <h2 ref={heading} tabIndex={-1}>Discussion</h2>
      <Button size="sm" onClick={() => pick()}>All discussions</Button>
    </div>
    {thread ? <QuotedThread key={picked} {...people} {...quoting} copy={copy} view={view} item={thread} snapshot={snapshot} actions={actions} answer={answer} />
      : view.unread(picked) ? <div className="kdg-review-row"><span role="alert">Couldn’t read this discussion.</span>
        <Button size="sm" onClick={() => store.retryThreads?.()}>Retry</Button></div>
      : <p role="status">Reading discussion…</p>}
  </section>;

  const { filter, items, reviews } = view;
  const chosen = filter.review === unrecorded ? unrecorded : filter.review?.reviewUid ?? "";
  const branch = reviews?.branch.items ?? [];
  const loose = reviews?.unrecorded.items ?? [];
  const known = [...branch, ...loose];
  const held = typeof filter.review === "object" && !known.some(item => item.reviewUid === chosen) ? [filter.review] : [];
  const options = [
    { value: "", label: "All reviews of this branch", current: "All reviews" },
    ...[...held, ...branch].map(item => ({ value: item.reviewUid, label: reviewChoiceLabel(item, snapshot, people), current: `Review #${item.number}` })),
    ...(loose.length ? [{ value: unrecorded, label: "All reviews without a recorded branch", current: "No recorded branch" }] : []),
    ...loose.map(item => ({ value: item.reviewUid, label: reviewChoiceLabel(item, snapshot, people), current: `Review #${item.number}` })),
  ];
  const showLoose = () => store.setFilter({ ...filter, review: unrecorded });

  return <section className="kdg-stream-discussions" aria-label="Published discussions" aria-busy={view.loading}>
    <div className="kdg-review-row">
      <h2 ref={heading} tabIndex={-1}>Discussions</h2>
      {(known.length > 1 || loose.length > 0 || chosen) && <Dropdown size="sm" ariaLabel="Review" options={options} value={chosen}
        onChange={value => store.setFilter({ ...filter,
          review: value === unrecorded ? unrecorded : [...held, ...known].find(item => item.reviewUid === value) })} />}
      <label><Checkbox checked={filter.openOnly} onChange={() => store.setFilter({ ...filter, openOnly: !filter.openOnly })} /> Open only</label>
      {reviews?.branch.more && <Button size="sm" variant="ghost" onClick={() => void store.moreReviews("branch")}>More reviews</Button>}
      {reviews?.unrecorded.more && <Button size="sm" variant="ghost" onClick={() => void store.moreReviews("unrecorded")}>More reviews without a branch</Button>}
      <span role="status">{view.loading ? "Reading discussions…" : ""}</span>
    </div>
    {view.failure && <div className="kdg-review-row"><span role="alert">{reviewErrors[view.failure]}</span>
      <Button size="sm" onClick={() => void store.refresh()}>Try again</Button></div>}
    {view.read && !items.length && !view.loading && <p>{filter.openOnly ? "No open discussions. Clear Open only to see closed ones."
      : filter.review ? "No published discussions here." : "No published discussions for this branch and base."}</p>}
    {!filter.review && !!view.unrecorded && <div className="kdg-review-row">
      {counted(view.unrecorded, "open discussion is", "open discussions are")} in reviews that never recorded their branch.
      <Button size="sm" onClick={showLoose}>Show them</Button>
    </div>}
    <div ref={list}>
      {view.newer && <Button size="sm" disabled={view.loading} onClick={() => void store.turn("newer")}>Newer discussions</Button>}
      {items.map(item => <button key={item.key} type="button" className="kdg-listed" data-listed={item.key} onClick={() => {
        if (openThread(item.key)) return;
        pick(item.key);
        if (lastReplyOf(item) > 0 && !view.replies(item.key)?.rows.length) store.openReplies(item.key);
      }}>
        <span className="kdg-review-row"><Place item={item} current={snapshot} />
          <small className="kdg-listed-status">{threadStatus(item)}</small></span>
        <span className="kdg-listed-text"><small>{authorName(item.author, people.seats, people.panes)} · </small>
          {preview(item)}</span>
        <small>Review #{item.review.number} · {item.replies ? counted(item.replies, "reply", "replies") : "No replies"}</small>
      </button>)}
      {view.more && <Button size="sm" disabled={view.loading} onClick={() => void store.turn("more")}>More discussions</Button>}
    </div>
  </section>;
}

/** A thread with no line in the diff: its own lines stand as a quotation, and
 * nothing here points at the code of another version. */
function QuotedThread({ view, item, snapshot, copy, actions, answer, layout, room, keepLayout, load, seats, panes, remove }: People & Omit<Quotation, "panel" | "onScroll"> &
  Pick<Props, "view" | "snapshot" | "copy" | "actions" | "answer"> & { item: ReadThread }) {
  const picked = item.key;
  const replies = view.replies(picked);
  const { root } = item.thread;
  const { anchor } = root.revision;
  return <article className="kdg-stream-discussion" data-thread={picked}>
    <div className="kdg-review-row">
      <strong>Review #{item.review.number} · Round {root.revision.round} · {threadStatus(item.thread)}</strong>
    </div>
    {item.snapshot !== snapshot && <p>Started on another version of the code. The lines are quoted as they were.</p>}
    {anchor && <div className="kdg-quote">
      <div><bdi dir="ltr">{gitName(anchor.path)}</bdi> · {reviewLineLabel({ side: anchor.side, first: anchor.lines.start, end: anchor.lines.end })}</div>
      <pre className="kd-selectable">{anchor.quote}</pre>
    </div>}
    <BranchPost post={root} seats={seats} panes={panes} copy={copy} remove={remove} />
    <div className="kdg-review-row">{actions(item)}</div>
    {lastReplyOf(item) > 0 && <ThreadRun total={lastReplyOf(item)} replies={replies} seen={Infinity} layout={layout} room={room}
      keepLayout={layout => keepLayout(picked, layout)} load={where => load(picked, where)} seats={seats} panes={panes} copy={copy} remove={remove} />}
    {answer(item)}
  </article>;
}
