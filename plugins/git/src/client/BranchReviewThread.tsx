import { Fragment, memo, useLayoutEffect, useRef, type ReactNode } from "react";
import type { PaneSnapshot, ReviewRecipient } from "@keepdeck/plugin-api";
import { Button, DisclosureChevron } from "@keepdeck/ui-kit";
import { BranchEditor, BranchPost, type CopyReviewText } from "./BranchReviewNotes";
import { reviewErrors } from "./ReviewPanel";
import { threadStatus } from "./ReviewThreadActions";
import { sameRound, type BranchReplyInput, type BranchReviewModel } from "./branchReviewModel";
import { lastReplyOf, type DeleteComment, type DiscussedThread, type ThreadLayout, type ThreadReplies } from "./branchReviewThreads";
import { repliesLayout } from "./useHeldReply";

type People = { seats: ReviewRecipient[]; panes: PaneSnapshot[]; copy: CopyReviewText; remove?: DeleteComment };

function counted(count: number, one: string, many: string) {
  return count + " " + (count === 1 ? one : many);
}

/** Apart from the controls around it, so that a key pressed in the reply or
 * a scroll of the diff renders none of the messages again. */
const Replies = memo(function Replies({ rows, first, total, seen, seats, panes, copy, remove }: Pick<ThreadReplies, "rows" | "first"> & People & {
  total: number; seen: number;
}) {
  return rows.map((post, index) => {
    const number = first + index;
    return <Fragment key={post.revision.message.messageId}>
      {number === seen + 1 && <div className="kdg-thread-new">{counted(total - seen, "new reply", "new replies")}</div>}
      <article className="kdg-thread-reply" tabIndex={-1} data-reply={number} aria-label={`Reply ${number} of ${total}`}>
        <BranchPost post={post} seats={seats} panes={panes} copy={copy} remove={remove} />
      </article>
    </Fragment>;
  });
});

/** The answer being written in a thread, under its line or beside its
 * quotation. */
export function ThreadAnswer({ input, review, model, copy, focusInput, focused, posted }: {
  input: BranchReplyInput;
  review: DiscussedThread["review"];
  model: BranchReviewModel;
  copy: CopyReviewText;
  /** Asks for the field's focus once: `focused` takes the request back, or
   * the row would take the focus again on coming back into the list. */
  focusInput: boolean;
  focused(): void;
  posted(): void;
}) {
  const editor = useRef<HTMLDivElement>(null);
  const request = useRef(focused);
  request.current = focused;
  useLayoutEffect(() => {
    const node = editor.current;
    if (!focusInput || !node) return;
    node.querySelector("textarea")?.focus({ preventScroll: true });
    node.scrollIntoView({ block: "nearest" });
    request.current();
  }, [focusInput]);
  return <div ref={editor} data-answer>
    {!sameRound(input.round, review.current) && <div role="alert">This review has moved to round {review.current.number}. {" "}
      {input.posting ? `It isn’t known whether your reply was posted in round ${input.round.number}. Try again to find out. It will not go to the new round.`
        : "Your reply was not sent and is kept here."}</div>}
    <BranchEditor input={input} model={model} copy={copy} done={() => {}} post={{ latest: review.current, done: posted }} />
  </div>;
}

/** The replies of a thread that are read, and the ways to the others. Under a
 * line and beside a quotation it is marked alike, for the one hold on it. */
