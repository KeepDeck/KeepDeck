import { useLayoutEffect, useRef, useState, useSyncExternalStore } from "react";
import type {
  GitReviewFailure, PaneSnapshot, ReviewAnchor, ReviewAuthor, ReviewPage, ReviewPost, ReviewRecipient, ReviewRound, ReviewSummary,
} from "@keepdeck/plugin-api";
import { Button, CloseIcon, Dropdown } from "@keepdeck/ui-kit";
import { Markdown } from "@keepdeck/ui-kit/Markdown";
import { MarkdownEditor } from "@keepdeck/ui-kit/MarkdownEditor";
import { currentSummary, reviewDrafts, type ReviewModel } from "./reviewModel";
import { gitName } from "./names";
import "./review.css";

export const reviewErrors: Record<GitReviewFailure, string> = {
  quotaExceeded: "Review storage is full. Check storage limits in Settings.",
  denied: "Access expired. Reopen the diff and check the review before retrying.",
  conflict: "The code or review changed. Refresh before continuing.",
  missing: "This review is no longer available.",
  invalid: "Check the selected lines and message.",
  unavailable: "Couldn’t confirm the result. Refresh to check the review.",
};
const delivery = { pending: "Pending", stopped: "Agent stopped", refused: "Declined", delivered: "Delivered" };
type PanelProps = {
  model: ReviewModel;
  panes: PaneSnapshot[];
  copy(text: string): Promise<void>;
  close(): void;
};

function lines(start: number, end: number) {
  return start + 1 === end ? String(end) : (start + 1) + "–" + end;
}

function Location({ anchor, model }: { anchor: ReviewAnchor | null; model: ReviewModel }) {
  const [expanded, setExpanded] = useState(false);
  if (!anchor) return null;
  const { position, side } = anchor;
  const current = expanded ? model.currentExcerpt(anchor) : undefined;
  const status = position.kind === "moved" ? "Possible match at " + lines(position.lines.start, position.lines.end)
    : position.kind === "ambiguous" ? "Multiple matches"
    : position.kind === "missing" ? "Original lines changed"
    : position.kind === "unavailable" ? "Outside this comparison" : "";
  return (
    <div className="kdg-quote">
      <bdi dir="ltr">{gitName(anchor.path)}</bdi> · {side === "before" ? "Before" : "After"} {lines(anchor.lines.start, anchor.lines.end)}
      {status && <strong> · {status}</strong>}
      <pre className="kd-selectable">{anchor.quote}</pre>
      {position.kind !== "unavailable" && position.kind !== "exact" &&
        <Button size="sm" variant="ghost" expanded={expanded} onClick={() => setExpanded(!expanded)}>
          {expanded ? "Hide current lines" : "Compare current lines"}
        </Button>}
      {current && <>
        <div>{position.kind === "moved" ? "Possible match" : "Current text at original line numbers"}
          {" · "}{lines(current.lines.start, current.lines.end)}</div>
        <pre className="kd-selectable">{current.text ?? "These line numbers no longer exist."}{current.truncated && "…"}</pre>
      </>}
    </div>
  );
}

export function authorName(author: ReviewAuthor, seats: ReviewRecipient[], panes: PaneSnapshot[]) {
  if (author.kind === "user") return "User";
  const seat = seats.find(item => item.assignmentUuid === author.assignmentUuid);
  const pane = panes.find(item => item.id === seat?.pane);
  if (pane) return pane.name + " · " + pane.id;
  return "Agent · " + (seat?.pane ?? author.assignmentUuid.slice(0, 8));
}

export function publicReviewOptions(catalog: ReviewSummary[]) {
  return catalog.map(({ current, number }) => ({
    value: current.reviewUid, label: `Review #${number} · Round ${current.number}`,
  }));
}

