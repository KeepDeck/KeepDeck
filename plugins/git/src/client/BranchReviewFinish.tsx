import { Fragment, memo, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { Button, Checkbox, CloseIcon } from "@keepdeck/ui-kit";
import { FloatingPanel } from "@keepdeck/ui-kit/FloatingListbox";
import { useAwayClose } from "@keepdeck/ui-kit/useAwayClose";
import { originalDraftLabel, ReviewText, type CopyReviewText } from "./BranchReviewNotes";
import { publicationDrafts, sameRound, type BranchInput, type BranchReviewModel } from "./branchReviewModel";
import { noticeRecipientKey } from "./branchReviewNotifications";
import { FinishReviewSelection } from "./finishReviewSelection";
import { reviewDeliveryStatus, reviewErrors } from "./reviewMessages";
import { emptyNotificationText, type NotificationText } from "./reviewNotificationMessage";
import { ReviewNoticeText, ReviewRecipients, reviewRecipientLabel, type RecipientChoices } from "./ReviewRecipients";

type Review = ReturnType<BranchReviewModel["getSnapshot"]>;
type Props = {
  model: BranchReviewModel;
  review: Review;
  inputs: readonly BranchInput[];
  comparison: string;
  comparisonLabel?: string;
  people: RecipientChoices;
  copy: CopyReviewText;
  openDrafts(): void;
  actions: ReactNode;
  problems: readonly ReviewProblem[];
};
export type ReviewProblem = { key: string; text: string; where?: string; action?: ReactNode };
type Choices = {
  snapshot: Review["snapshot"];
  current: Review["current"];
  receiptId: Review["receiptId"];
  selection: FinishReviewSelection;
  recipients: Set<string>;
  message: NotificationText;
};

const emptySelection = new FinishReviewSelection([]);
const CommentText = memo(ReviewText);
const commentsPerPage = 8;

const commentCount = (count: number) => count === 1 ? "1 comment" : count + " comments";
const problemText = ({ text, where }: ReviewProblem) => where ? `${text} · ${where}` : text;

export function BranchReviewFinish({ model, review, inputs, comparison, comparisonLabel, people, copy, openDrafts, actions, problems }: Props) {
  const trigger = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const heading = useRef<HTMLHeadingElement>(null);
  const id = useId();
  const [open, setOpen] = useState(false);
  const [choices, setChoices] = useState<Choices>();
  const [page, setPage] = useState(0);
  const { current, drafts: saved, inputFailure } = review;
  const drafts = useMemo(() => publicationDrafts({ current, drafts: saved, inputFailure }, inputs),
    [current, saved, inputFailure, inputs]);

  const pending = review.publication;
  const publishing = !!pending && review.loading;
  const retrying = !!pending && !publishing;
  const didPublish = !!review.receiptId && !!choices && choices.receiptId !== review.receiptId;
  const active = choices && choices.snapshot === review.snapshot && sameRound(choices.current, review.current) && !didPublish
    ? choices : undefined;
  const summary = useMemo(() => current && review.catalog.find(item => sameRound(item.current, current)),
    [current, review.catalog]);
  const otherSnapshot = !!summary && summary.snapshot !== review.snapshot;
  const otherRound = useMemo(() => review.past.length > 0 || saved.some(item => item.message.reviewUid !== current?.reviewUid ||
    item.round !== current.number), [current, saved, review.past.length]);
  const unsaved = useMemo(() => inputs.some(input => input.comparison === comparison && input.snapshot === review.snapshot &&
    sameRound(input.round, current)), [comparison, current, inputs, review.snapshot]);
  const reviewName = [summary ? `Review #${summary.number}` : "Private review",
    current && `Round ${current.number}`, comparisonLabel].filter(Boolean).join(" · ");
  const selection = active?.selection ?? emptySelection;
  const selectedCount = useSyncExternalStore(selection.subscribe, selection.count);
  useLayoutEffect(() => {
    if (open && selection !== emptySelection) selection.updateAvailable(drafts);
  }, [drafts, open, selection]);
  const visibleAttempt = pending?.snapshot === review.snapshot && review.inputsReadable ? pending : undefined;
  const preview = useMemo(() => {
    if (!pending) return drafts;
    if (!visibleAttempt) return [];
    const frozen = new Map(visibleAttempt.action.selected.map(item => [item.messageId, item.version]));
    return drafts.filter(item => frozen.get(item.message.messageId) === item.version);
  }, [drafts, pending, visibleAttempt]);
  const pageCount = Math.ceil(preview.length / commentsPerPage);
  const visiblePage = Math.min(page, Math.max(0, pageCount - 1));
  const shown = preview.slice(visiblePage * commentsPerPage, (visiblePage + 1) * commentsPerPage);
  const count = pending ? visibleAttempt?.action.selected.length ?? 0 : selectedCount;
  const recipientKeys = useMemo(() => pending ? visibleAttempt?.action.recipients.map(noticeRecipientKey) ?? [] :
    [...active?.recipients ?? []], [active?.recipients, pending, visibleAttempt]);
  const unavailableRecipient = useMemo(() => !pending && recipientKeys.some(key => !people.has(key)), [pending, people, recipientKeys]);
  const message = pending ? { text: visibleAttempt?.action.notificationMessage ?? "", tooLong: false }
    : active?.message ?? emptyNotificationText;
  const displayName = (key: string) => key === "user" ? "User" : reviewRecipientLabel(people, key);
  const writable = model.canWrite();
  const canPublish = pending ? model.canRetryPublication() : !!active && !!count && writable &&
    !review.inputFailure && review.failure !== "conflict" && !unavailableRecipient &&
    (!recipientKeys.length || !message.tooLong);
  const blocked = pending ? pending.snapshot !== review.snapshot ? "Reopen the original snapshot to retry this publication."
    : retrying ? "Publication unconfirmed. Retry safely with the same comments and recipients." : undefined
    : review.loading ? "Updating review…"
      : review.inputFailure ? "Read private recovery again before publishing."
      : otherSnapshot ? "This round covers another snapshot. Choose a review for this comparison."
      : review.failure && review.failure !== "inputLimit" ? reviewErrors[review.failure]
      : !active ? "The review changed. Close Finish review and open it again."
      : !drafts.length ? unsaved ? "Save a draft to include it here." : "Save a comment on the diff or in a discussion to publish it."
      : unavailableRecipient ? "Remove unavailable recipients before publishing."
      : !writable ? "Refresh the review before publishing."
      : !count ? "Select at least one comment to publish."
      : count < drafts.length ? "Unselected drafts stay private."
      : "Published comments start open threads.";

  const close = () => setOpen(false);
  useAwayClose(open, close, trigger, panel);
  useLayoutEffect(() => {
    if (!didPublish) return;
    const element = panel.current;
    if (open && element) {
      const focused = element.ownerDocument.activeElement;
      if (focused === element.ownerDocument.body || element.contains(focused)) trigger.current?.focus({ preventScroll: true });
    }
    setOpen(false);
    setChoices(undefined);
  }, [didPublish, open]);

  function backToTrigger() {
    trigger.current?.focus({ preventScroll: true });
    close();
  }

  function toggleRecipient(key: string) {
    if (!active) return;
    const recipients = new Set(active.recipients);
    if (!recipients.delete(key)) recipients.add(key);
    setChoices({ ...active, recipients });
  }

  function publish() {
    if (pending) void model.publish();
    else if (active && current && review.snapshot) {
      void model.publish({ current, snapshot: review.snapshot, selected: selection.versions(), recipients: active.recipients,
        message: active.message.text });
    }
  }

  const receipt = review.receiptId && review.receiptRecipients;
  const deliveryCount = useMemo(() => review.receipts?.filter(row => row.status === "delivered").length, [review.receipts]);
  return <div className="kdg-finish-bar" onKeyDown={event => {
    if (!open || event.key !== "Escape" || event.defaultPrevented || event.nativeEvent.isComposing) return;
    event.preventDefault();
    event.stopPropagation();
    backToTrigger();
  }}>
    <span role="status" className={"kdg-finish-status" + (review.notice === "saved" ? " kdg-finish-saved" : "")}>
      {publishing ? "Publishing in KeepDeck…" : retrying ? "Publication unconfirmed"
        : review.notice === "saved" ? "Draft saved" + (problems.length ? "" : " · Only visible to you")
        : receipt ? "Published in KeepDeck" : ""}
    </span>
    {receipt && (receipt.length ? <details className="kdg-finish-delivery" key={review.receiptId}>
      <summary>{review.deliveryUpdate === "checking" ? "Checking delivery…"
        : review.deliveryUpdate === "unavailable" || deliveryCount === undefined ? "Delivery status unavailable"
          : `${reviewDeliveryStatus.delivered} · ${deliveryCount} of ${receipt.length}`}</summary>
      <div>
        {review.receipts?.map(row => {
          const key = noticeRecipientKey(row.recipient);
          return <div key={key}>{displayName(key)} · {reviewDeliveryStatus[row.status]}</div>;
        })}
        <Button size="sm" disabled={review.deliveryUpdate === "checking"}
          onClick={() => void model.checkDelivery()}>Check delivery</Button>
      </div>
    </details> : <span className="kdg-finish-status">No one notified</span>)}
    {review.discussionUpdate === "unavailable" && <Button size="sm" className="kdg-finish-update"
      disabled={review.loading} onClick={() => void model.checkDiscussions()}>Refresh discussions</Button>}
    <span className="kdg-finish-context">{reviewName}</span>
    {/* Errors come and go with every operation, so they take this line, which
        is always here, and no room from the diff. */}
    {problems.length > 0 && <div className="kdg-finish-problem">
      <span role="alert" title={problemText(problems[0])}>{problemText(problems[0])}</span>
      {problems.map(problem => <Fragment key={problem.key}>{problem.action}</Fragment>)}
      {problems.length > 1 && <details className="kdg-finish-problems">
        <summary>{problems.length} errors</summary>
        <div>{problems.map(problem => <p key={problem.key}>{problemText(problem)}</p>)}</div>
      </details>}
    </div>}
    <div className="kdg-finish-actions">
      {actions}
      {!model.recorded && <Button size="sm" variant="primary" className="kdg-finish-trigger" ref={trigger} expanded={open}
        disabled={!open && !pending && review.loading} controls={open ? id : undefined} onClick={() => {
          if (open) {
            close();
            return;
          }
          setChoices({ current, snapshot: review.snapshot, receiptId: review.receiptId,
            selection: new FinishReviewSelection(drafts, active?.selection), recipients: active?.recipients ?? new Set(),
            message: active?.message ?? emptyNotificationText });
          setPage(0);
          setOpen(true);
        }}>
        {publishing ? "Publishing…" : retrying ? "Retry review" : `Finish review · ${drafts.length}`}
      </Button>}
    </div>
    {open && <FloatingPanel id={id} panelRef={panel} anchorRef={trigger} align="end"
      className="kdg-finish-panel kdg-review" aria-labelledby={id + "-heading"} onAnchorHidden={close}
      onShown={() => heading.current?.focus({ preventScroll: true })}>
      <header>
        <div>
          <h2 id={id + "-heading"} ref={heading} tabIndex={-1}>Finish review</h2>
          <small>{reviewName}</small>
        </div>
        <Button size="sm" variant="ghost" title="Close" onClick={backToTrigger}><CloseIcon /></Button>
      </header>
      <div className="kdg-finish-body">
        <section>
          <strong aria-live="polite">{!pending && drafts.length > 1 ? `${count} of ${drafts.length} comments selected`
            : commentCount(count)} in KeepDeck</strong>
          {pageCount > 1 && <div className="kdg-review-row" role="group" aria-label="Comment preview pages">
            <Button size="sm" disabled={visiblePage === 0} onClick={() => setPage(visiblePage - 1)}>Previous</Button>
            <span aria-live="polite">{visiblePage + 1} of {pageCount}</span>
            <Button size="sm" disabled={visiblePage + 1 === pageCount} onClick={() => setPage(visiblePage + 1)}>Next</Button>
          </div>}
          {shown.map(item => {
            const id = item.message.messageId;
            const picked = selection.includes(id, item.version);
            const change = !pending && !picked && selection.changeSinceOpen(id, item.version);
            return <div className="kdg-finish-comment" key={id}>
              {!pending && (drafts.length > 1 || !picked) ? <label>
                <Checkbox checked={picked} disabled={!active || review.loading}
                  onChange={event => selection.set(id, item.version, event.currentTarget.checked)} />
                <bdi dir="ltr">{originalDraftLabel(item)}</bdi>
              </label> : <bdi dir="ltr">{originalDraftLabel(item)}</bdi>}
              {change && <small>{change === "changed" ? "Version changed · Select it again" : "New draft · Select to include"}</small>}
              <CommentText text={item.body} copy={copy} />
            </div>;
          })}
          {blocked && <p role={retrying || unavailableRecipient || review.failure ? "alert" : undefined}>{blocked}</p>}
          {unsaved && !!drafts.length && <p>Unsaved edits are excluded.</p>}
          {otherRound && <p>Drafts from other rounds or reviews stay private. Open Drafts to see them.</p>}
          {!pending && review.older && <Button size="sm" disabled={review.loading}
            onClick={() => void model.older()}>Load older drafts</Button>}
        </section>
        {(visibleAttempt || (!pending && drafts.length > 0)) && <section>
          <strong>Notify</strong> <small>Optional</small>
          {pending ? <div className="kdg-review-row">{recipientKeys.map(key => <span key={key}>{displayName(key)}</span>)}</div>
            : active && <ReviewRecipients people={people} selected={active.recipients} onToggle={toggleRecipient} disabled={review.loading} />}
          {recipientKeys.length > 0 && <ReviewNoticeText message={message} readOnly={!!pending || review.loading}
            onChange={message => { if (active) setChoices({ ...active, message }); }} />}
          <p>{recipientKeys.length ? "Recipients get a review link. No work is assigned."
            : people.size ? "No one will be notified." : "No recipients available. You can still publish."}</p>
        </section>}
      </div>
      <footer>
        <Button size="sm" onClick={backToTrigger}>{pending ? "Close" : "Cancel"}</Button>
        {!pending && review.failure === "conflict" && <Button size="sm" disabled={review.loading}
          onClick={() => void model.refresh()}>Refresh review</Button>}
        {!pending && (!drafts.length || otherRound) && <Button size="sm" onClick={() => {
          backToTrigger();
          openDrafts();
        }}>Show drafts</Button>}
        <Button size="sm" variant="primary" disabled={!canPublish} onClick={publish}>
          {publishing ? "Publishing…" : pending ? "Retry publication" : recipientKeys.length ? "Publish & notify"
            : `Publish ${commentCount(count)}`}
        </Button>
      </footer>
    </FloatingPanel>}
  </div>;
}