export function ThreadRun({ total, replies, seen, layout, room, keepLayout, load, ...people }: People & {
  /** The number of the last reply, deleted or not. */
  total: number;
  replies?: ThreadReplies;
  seen: number;
  layout?: ThreadLayout;
  /** Keep the height it had: not all that was in view is read again. */
  room?: boolean;
  keepLayout(layout: ThreadLayout): void;
  load(where: "open" | "earlier" | "later"): void;
}) {
  const list = useRef<HTMLDivElement>(null);
  const loaded = !!replies?.rows.length;
  const last = replies ? replies.first + replies.rows.length - 1 : 0;
  const remember = useRef(keepLayout);
  remember.current = keepLayout;
  useLayoutEffect(() => {
    const node = list.current;
    if (!loaded || !node) return;
    // The list lets the row go. Its replies may be let go after it.
    return () => {
      const layout = node.isConnected && repliesLayout(node);
      if (layout) remember.current(layout);
    };
  }, [loaded]);

  function loading(where: "open" | "earlier" | "later", text: string) {
    // Stays enabled while it reads, or the keyboard would lose its place.
    return <Button size="sm" variant="ghost" data-thread-load={where} onClick={() => { if (!replies?.reading) load(where); }}>
      {replies?.reading ? "Loading replies…" : text}
    </Button>;
  }
  // No room beside those in view: the others can only come in their place.
  const beside = (where: "earlier" | "later", count: number) =>
    loading(where, replies?.full === where ? `Go to ${where} replies` : `Load ${where} replies · ${count}`);

  return <div ref={list} className="kdg-thread-replies" data-replies={loaded ? "" : "away"}
    style={loaded && !room ? undefined : { minHeight: layout?.height }}>
    {replies && loaded ? <>
      {replies.first > 1 && beside("earlier", replies.first - 1)}
      <Replies rows={replies.rows} first={replies.first} total={Math.max(total, last)} seen={seen} {...people} />
      {replies.more && beside("later", Math.max(total - last, 1))}
    </> : loading("open", "Load replies")}
    {replies?.failure && !replies.reading && <span role="alert">{reviewErrors[replies.failure]}</span>}
  </div>;
}

/** A published thread under its line: the first comment, and once opened
 * its replies and the answer being written. All of it is one row of the
 * diff, so reading more of it lays out no file again. */
export function BranchReviewThread({ item, replies, open, seen, input, focusInput, focused, layout, room, keepLayout, canReadEnd, model, toggle, load, go, reply, posted,
  steps, children, ...people }: People & {
  item: DiscussedThread;
  replies?: ThreadReplies;
  open: boolean;
  seen: number;
  input?: BranchReplyInput;
  focusInput: boolean;
  focused(): void;
  layout?: ThreadLayout;
  room?: boolean;
  keepLayout(layout: ThreadLayout): void;
  /** The end can be read without what stands before it. */
  canReadEnd: boolean;
  model: BranchReviewModel;
  toggle(): void;
  load(where: "open" | "earlier" | "later"): void;
  go(where: "code" | "first" | "latest"): void;
  reply(): void;
  posted(): void;
  steps: ReactNode;
  children?: ReactNode;
}) {
  const { thread, review } = item;
  const total = lastReplyOf(item);
  const loaded = !!replies?.rows.length;
  const status = threadStatus(thread);
  const fresh = total - seen;
  const label = counted(item.replies, "reply", "replies");
  const answer = !model.recorded && !input && thread.status !== "closed" &&
    <Button size="sm" disabled={!model.canReply()} onClick={reply}>Reply</Button>;

  return <article className="kdg-stream-note kdg-thread" tabIndex={-1} data-note-focus
    aria-label={`Discussion in review #${review.number}, ${status}`}>
    <div className={open ? "kdg-review-row kdg-thread-head" : "kdg-review-row"}>
      {total > 0 || input ? <Button size="sm" variant="ghost" expanded={open} label={(open ? "Hide " : "Show ") + label} onClick={toggle}>
        <DisclosureChevron open={open} /> {label}</Button> : <span>No replies</span>}
      <strong>{status}</strong>
      {fresh > 0 && <strong className="kdg-thread-new">{fresh} new</strong>}
      {input && !open && <strong>Unsent reply</strong>}
      <span className="kdg-thread-source">Review #{review.number} · Round {thread.root.revision.round}</span>
      {open && loaded && <span className="kdg-thread-travel">
        <Button size="sm" variant="ghost" label="Back to code" onClick={() => go("code")}>Code</Button>
        <Button size="sm" variant="ghost" label="First message" onClick={() => go("first")}>First</Button>
        {(!replies.more || canReadEnd) && <Button size="sm" variant="ghost" label="Latest reply" onClick={() => go("latest")}>Latest</Button>}
      </span>}
      {answer}
      {children}
    </div>
    <BranchPost post={thread.root} seats={people.seats} panes={people.panes} copy={people.copy} remove={people.remove} />
    {steps}
    {open && <>
      {total > 0 && <ThreadRun total={total} replies={replies} seen={seen} layout={layout} room={room} keepLayout={keepLayout} load={load} {...people} />}
      {input ? <ThreadAnswer input={input} review={review} model={model} copy={people.copy}
        focusInput={focusInput} focused={focused} posted={posted} /> : loaded && answer}
    </>}
  </article>;
}
