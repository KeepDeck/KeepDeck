import type { ReactNode, Ref } from "react";
import type { PaneSnapshot, ReviewRecipient } from "@keepdeck/plugin-api";
import { Button, DisclosureChevron } from "@keepdeck/ui-kit";
import { BranchPost, type CopyReviewText } from "./BranchReviewNotes";
import { reviewErrors } from "./ReviewPanel";
import { threadStatus } from "./ReviewThreadActions";
import type { DiscussedThread, ThreadPart, ThreadReplies } from "./branchReviewThreadRows";

function counted(count: number, one: string, many: string) {
  return count + " " + (count === 1 ? one : many);
}

function ThreadState({ item: { thread, replies, review }, fresh, open, toggle }: {
  item: DiscussedThread; fresh: number; open: boolean; toggle(): void;
}) {
  const label = counted(replies, "reply", "replies");
  return <>
    {replies ? <Button size="sm" variant="ghost" expanded={open} onClick={toggle}
      label={(open ? "Hide " : "Show ") + label}><DisclosureChevron open={open} /> {label}</Button>
      : <span>No replies</span>}
    <strong>{threadStatus(thread)}</strong>
    {fresh > 0 && <strong className="kdg-thread-new">{fresh} new</strong>}
    <span className="kdg-thread-source">Review #{review.number} · Round {thread.root.revision.round}</span>
  </>;
}

type Head = { item: DiscussedThread; fresh: number; open: boolean; toggle(): void };

export function ThreadHead({ children, seats, panes, copy, ...state }: Head & {
  seats: ReviewRecipient[]; panes: PaneSnapshot[]; copy: CopyReviewText; children?: ReactNode;
}) {
  const { item: { thread, review } } = state;
  return <article className="kdg-stream-note" tabIndex={-1} data-note-focus
    aria-label={`Discussion in review #${review.number}, ${threadStatus(thread)}`}>
    <div className="kdg-review-row"><ThreadState {...state} />{children}</div>
    <BranchPost post={thread.root} seats={seats} panes={panes} copy={copy} />
  </article>;
}

/** Stands at the top of the list while the replies of a thread scroll past,
 * so that a long one can be folded or left from the middle. */
export function ThreadPin({ code, first, latest, pin, ...state }: Head & {
  pin: Ref<HTMLDivElement>; code(): void; first(): void; latest?(): void;
}) {
  return <div className="kdg-thread-pin">
    <div ref={pin} className="kdg-review-row" role="group" aria-label="Discussion being read">
      <ThreadState {...state} />
      <span className="kdg-thread-travel">
        <Button size="sm" variant="ghost" onClick={code}>Back to code</Button>
        <Button size="sm" variant="ghost" label="First message" onClick={first}>First</Button>
        {latest && <Button size="sm" variant="ghost" label="Latest reply" onClick={latest}>Latest</Button>}
      </span>
    </div>
  </div>;
}

export function ThreadPartRow({ part, total, replies, seats, panes, copy, load, code, children }: {
  part: ThreadPart; total: number; replies?: ThreadReplies; seats: ReviewRecipient[]; panes: PaneSnapshot[]; copy: CopyReviewText;
  load(where: "first" | "earlier" | "later"): void; code(): void; children?: ReactNode;
}) {
  if (part.kind === "reply") return <article className="kdg-stream-note kdg-thread-part" tabIndex={-1} data-note-focus
    aria-label={`Reply ${part.number} of ${total}`}>
    <BranchPost post={part.post} seats={seats} panes={panes} copy={copy} />
  </article>;
  if (part.kind === "new") return <div className="kdg-thread-part kdg-thread-divider">{counted(part.count, "new reply", "new replies")}</div>;
  if (part.kind === "foot") return <div className="kdg-stream-note kdg-thread-part kdg-review-row">
    {children}<Button size="sm" variant="ghost" onClick={code}>Back to code</Button>
  </div>;
  const where = part.kind === "waiting" ? "first" : part.kind;
  const label = part.kind === "waiting" ? "Load replies" : `Load ${part.kind} replies · ${part.count}`;
  return <div className="kdg-thread-part kdg-thread-load" style={part.kind === "waiting" ? { minHeight: part.height } : undefined}>
    {/* Stays enabled while it reads, or the keyboard would lose its place. */}
    <Button size="sm" variant="ghost" data-thread-load={part.key} onClick={() => { if (!replies?.reading) load(where); }}>
      {replies?.reading ? "Loading replies…" : label}
    </Button>
    {replies?.failure && !replies.reading && <span role="alert">{reviewErrors[replies.failure]}</span>}
  </div>;
}
