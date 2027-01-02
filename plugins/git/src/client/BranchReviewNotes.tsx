import { useCallback, useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import type { GitReviewFailure, ReviewDraft, ReviewPost, ReviewRecipient, ReviewRound, ReviewThread, PaneSnapshot } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit";
import { Markdown } from "@keepdeck/ui-kit/Markdown";
import { MarkdownEditor } from "@keepdeck/ui-kit/MarkdownEditor";
import { authorName, reviewErrors } from "./ReviewPanel";
import { threadStatus } from "./ReviewThreadActions";
import type { DeleteComment } from "./branchReviewThreads";
import { gitName } from "./names";
import { transferThread, type BranchInput, type BranchReviewModel, type ReviewLocation, type TransferDestination, type TransferSource } from "./branchReviewModel";

export function reviewLineLabel({ side, first, end }: Omit<ReviewLocation, "file">) {
  return (side === "before" ? "Before " : "After ") + (first + 1 === end ? end : (first + 1) + "–" + end);
}

export function reviewInputLabel(input: BranchInput) {
  return input.location ? reviewLineLabel(input.location) : "Reply";
}

export function originalDraftLabel(item: ReviewDraft) {
  const { anchor } = item;
  return anchor ? `${gitName(anchor.path)} · ${reviewLineLabel({
    side: anchor.side, first: anchor.lines.start, end: anchor.lines.end,
  })}` : "Discussion";
}

export function ConfirmDraftDiscard({ item, model, disabled }: {
  item: ReviewDraft; model: BranchReviewModel; disabled: boolean;
}) {
  const [confirm, setConfirm] = useState(false);
  if (!model.canDiscardDraft) return null;
  return confirm ? <div className="kdg-review-row" role="group" aria-label="Discard saved draft?">
    <span>Discard this saved draft?</span>
    <Button size="sm" disabled={disabled} onClick={() => void model.discardDraft(item)}>Confirm discard</Button>
    <Button size="sm" variant="ghost" disabled={model.getSnapshot().loading} onClick={() => setConfirm(false)}>Cancel</Button>
  </div> : <Button size="sm" variant="ghost" disabled={disabled} onClick={() => setConfirm(true)}>
    Discard saved draft
  </Button>;
}

export function BranchDraftTransfer({ source, destination, thread, round, enabled, busy, cancel, confirm }: {
  source: TransferSource;
  destination?: TransferDestination;
  thread?: ReviewThread;
  round: number;
  enabled: boolean;
  busy: boolean;
  cancel(): void;
  confirm(): void;
}) {
  const draft = source.kind === "saved" ? source.draft : undefined;
  const input = source.kind === "input" ? source.input : undefined;
  const reply = !!transferThread(source);
  const label = draft ? originalDraftLabel(draft) : input && `${input.path} · ${reviewInputLabel(input)}`;
  const quote = draft?.anchor?.quote ?? input?.quote;
  const selectedQuote = reply ? thread?.root.revision.anchor?.quote : destination?.quote;
  const preview = useRef<HTMLElement>(null);
  useLayoutEffect(() => { preview.current?.focus(); }, [source]);
  return <section ref={preview} tabIndex={-1} className="kdg-stream-status kdg-stream-transfer"
    aria-label="Transfer to the current round">
    <div><strong>Original · Round {draft?.round ?? input?.round?.number}</strong> · <bdi dir="ltr">{label}</bdi></div>
    {quote && <div className="kdg-quote"><pre className="kd-selectable">{quote}</pre></div>}
    <div><strong>Destination · Round {round}</strong> · {reply ? thread ? `Same discussion · ${threadStatus(thread)}`
      : busy ? "Loading discussion…" : "Discussion unavailable" : destination
      ? <bdi dir="ltr">{destination.path} · {reviewLineLabel(destination.location)}</bdi>
      : "Choose lines with the comment buttons. Shift-click to extend the selection."}</div>
    {thread && <div className="kd-selectable">{thread.root.deleted ? commentDeleted : thread.root.revision.body}</div>}
    {selectedQuote && (!reply || selectedQuote !== quote) && <div className="kdg-quote">
      <pre className="kd-selectable">{selectedQuote}</pre>
    </div>}
    <div className="kdg-review-row">
      <Button size="sm" variant="primary" disabled={!enabled || (reply ? !thread : !destination)} onClick={confirm}>
        {draft ? "Copy to current round" : "Move unsaved input"}
      </Button>
      <Button size="sm" variant="ghost" disabled={busy} onClick={cancel}>Cancel transfer</Button>
    </div>
  </section>;
}

export function InputStorageStatus({ input, model }: { input: BranchInput; model: BranchReviewModel }) {
  const status = input.storage;
  if (!status || status === "stored") return null;
  if (status === "writing" || status === "discarding") {
    return <span role="status">{status === "writing" ? "Saving privately…" : "Discarding input…"}</span>;
  }
  return <div className="kdg-review-row" role="alert">
    <span>{input.discardRequested ? "Couldn’t confirm the discard." : "Couldn’t update private recovery."} {reviewErrors[status]}</span>
    <Button size="sm" variant="ghost" disabled={model.getSnapshot().loading || model.pendingDraft(input.id)}
      onClick={() => void model.retryInput(input)}>{input.discardRequested ? "Retry discard" : "Retry recovery"}</Button>
  </div>;
}

export type CopyReviewText = (text: string) => Promise<void>;

export function ReviewText({ text, copy }: { text: string; copy: CopyReviewText }) {
  return <Markdown className="kd-md kd-selectable" text={text} mode="message"
    onCopyCode={copy} onOpenUrl={url => void copy(url)} />;
}

function rememberCaret(input: BranchInput, node: HTMLTextAreaElement) {
  input.caret = { start: node.selectionStart, end: node.selectionEnd, direction: node.selectionDirection };
}

export function BranchEditor({ input, model, copy, done, post }: {
  input: BranchInput; model: BranchReviewModel; copy: CopyReviewText; done(draft?: ReviewDraft): void;
  /** Publish the reply at once in place of saving a draft. */
  post?: { latest: ReviewRound; done(): void };
}) {
  const field = useRef<HTMLTextAreaElement>(null);
  const [body, setBody] = useState(input.body);
  const tooLong = new TextEncoder().encode(body).length > 64 * 1024;
  const state = model.getSnapshot();
  const pending = model.pendingDraft(input.id);
  const discarding = input.storage === "discarding";
  const file = input.location?.file;
  const subscribeFile = useCallback((listener: () => void) => file ? model.subscribeFile(file, listener) : () => {}, [file, model]);
  const canSave = useSyncExternalStore(subscribeFile, () => model.canSave(input));

  useLayoutEffect(() => {
    const node = field.current;
    if (!node) return;
    const caret = input.caret ?? { start: input.body.length, end: input.body.length, direction: "none" };
    node.setSelectionRange(caret.start, caret.end, caret.direction);
    const { ownerDocument } = node;
    // The list let the field go while it was written in. Nothing else took
    // the focus since.
    if (input.focused && ownerDocument.activeElement === ownerDocument.body) node.focus({ preventScroll: true });
    input.focused = false;
    return () => {
      input.focused = ownerDocument.activeElement === node;
      if (input.focused) rememberCaret(input, node);
    };
  }, [input]);

  const ready = (post ? model.canPost(input, post.latest) : canSave) && !!body.trim() && !tooLong;
  const sending = state.savingInput === input.id;
  const failure = post && state.draftFailure?.input.id === input.id ? state.draftFailure.error : undefined;
  function submit() {
    if (!ready) return;
    if (post) void model.post(input, post.latest)?.then(sent => { if (sent) post.done(); });
    else void model.save(input)?.then(draft => { if (draft) done(draft); });
  }

  return <fieldset className="kdg-compose kdg-stream-editor" onKeyDown={event => {
    if (!post || event.key !== "Enter" || !event.metaKey || event.nativeEvent.isComposing) return;
    event.preventDefault();
    if (!event.repeat) submit();
  }} onSelect={event => {
    if (event.target === field.current && field.current) rememberCaret(input, field.current);
  }}>
    <legend>{reviewInputLabel(input)} · {input.restored ? "Recovered unsaved input" : "Unsaved"}</legend>
    {input.storage === "stored" && <span>Stored privately</span>}
    <InputStorageStatus input={input} model={model} />
    {failure && <div role="alert">Couldn’t confirm the reply. {reviewErrors[failure]} Your text is kept.</div>}
    {tooLong && <div role="alert">Input is limited to 64 KiB.</div>}
    <fieldset disabled={pending || input.posting || sending || input.discardRequested}><MarkdownEditor field={field} label={input.edit ? "Edit draft" : input.threadId ? "Reply" : "Comment"}
      value={body} placeholder={post ? "Write a reply…" : "Write a private draft…"} preview={<ReviewText text={body} copy={copy} />}
      onChange={value => {
        if (field.current) rememberCaret(input, field.current);
        model.change(input, value);
        setBody(value);
      }} /></fieldset>
    <div className="kdg-review-row">
      <Button size="sm" variant="primary" disabled={!ready} onClick={submit}>
        {post ? sending ? "Posting…" : pending || input.posting ? "Try again" : "Post reply" : pending ? "Retry save" : input.edit ? "Save edit" : "Save draft"}</Button>
      <Button size="sm" variant="ghost" onClick={() => void copy(body)} disabled={!body}>Copy text</Button>
      <Button size="sm" variant="ghost" disabled={state.loading || pending || discarding}
        onClick={() => { void model.discard(input).then(discarded => { if (discarded) done(); }); }}>
        {input.posting && input.edit ? "Keep as draft" : input.edit ? "Cancel edit" : "Discard input"}
      </Button>
    </div>
  </fieldset>;
}

export function SavedBranchDraft({ item, location, copy, edit, enabled }: {
  item: ReviewDraft; location?: ReviewLocation; copy: CopyReviewText; edit(): void; enabled: boolean;
}) {
  return <article className="kdg-stream-note" tabIndex={-1} data-note-focus>
    <div className="kdg-review-row">
      <strong>{location ? "Private draft" : "Private reply draft"}</strong>{location && <span>{reviewLineLabel(location)}</span>}
      <Button size="sm" variant="ghost" disabled={!enabled} onClick={edit}>Edit draft</Button>
    </div>
    <ReviewText text={item.body} copy={copy} />
  </article>;
}

export const commentDeleted = "Comment deleted";

export function BranchPost({ post, seats, panes, copy, remove }: {
  post: ReviewPost; seats: ReviewRecipient[]; panes: PaneSnapshot[]; copy: CopyReviewText; remove?: DeleteComment;
}) {
  const place = useRef<HTMLDivElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const [asking, setAsking] = useState(false);
  const own = !!remove && !post.deleted && post.author.kind === "user";
  const what = post.revision.isReply ? "reply" : "comment";
  return <div ref={place} className="kdg-post" tabIndex={-1}>
    <div className="kdg-review-row">
      <strong>{authorName(post.author, seats, panes)}</strong>
      {own && <Button ref={opener} size="sm" variant="ghost" className="kdg-post-delete" label={`Delete your ${what}`} expanded={asking}
        onClick={() => setAsking(!asking)}>Delete</Button>}
    </div>
    {post.deleted ? <small>{commentDeleted}</small> : <ReviewText text={post.revision.body} copy={copy} />}
    {own && asking && <ConfirmDelete what={what} cancel={() => {
      opener.current?.focus({ preventScroll: true });
      setAsking(false);
    }} confirm={() => {
      // The question goes with the text, and the focus must not go with it.
      place.current?.focus({ preventScroll: true });
      return remove(post);
    }} />}
  </div>;
}

function ConfirmDelete({ what, cancel, confirm }: { what: string; cancel(): void; confirm(): ReturnType<DeleteComment> }) {
  const safe = useRef<HTMLButtonElement>(null);
  const [state, setState] = useState<{ deleting?: boolean; failure?: GitReviewFailure }>({});
  useLayoutEffect(() => { safe.current?.focus({ preventScroll: true }); }, []);
  return <div className="kdg-review-row" role="alert">
    <strong>Delete your {what}?</strong>
    <small>Other replies will stay.</small>
    <Button ref={safe} size="sm" disabled={state.deleting} onClick={cancel}>Cancel</Button>
    <Button size="sm" className="kdg-post-confirm" disabled={state.deleting} onClick={() => {
      setState({ deleting: true });
      void confirm().then(failure => setState({ failure }));
    }}>{state.deleting ? "Deleting…" : "Delete comment"}</Button>
    {state.failure && <span>{reviewErrors[state.failure]}</span>}
  </div>;
}
