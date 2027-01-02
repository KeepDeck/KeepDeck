import { useState } from "react";
import type { ReviewThread, ReviewTransition } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit";

const closedWith = { resolved: "Closed without checking a fix", accepted: "Closed, fix accepted" };

export function threadStatus({ status, closure }: Pick<ReviewThread, "status" | "closure">) {
  if (status === "closed") return closure ? closedWith[closure] : "Closed";
  return status === "ready" ? "Ready for review" : "Open";
}

export const threadStep: Record<ReviewTransition["kind"], string> = {
  ready: "Marked ready for review", accept: "Accepted the fix", return: "Requested changes",
  resolve: closedWith.resolved, reopen: "Reopened",
};

type Props = {
  thread: ReviewThread;
  locked: boolean;
  submit(action: ReviewTransition): void;
};

/** Closing a thread without judging a fix, and opening it again. Neither needs
 * the code in front of the author, so these also stand beside the line. */
export function ReviewThreadClosing({ thread, locked, submit }: Props) {
  if (!thread.canResolve && !thread.canReopen) return null;
  return thread.canResolve
    ? <Button size="sm" className="kdg-thread-closing" label="Resolve thread" title="Close without checking a fix"
        disabled={locked} onClick={() => submit({ kind: "resolve" })}>Resolve thread</Button>
    : <Button size="sm" className="kdg-thread-closing" disabled={locked} onClick={() => submit({ kind: "reopen" })}>Reopen</Button>;
}

export function ReviewThreadActions({ thread, locked, submit, kept = "", keep }: Props & {
  /** A reason already begun, for a place that may be taken off the page. */
  kept?: string;
  keep?(reason: string): void;
}) {
  const [reason, setReason] = useState(kept);
  return <>
    {thread.canMarkReady && <Button size="sm" disabled={locked} onClick={() => submit({ kind: "ready" })}>Ready for review</Button>}
    {thread.canDecide && <>
      <Button size="sm" disabled={locked} onClick={() => submit({ kind: "accept" })}>Accept</Button>
      <input aria-label="Reason for return" placeholder="Reason for return" value={reason} onChange={event => {
        setReason(event.target.value);
        keep?.(event.target.value);
      }} />
      <Button size="sm" disabled={locked || !reason.trim()}
        onClick={() => submit({ kind: "return", explanation: reason })}>Request changes</Button>
    </>}
    <ReviewThreadClosing thread={thread} locked={locked} submit={submit} />
  </>;
}
