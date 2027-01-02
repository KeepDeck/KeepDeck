import { useLayoutEffect, useRef, useState, type ReactNode } from "react";
import type { PaneSnapshot, ReviewDraft, ReviewThread } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit";
import {
  BranchEditor, BranchPost, SavedBranchDraft, reviewLineLabel, type CopyReviewText,
} from "./BranchReviewNotes";
import { ReviewThreadActions, threadStatus } from "./ReviewThreadActions";
import { gitName } from "./names";
import { sameRound, type BranchInput, type BranchReviewModel } from "./branchReviewModel";
import type { DeleteComment } from "./branchReviewThreads";

type Props = {
  model: BranchReviewModel;
  inputs: readonly BranchInput[];
  focusInput?: string;
  panes: PaneSnapshot[];
  copy: CopyReviewText;
  remove?: DeleteComment;
  assign(reviewUid: string, origin: string): ReactNode;
  ask(thread: ReviewThread): ReactNode;
};

function originalLocation(thread: ReviewThread) {
  const anchor = thread.root.revision.anchor;
  if (!anchor) return;
  const range = reviewLineLabel({ side: anchor.side, first: anchor.lines.start, end: anchor.lines.end });
  return <><bdi dir="ltr">{gitName(anchor.path)}</bdi> · {range}</>;
}

export function BranchReviewDiscussions({ model, inputs, panes, copy, remove, focusInput, assign, ask }: Props) {
  const state = model.getSnapshot();
  const opened = state.openThread;
  const heading = useRef<HTMLHeadingElement>(null);
  const threadId = opened?.thread.root.revision.threadId;
  useLayoutEffect(() => {
    if (!threadId || !focusInput) heading.current?.focus();
  }, [threadId, focusInput]);

  return <section className="kdg-stream-discussions" aria-label="Published discussions" aria-busy={state.loading}>
    <h2 ref={heading} tabIndex={-1}>{opened ? "Discussion" : "Published discussions"}</h2>
    {opened ? <>
      <Button size="sm" disabled={state.loading} onClick={() => void model.openThread()}>All discussions</Button>
      <Discussion key={threadId} model={model} inputs={inputs} focusInput={focusInput} panes={panes} copy={copy} remove={remove} assign={assign} ask={ask} />
    </> : <>
      {!state.loading && !state.roots.length && <p>No published discussions.</p>}
      {state.roots.map(root => {
        const { threadId, round, message } = root.revision;
        const thread = model.thread(threadId);
        if (!thread) return;
        return <article className="kdg-stream-discussion" key={threadId}>
          <div className="kdg-review-row">
            <strong>Round {round} · {threadStatus(thread)}</strong>
            <span>{originalLocation(thread)}</span>
          </div>
          <BranchPost post={thread.root} seats={state.seats} panes={panes} copy={copy} remove={remove} />
          <div className="kdg-review-row">
            <Button size="sm" disabled={state.loading} onClick={() => void model.openThread(thread)}>Open discussion</Button>
            {assign(message.reviewUid, "list/" + threadId)}
          </div>
        </article>;
      })}
      {state.next && <Button size="sm" disabled={state.loading} onClick={() => void model.moreThreads()}>More discussions</Button>}
    </>}
  </section>;
}

function Discussion({ model, inputs, panes, copy, remove, focusInput, assign, ask }: Props) {
  const editor = useRef<HTMLDivElement>(null);
  const [focus, setFocus] = useState(focusInput);
  const state = model.getSnapshot();
  const opened = state.openThread;
  useLayoutEffect(() => { setFocus(focusInput); }, [focusInput]);
  useLayoutEffect(() => {
    if (focus) editor.current?.querySelector("textarea")?.focus();
  }, [focus]);
  if (!opened) return null;
  const { thread, replies, next } = opened;
  const { threadId, anchor, round, message } = thread.root.revision;
  const editing = inputs.filter(input => input.threadId === threadId && model.inputHere(input));
  const edited = new Set(editing.map(input => input.edit?.message.messageId));
  const saved = state.drafts.filter(draft => draft.isReply && draft.threadId === threadId &&
    sameRound(state.current, { reviewUid: draft.message.reviewUid, number: draft.round }) && !edited.has(draft.message.messageId));
  const canWrite = model.canWrite();

  function compose(draft?: ReviewDraft) {
    const input = model.replyInput(thread, draft);
    if (input) setFocus(input.id);
  }

  return <article className="kdg-stream-discussion">
    <div className="kdg-review-row">
      <strong>Round {round} · {threadStatus(thread)}</strong>
      {assign(message.reviewUid, "discussion/" + threadId)}
      {ask(thread)}
    </div>
    {anchor && <div className="kdg-quote">
      <div>Original selection · {originalLocation(thread)}</div>
      <pre className="kd-selectable">{anchor.quote}</pre>
    </div>}
    <BranchPost post={thread.root} seats={state.seats} panes={panes} copy={copy} remove={remove} />
    {replies.map(post => <BranchPost key={post.revision.message.messageId} post={post}
      seats={state.seats} panes={panes} copy={copy} remove={remove} />)}
    {next && <Button size="sm" disabled={state.loading} onClick={() => void model.moreReplies()}>More replies</Button>}
    <div className="kdg-review-row">
      {!editing.some(input => !input.edit) &&
        <Button size="sm" disabled={!canWrite} onClick={() => compose()}>Reply</Button>}
      <ReviewThreadActions thread={thread} locked={!canWrite} submit={action => void model.submit(thread, action)} />
    </div>
    {saved.map(draft => <SavedBranchDraft key={draft.message.messageId} item={draft} copy={copy}
      enabled={canWrite} edit={() => compose(draft)} />)}
    {editing.map(input => <div key={input.id} ref={focus === input.id ? editor : undefined}>
      <BranchEditor input={input} model={model} copy={copy} done={() => setFocus(undefined)} />
    </div>)}
  </article>;
}