export function Implementer({ active, grant, revoke, name, locked }: {
  active?: string | null;
  grant?: Pick<ReviewModel, "getSnapshot" | "assign">;
  revoke(): void;
  name: (author: ReviewAuthor) => string;
  locked: boolean;
}) {
  const [candidate, setCandidate] = useState("");
  const candidates = grant?.getSnapshot().seats.filter(seat => seat.assignmentUuid !== active) ?? [];
  const target = candidates.find(seat => seat.assignmentUuid === candidate);
  if (!active && !candidates.length) return null;
  return (
    <div className="kdg-review-row">
      <strong>Implementer</strong>
      {active && <>
        <span>{name({ kind: "agent", assignmentUuid: active })}</span>
        <Button size="sm" variant="ghost" disabled={locked} onClick={revoke}>Revoke</Button>
      </>}
      {grant && !!candidates.length && <>
        <Dropdown ariaLabel="Choose implementer" size="sm" disabled={locked}
          value={target?.assignmentUuid ?? ""} onChange={setCandidate} options={[
            { value: "", label: "Choose agent…" },
            ...candidates.map(({ assignmentUuid }) => ({
              value: assignmentUuid, label: name({ kind: "agent", assignmentUuid }),
            })),
          ]} />
        <Button size="sm" disabled={locked || !target} onClick={() => target && void grant.assign(target.assignmentUuid)}>
          {active ? "Reassign" : "Assign"}
        </Button>
      </>}
      <span>Can present new rounds and mark fixes ready for review.</span>
    </div>
  );
}

