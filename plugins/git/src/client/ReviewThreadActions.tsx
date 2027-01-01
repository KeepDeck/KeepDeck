import { useState } from "react";
import type { ReviewThread, ReviewTransition } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit";

export const threadStatus: Record<ReviewThread["status"], string> = {
  open: "Open", ready: "Ready for review", closed: "Closed",
};

export function ReviewThreadActions({ thread, locked, submit }: {
  thread: ReviewThread;
  locked: boolean;
  submit(action: ReviewTransition): void;
}) {
  const [reason, setReason] = useState("");
  return <>
    {thread.canMarkReady && <Button size="sm" disabled={locked} onClick={() => submit({ kind: "ready" })}>Ready for review</Button>}
    {thread.canReopen && <Button size="sm" disabled={locked} onClick={() => submit({ kind: "reopen" })}>Reopen</Button>}
    {thread.canDecide && <>
      <Button size="sm" disabled={locked} onClick={() => submit({ kind: "accept" })}>Accept</Button>
      <input aria-label="Reason for return" placeholder="Reason for return" value={reason} onChange={event => setReason(event.target.value)} />
      <Button size="sm" disabled={locked || !reason.trim()}
        onClick={() => submit({ kind: "return", explanation: reason })}>Request changes</Button>
    </>}
  </>;
}
