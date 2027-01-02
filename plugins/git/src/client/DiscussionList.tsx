import { useLayoutEffect, useRef, type ReactNode } from "react";
import type { PaneSnapshot, ReviewRecipient } from "@keepdeck/plugin-api";
import { Button, Checkbox, Dropdown } from "@keepdeck/ui-kit";
import { BranchPost, reviewLineLabel, type CopyReviewText } from "./BranchReviewNotes";
import { authorName, reviewErrors } from "./ReviewPanel";
import { threadStatus } from "./ReviewThreadActions";
import type { BranchDiscussions, DiscussionListView, ListedThread, ReviewChoice } from "./discussionStore";
import { gitName } from "./names";
import type { ThreadKey } from "./branchReviewThreads";

type People = { seats: ReviewRecipient[]; panes: PaneSnapshot[] };
type Props = People & {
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
  actions(item: ListedThread): ReactNode;
  /** The answer being written in a thread, or the way to begin one. */
  answer(item: ListedThread): ReactNode;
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

function Place({ item: { thread, snapshot }, current }: { item: ListedThread; current?: string }) {
  const { anchor, round } = thread.root.revision;
  return <>
    {anchor ? <><bdi dir="ltr" title={gitName(anchor.path)}>{gitName(anchor.path)}</bdi>
      <small>{reviewLineLabel({ side: anchor.side, first: anchor.lines.start, end: anchor.lines.end })}</small></> : <strong>Whole review</strong>}
    {snapshot !== current && <small className="kdg-listed-version">Another version · Round {round}</small>}
  </>;
}

/** Published discussions of this branch and base, whichever review and
 * version they were started in. */
export function DiscussionList({ store, view, snapshot, copy, picked, last, pick, openThread, actions, answer, ...people }: Props) {
  const heading = useRef<HTMLHeadingElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const thread = picked && view.thread(picked);
  const reading = !!thread;
  const back = useRef(last);
  back.current = last;
  // Only when the panel opens or turns to the list or to another thread.
  useLayoutEffect(() => {
    const row = reading || !back.current ? undefined
      : [...list.current?.querySelectorAll<HTMLElement>("[data-listed]") ?? []].find(node => node.dataset.listed === back.current);
    (row ?? heading.current)?.focus();
  }, [reading, picked]);

  if (picked && thread) return <section className="kdg-stream-discussions" aria-label="Published discussions">
    <div className="kdg-review-row">
      <h2 ref={heading} tabIndex={-1}>Discussion</h2>
      <Button size="sm" onClick={() => pick()}>All discussions</Button>
    </div>
    <QuotedThread {...people} copy={copy} store={store} view={view} item={thread} snapshot={snapshot} actions={actions} answer={answer} />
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
      {items.map(item => {
        const { root } = item.thread;
        return <button key={item.key} type="button" className="kdg-listed" data-listed={item.key} onClick={() => {
          if (openThread(item.key)) return;
          pick(item.key);
          if (item.replies && !view.replies(item.key)?.rows.length) store.openReplies(item.key);
        }}>
          <span className="kdg-review-row"><Place item={item} current={snapshot} />
            <small className="kdg-listed-status">{threadStatus(item.thread)}</small></span>
          <span className="kdg-listed-text"><small>{authorName(root.author, people.seats, people.panes)} · </small>
            {root.revision.body.trimStart().slice(0, 300).split("\n", 1)[0]}</span>
          <small>Review #{item.review.number} · {item.replies ? counted(item.replies, "reply", "replies") : "No replies"}</small>
        </button>;
      })}
      {view.more && <Button size="sm" disabled={view.loading} onClick={() => void store.turn("more")}>More discussions</Button>}
    </div>
  </section>;
}

/** A thread with no line in the diff: its own lines stand as a quotation, and
 * nothing here points at the code of another version. */
function QuotedThread({ store, view, item, snapshot, copy, actions, answer, seats, panes }: People & Pick<Props, "store" | "view" | "snapshot" | "copy" | "actions" | "answer"> & { item: ListedThread }) {
  const picked = item.key;
  const replies = view.replies(picked);
  const { root } = item.thread;
  const { anchor } = root.revision;
  const shown = replies ? replies.first + replies.rows.length - 1 : 0;
  // No room beside what the diff shows: these replies can only be replaced.
  const load = (side: "earlier" | "later", count: number) => replies?.full === side
    ? press(`Go to ${side} replies`, () => store.openReplies(picked, side === "earlier" ? replies.first - 1 : shown + 1))
    : press(`Load ${side} replies · ${count}`, () => store.moreReplies(picked, side));
  const press = (text: string, read: () => void) => <Button size="sm" variant="ghost" onClick={() => { if (!replies?.reading) read(); }}>
    {replies?.reading ? "Loading replies…" : text}</Button>;
  return <article className="kdg-stream-discussion">
    <div className="kdg-review-row">
      <strong>Review #{item.review.number} · Round {root.revision.round} · {threadStatus(item.thread)}</strong>
    </div>
    {item.snapshot !== snapshot && <p>Started on another version of the code. The lines are quoted as they were.</p>}
    {anchor && <div className="kdg-quote">
      <div><bdi dir="ltr">{gitName(anchor.path)}</bdi> · {reviewLineLabel({ side: anchor.side, first: anchor.lines.start, end: anchor.lines.end })}</div>
      <pre className="kd-selectable">{anchor.quote}</pre>
    </div>}
    <BranchPost post={root} seats={seats} panes={panes} copy={copy} />
    <div className="kdg-review-row">{actions(item)}</div>
    {replies?.rows.length ? <>
      {replies.first > 1 && load("earlier", replies.first - 1)}
      {replies.rows.map(post => <BranchPost key={post.revision.message.messageId} post={post} seats={seats} panes={panes} copy={copy} />)}
      {replies.more && load("later", Math.max(item.replies - shown, 1))}
    </> : item.replies > 0 && press("Load replies", () => store.openReplies(picked))}
    {replies?.failure && !replies.reading && <span role="alert">{reviewErrors[replies.failure]}</span>}
    {answer(item)}
  </article>;
}