export function ReviewPanel({ model, panes, copy, close }: PanelProps) {
  const state = useSyncExternalStore(model.subscribe, model.getSnapshot);
  const { loading, edit, current, thread, span, body, seats } = state;
  const field = useRef<HTMLTextAreaElement>(null);
  const [reason, setReason] = useState("");
  useLayoutEffect(() => {
    if (edit || span || thread) field.current?.focus({ preventScroll: true });
  }, [edit, span, thread]);
  const summary = currentSummary(state);
  const anotherSnapshot = !!summary && summary.snapshot !== state.snapshot;
  const writing = !!body.trim();
  const locked = loading || writing;
  const drafts = reviewDrafts(state);
  const privateReviews = new Map<string, ReviewRound>();
  for (const draft of state.drafts) {
    const { reviewUid } = draft.message;
    if (!state.catalog.some(item => item.current.reviewUid === reviewUid)) {
      privateReviews.set(reviewUid, { reviewUid, number: draft.round });
    }
  }

  const name = (author: ReviewAuthor) => authorName(author, seats, panes);
  function message(text: string) {
    return <Markdown className="kd-md kd-selectable" text={text} mode="message" onCopyCode={copy} onOpenUrl={url => void copy(url)} />;
  }
  function report() {
    const origin = !state.delivery?.messageId && state.delivery?.origin;
    return <div className="kdg-review-row" role="status">
      {origin && <span>
        {origin.reply ? "Reply" : "Comment"} · Round {origin.round} · <bdi>{origin.excerpt}</bdi>
      </span>}
      {state.deliveryFailure && <span>Delivery status unavailable</span>}
      {state.receipts?.map(row => <span key={row.recipient.kind === "user" ? "user" : row.recipient.assignmentUuid}>
        {name(row.recipient)} · {delivery[row.status]}
      </span>)}
      {state.receipts?.length === 0 && <span>No notifications requested</span>}
      <Button size="sm" variant="ghost" disabled={loading} onClick={() => void model.check()}>Check delivery</Button>
    </div>;
  }
  function post(item: ReviewPost) {
    const { revision, author, publicationId } = item;
    const active = state.delivery?.messageId === revision.message.messageId;
    return (
      <div className="kdg-post" key={revision.message.messageId}>
        <strong>{name(author)}</strong> · Round {revision.round}
        <Button size="sm" variant="ghost" onClick={() => void copy(revision.body)}>Copy</Button>
        {publicationId && publicationId !== state.delivery?.publicationId &&
          <Button size="sm" variant="ghost" disabled={loading} onClick={() => void model.check(item)}>Check delivery</Button>}
        {message(revision.body)}
        {active && report()}
      </div>
    );
  }
  function more(cursor?: ReviewPage | null) {
    return cursor && <Button size="sm" disabled={locked} onClick={() => void model.more(cursor)}>More {cursor.kind}</Button>;
  }

  return (
    <section className="kdg-review" aria-label="Code review" onKeyDown={event => {
      if (event.key === "Escape" && !event.nativeEvent.isComposing) {
        event.stopPropagation();
        close();
      }
    }}>
      <div className="kdg-review-bar">
        {thread ? <Button variant="ghost" size="sm" disabled={locked} onClick={() => void model.openThread()}>← Threads</Button>
          : <Dropdown ariaLabel="Review" size="sm" disabled={locked}
            value={current && (summary || privateReviews.has(current.reviewUid)) ? current.reviewUid : ""}
            options={[
              { value: "", label: "New review" },
              ...[...privateReviews.values()].map((item, index) => ({
                value: item.reviewUid, label: `Private draft ${index + 1} · Round ${item.number}`,
              })),
              ...publicReviewOptions(state.catalog),
            ]}
            onChange={id => {
              if (id === (current?.reviewUid ?? "")) return;
              const publicReview = state.catalog.find(item => item.current.reviewUid === id);
              void model.select(publicReview?.current ?? privateReviews.get(id), !!publicReview);
            }} />}
        {!!state.before && !thread && <Button size="sm" disabled={locked} onClick={() => void model.earlier()}>Earlier reviews</Button>}
        <Button size="sm" variant="ghost" disabled={locked} onClick={() => void model.refresh()}>Refresh</Button>
        <Button size="sm" variant="ghost" label="Close review" onClick={close}><CloseIcon /></Button>
      </div>
      <div className="kdg-review-body" aria-busy={loading}>
        {state.failure && <div role="alert">{reviewErrors[state.failure]}</div>}
        {loading && <span role="status">Updating review…</span>}
        {!thread && (state.olderDrafts || state.draftCursors.length > 0) && (
          <div className="kdg-review-row">
            Private drafts · Page {state.draftCursors.length + 1}
            <Button size="sm" disabled={locked || !!edit || !state.draftCursors.length}
              onClick={() => void model.turnDraftPage("newer")}>Newer drafts</Button>
            <Button size="sm" disabled={locked || !!edit || !state.olderDrafts}
              onClick={() => void model.turnDraftPage("older")}>Older drafts</Button>
          </div>
        )}
        {state.notice === "saved" && <span role="status">Draft saved · Only visible to you</span>}
        {state.notice === "published" && <span role="status">Published in KeepDeck</span>}
        {summary && !thread && state.assignment !== undefined &&
          <Implementer key={state.assignment?.epoch ?? summary.current.reviewUid} active={state.assignment?.assignmentUuid}
            grant={model} revoke={() => void model.assign(null)} name={name} locked={!!locked} />}
        {anotherSnapshot && (
          <div className="kdg-review-row">This round covers another snapshot.
            <Button size="sm" disabled={locked} onClick={() => void model.submit()}>Present as next round</Button>
          </div>
        )}
        {thread && <><Location model={model} anchor={thread.root.revision.anchor} />{post(thread.root)}
          {state.replies.map(post)}{more(state.next.replies)}
          {state.decisions.map(item =>
            <div key={item.version}>{name(item.author)} · Round {item.current.number} · {item.action.kind}
              {item.action.kind === "return" && message(item.action.explanation)}</div>)}
          {more(state.next.decisions)}
          {!anotherSnapshot && <div className="kdg-review-row">
            {thread.canMarkReady && <Button size="sm" disabled={locked} onClick={() => void model.submit({ kind: "ready" })}>Ready for review</Button>}
            {thread.canReopen && <Button size="sm" disabled={locked} onClick={() => void model.submit({ kind: "reopen" })}>Reopen</Button>}
            {thread.canDecide && <>
              <Button size="sm" disabled={locked} onClick={() => void model.submit({ kind: "accept" })}>Accept</Button>
              <input aria-label="Reason for return" placeholder="Reason for return" value={reason} onChange={e => setReason(e.target.value)} />
              <Button size="sm" disabled={locked || !reason.trim()} onClick={() => void model.submit({ kind: "return", explanation: reason })}>Request changes</Button>
            </>}
          </div>}
        </>}
        {state.recovered.map(item => (
          <div className="kdg-quote" key={item.id}>
            <strong>Unsent input</strong> · <bdi dir="ltr">{gitName(item.path)}</bdi>
            <pre className="kd-selectable">{item.body}</pre>
            <div className="kdg-review-row">
              <Button size="sm" onClick={() => void copy(item.body)}>Copy text</Button>
              <Button size="sm" variant="ghost" onClick={() => model.discardRecovered(item.id)}>Discard text</Button>
            </div>
          </div>
        ))}
        {(span || edit || thread) && !anotherSnapshot && (
          <fieldset disabled={loading} className="kdg-compose">
            {edit ? <Location model={model} anchor={edit.anchor} /> : span &&
              <span>{span.side === "before" ? "Before" : "After"} {lines(span.first, span.end)} · Shift-click to extend</span>}
            {state.inputLimit && <span role="alert">{state.inputLimit === "count"
              ? "Copy and discard an earlier input to make room before typing."
              : "Input too long. Split it into shorter comments."}</span>}
            <MarkdownEditor field={field} label={edit ? "Edit draft" : thread ? "Reply" : "Comment"}
              value={body} onChange={model.body} placeholder="Write a private draft…" preview={message(body)} />
            <div className="kdg-review-row">
              <Button size="sm" disabled={!writing || !state.snapshot} onClick={() => void model.save()}>
                {edit ? "Save edit" : "Save draft"}
              </Button>
              <Button size="sm" variant="ghost" onClick={() => model.edit()}>Discard input</Button>
            </div>
          </fieldset>
        )}
        {!thread && !span && !edit && !anotherSnapshot &&
          <span>Choose + beside a changed line. Shift-click or Shift+Enter extends the range.</span>}
        {!!drafts.length && <fieldset className="kdg-publish" disabled={locked || anotherSnapshot}>
          <legend>Private drafts · {drafts.length}</legend>
          {drafts.map(d => (
            <div className="kdg-draft-row" key={d.message.messageId}>
              <label>
                <input type="checkbox" checked={state.selected.includes(d.message.messageId)}
                  onChange={() => model.toggleDraft(d.message.messageId)} />
                <span>{d.anchor && <bdi dir="ltr">{gitName(d.anchor.path)} · {lines(d.anchor.lines.start, d.anchor.lines.end)}</bdi>}
                  {d.body}</span>
              </label>
              <Button size="sm" variant="ghost" onClick={() => model.edit(d)}>Edit</Button>
            </div>
          ))}
          {seats.length > 0 && <div className="kdg-review-row">Notify
            {seats.map(({ assignmentUuid }) => <label key={assignmentUuid}>
              <input type="checkbox" checked={state.recipients.includes(assignmentUuid)}
                onChange={() => model.toggleRecipient(assignmentUuid)} />
              {name({ kind: "agent", assignmentUuid })}
            </label>)}
          </div>}
          <div className="kdg-review-row">
            <Button size="sm" disabled={!state.selected.length} onClick={() => void model.publish()}>
              Publish selected ({state.selected.length})
            </Button>
            <span>KeepDeck only</span>
          </div>
        </fieldset>}
        {state.delivery && !state.delivery.messageId && report()}
        {!thread && state.threads.map(item => (
          <article key={item.root.revision.threadId}>
            <Location model={model} anchor={item.root.revision.anchor} />
            {post(item.root)}
            <Button size="sm" disabled={locked} onClick={() => { setReason(""); void model.openThread(item); }}>
              Open thread · {item.status}
            </Button>
          </article>
        ))}
        {!thread && more(state.next.threads)}
      </div>
    </section>
  );
}
