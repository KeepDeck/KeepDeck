import { memo, useEffect, useId, useMemo, useRef, useState, useSyncExternalStore, type RefObject } from "react";
import type { ReviewRecipient, ReviewRound, ReviewSummary } from "@keepdeck/plugin-api";
import { Button, CloseIcon } from "@keepdeck/ui-kit";
import { FloatingPanel } from "@keepdeck/ui-kit/FloatingListbox";
import { useAwayClose } from "@keepdeck/ui-kit/useAwayClose";
import { sameRound, type BranchReviewModel } from "./branchReviewModel";
import { noticeRecipientKey, retryableNotice, type NoticeTopic, type NotificationReceipt, type NotificationRow } from "./branchReviewNotifications";
import { reviewDeliveryStatus, reviewErrors } from "./reviewMessages";
import { emptyNotificationText } from "./reviewNotificationMessage";
import { ReviewNoticeText, ReviewRecipients, reviewRecipientLabel, type RecipientChoices } from "./ReviewRecipients";

type Notifications = BranchReviewModel["notifications"];
type Directory = (seats: readonly ReviewRecipient[]) => RecipientChoices;
type Props = {
  current?: ReviewSummary;
  round?: ReviewRound;
  /** Ask one agent about this published thread alone. */
  threadId?: string;
  /** Text not sent yet. The row with the button may leave the page while it
   * is written. Read when the form opens: keeping it draws nothing. */
  kept?(): string | undefined;
  keep?(text: string): void;
  notifications: Notifications;
  directory: Directory;
  knownPeople: RecipientChoices;
};
type Roster =
  | { kind: "checking" }
  | { kind: "unavailable" }
  | { kind: "ready"; seats: readonly ReviewRecipient[] };

export function BranchReviewNotify({ current, round, threadId, kept, keep, notifications, directory, knownPeople }: Props) {
  const id = useId();
  const trigger = useRef<HTMLButtonElement>(null);
  const panel = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const close = () => setOpen(false);
  useAwayClose(open, close, trigger, panel);
  const topic = round && { ...round, threadId };
  if (!topic || (!notifications.has(topic) && (!current || !notifications.canCompose(topic)) && !open)) return null;

  function dismiss() {
    trigger.current?.focus({ preventScroll: true });
    close();
  }

  return <>
    <Button size="sm" ref={trigger} expanded={open} controls={open ? id : undefined}
      onClick={() => setOpen(!open)}>{threadId === undefined ? "Notify people" : "Ask agent…"}</Button>
    {open && <NotificationPanel id={id} panel={panel} trigger={trigger} close={close} dismiss={dismiss}
      current={current} round={topic} threadId={threadId} kept={kept} keep={keep} notifications={notifications} directory={directory} knownPeople={knownPeople} />}
  </>;
}

function NotificationPanel({ current, round, threadId, kept, keep, notifications, directory, knownPeople, id, panel, trigger, close, dismiss }:
  Props & {
    round: ReviewRound; id: string; panel: RefObject<HTMLDivElement | null>; trigger: RefObject<HTMLButtonElement | null>;
    close(): void; dismiss(): void;
  }) {
  const heading = useRef<HTMLHeadingElement>(null);
  const [earlier, setEarlier] = useState<ReviewRound>();
  const selected: NoticeTopic = { ...(earlier ?? round), threadId };
  const saved = useSyncExternalStore(notifications.subscribe, () => notifications.get(selected));
  const history = notifications.earlier({ ...round, threadId });
  const target = saved?.review ?? (sameRound(selected, round) ? current : undefined);
  return <FloatingPanel id={id} panelRef={panel} anchorRef={trigger} align="end"
    className="kdg-finish-panel kdg-review" aria-labelledby={id + "-heading"} onAnchorHidden={close}
    onShown={() => heading.current?.focus({ preventScroll: true })} onKeyDown={event => {
      if (event.key !== "Escape" || event.defaultPrevented || event.nativeEvent.isComposing) return;
      event.preventDefault();
      event.stopPropagation();
      dismiss();
    }}>
    <header>
      <div>
        <h2 id={id + "-heading"} ref={heading} tabIndex={-1}>{threadId === undefined ? "Notify people" : "Ask agent"}</h2>
        {target && <small>{threadId === undefined ? "Published review" : "Discussion in review"} #{target.number} · Round {target.current.number}</small>}
      </div>
      <Button size="sm" variant="ghost" label="Close notification" onClick={dismiss}><CloseIcon /></Button>
    </header>
    {!!history.length && <div className="kdg-review-row" aria-label="Notification rounds" role="group">
      <Button size="sm" pressed={!earlier} onClick={() => setEarlier(undefined)}>Round {round.number}</Button>
      {history.map(({ review }) => <Button key={review.current.number} size="sm" pressed={sameRound(selected, review.current)}
        onClick={() => setEarlier(review.current)}>Round {review.current.number}</Button>)}
    </div>}
    {target ? <NotificationForm key={target.current.number} target={target} threadId={threadId} kept={kept} keep={keep} saved={saved} notifications={notifications}
      directory={directory} knownPeople={knownPeople} dismiss={dismiss} />
      : <div className="kdg-finish-body"><section><p>Notification is unavailable for this round.</p></section></div>}
  </FloatingPanel>;
}

function NotificationForm({ target, threadId, kept, keep, saved, notifications, directory, knownPeople, dismiss }: Pick<Props, "kept" | "keep"> & {
  target: ReviewSummary; threadId?: string; saved: ReturnType<Notifications["get"]>; notifications: Notifications;
  directory: Directory; knownPeople: RecipientChoices; dismiss(): void;
}) {
  const [roster, setRoster] = useState<Roster>({ kind: "checking" });
  const [recheck, setRecheck] = useState(0);
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [message, setMessage] = useState(() => ({ ...emptyNotificationText, text: kept?.() ?? "" }));
  const [sendIssue, setSendIssue] = useState<Awaited<ReturnType<Notifications["send"]>>>();
  const [manageStorage, setManageStorage] = useState(false);
  const asking = threadId !== undefined;
  const { reviewUid, number } = target.current;
  const current = useMemo<NoticeTopic>(() => ({ reviewUid, number, threadId }), [reviewUid, number, threadId]);
  const pending = saved && "action" in saved ? saved : undefined;
  const confirmed = saved && "receipt" in saved ? saved : undefined;
  const fresh = !saved;
  const canCompose = fresh && notifications.canCompose(current);
  const canCheck = notifications.canCheck();
  useEffect(() => {
    if (!canCompose) return;
    let closed = false;
    void notifications.loadRecipients(current).then(answer => {
      if (!closed) setRoster(answer.ok ? { kind: "ready", seats: answer.seats } : { kind: "unavailable" });
    });
    return () => { closed = true; };
  }, [canCompose, current, notifications, recheck]);
  const people = useMemo(() => roster.kind === "ready" ? directory(roster.seats) : undefined, [directory, roster]);
  const unavailable = !!people && [...selected].some(key => !people.has(key));
  const denied = pending?.issue === "denied";
  const issue = saved?.issue ?? sendIssue;
  const label = asking ? "Your question (optional)" : undefined;

  function toggle(key: string) {
    // An agent is asked alone, so another choice takes its place.
    const next = new Set(asking && !selected.has(key) ? [] : selected);
    if (!next.delete(key)) next.add(key);
    setSelected(next);
  }

  function send() {
    setSendIssue(undefined);
    if (pending) void notifications.send(target, undefined, threadId).then(setSendIssue);
    else if (roster.kind === "ready") {
      void notifications.send(target, { seats: roster.seats, selected, message: message.text }, threadId).then(issue => {
        setSendIssue(issue);
        // The attempt holds the text from here on.
        if (!issue) keep?.("");
      });
    }
  }

  function done() {
    if (notifications.dismiss(current)) dismiss();
  }

  const problem = pending && !pending.sending
    ? denied ? "Access changed while sending. Retry to confirm delivery. Discarding the attempt clears this form only."
      : "Sending was not confirmed. Retry with the same recipients and message."
    : issue === "attemptLimit" ? "Notification storage is full."
      : issue === "denied" ? "Recipient or review access changed. Reopen the review and check the available people."
      : issue === "unavailable" && confirmed ? "Delivery status unavailable. Check delivery again."
      : issue && reviewErrors[issue];
  return <>
    <div className="kdg-finish-body">
      {confirmed ? <section>
        <NotificationRows rows={confirmed.receipt.ordered} people={knownPeople} notifications={notifications}
          round={current} canCheck={canCheck} />
        {confirmed.checking && <p role="status">Checking delivery…</p>}
      </section> : <section>
        {asking && <p>Only the agent you choose gets your message, in its inbox. Everyone who can read this review will see its published reply.
          {" "}Your drafts and unsent replies stay private.</p>}
        {pending ? <div className="kdg-review-row">{pending.action.recipients.map(recipient =>
          <bdi key={noticeRecipientKey(recipient)}>{recipient.kind === "user" ? "User" :
            reviewRecipientLabel(knownPeople, recipient.assignmentUuid)}</bdi>)}</div>
          : people && <ReviewRecipients people={people} selected={selected} onToggle={toggle} />}
        {pending ? <ReviewNoticeText message={{ text: pending.action.notificationMessage ?? "", tooLong: false }} readOnly label={label} />
          : people?.size ? <ReviewNoticeText message={message} onChange={next => {
            setMessage(next);
            keep?.(next.text);
          }} label={label} /> : null}
        {canCompose && roster.kind === "checking" && <p role="status">Checking available recipients…</p>}
        {canCompose && roster.kind === "unavailable" && <>
          <p role="alert">Available recipients could not be checked.</p>
          <Button size="sm" onClick={() => {
            setRoster({ kind: "checking" });
            setRecheck(value => value + 1);
          }}>Check recipients</Button>
        </>}
        {people && !people.size && <p>{asking ? "No agents available." : "No recipients available."}</p>}
        {unavailable && <p role="alert">Remove unavailable recipients before sending.</p>}
        {fresh && !canCompose && <p role="alert">The review changed. Close this form and open it again.</p>}
        {pending?.sending && <p role="status">Sending notification…</p>}
      </section>}
      {problem && <section>
        <p role="alert">{problem}</p>
        {issue === "attemptLimit" && <Button size="sm" expanded={manageStorage} onClick={() => setManageStorage(!manageStorage)}>
          {manageStorage ? "Hide saved notifications" : "Manage saved notifications"}
        </Button>}
      </section>}
      {issue === "attemptLimit" && manageStorage && <NotificationStorage notifications={notifications} onDiscard={() => {
        setManageStorage(false);
        setSendIssue(undefined);
      }} />}
    </div>
    <footer>
      {confirmed ? <>
        <Button size="sm" disabled={!canCheck || confirmed.checking} onClick={() => void notifications.check(current)}>Check delivery</Button>
        <DoneWithReceipt receipt={confirmed.receipt} checking={confirmed.checking} onDone={done} />
      </> : <>
        <Button size="sm" onClick={() => {
          if (!pending) keep?.("");
          dismiss();
        }}>{pending ? "Close" : "Cancel"}</Button>
        {denied && <Button size="sm" disabled={pending.sending} onClick={done}>Discard attempt</Button>}
        <Button size="sm" variant="primary" disabled={pending ? !canCheck || pending.sending :
          !canCompose || !selected.size || !people || unavailable || message.tooLong} onClick={send}>
          {pending ? "Retry notification" : asking ? "Ask agent" : "Send notification"}
        </Button>
      </>}
    </footer>
  </>;
}

function NotificationStorage({ notifications, onDiscard }: { notifications: Notifications; onDiscard(): void }) {
  type Record = ReturnType<Notifications["listStored"]>[number];
  const [selected, setSelected] = useState<Record>();
  useSyncExternalStore(notifications.subscribe, notifications.getStorageRevision);
  const records = notifications.listStored();
  const current = selected && records.find(record => record.id === selected.id && record.status === selected.status);
  const discard = current && current.status !== "working" ? { id: current.id, status: current.status } : undefined;
  const statuses = { uncertain: "Sending unconfirmed", receipt: "Delivery report", working: "In progress" };

  return <section aria-label="Saved notifications">
    {discard ? <>
      <p role="alert">{discard.status === "uncertain"
        ? "This notification may already have reached its recipients. Sending it again could deliver a duplicate."
        : "Discarding this report clears the option to retry this notification here."}</p>
      <div className="kdg-review-row">
        <Button size="sm" onClick={() => setSelected(undefined)}>Keep notification</Button>
        <Button size="sm" variant="primary" onClick={() => {
          if (notifications.discardStored(discard.id, discard.status)) onDiscard();
          else setSelected(undefined);
        }}>Discard saved notification {discard.id}</Button>
      </div>
    </> : <ul className="kdg-notice-receipts">{records.map(record => <li key={record.id}>
      <Button size="sm" disabled={record.status === "working"} onClick={() => setSelected(record)}>
        Saved notification {record.id} · {statuses[record.status]}
      </Button>
    </li>)}</ul>}
  </section>;
}

function DoneWithReceipt({ receipt, checking, onDone }: {
  receipt: NotificationReceipt; checking: boolean; onDone(): void;
}) {
  const retrying = useSyncExternalStore(receipt.subscribeRetrying, receipt.isRetrying);
  return <Button size="sm" variant="primary" disabled={checking || retrying} onClick={onDone}>Done</Button>;
}

const NotificationRows = memo(function NotificationRows({ rows, people, round, notifications, canCheck }: {
  rows: readonly NotificationRow[]; people: RecipientChoices; round: NoticeTopic; notifications: Notifications; canCheck: boolean;
}) {
  return <ul className="kdg-notice-receipts">{rows.map(row =>
    <RecipientDelivery key={noticeRecipientKey(row.recipient)} row={row}
      name={row.recipient.kind === "user" ? "User" : reviewRecipientLabel(people, row.recipient.assignmentUuid)}
      retry={canCheck ? () => void notifications.retry(round, row.recipient) : undefined} />)}</ul>;
});

function RecipientDelivery({ row, name, retry }: { row: NotificationRow; name: string; retry?: () => void }) {
  const { status, retrying, issue } = useSyncExternalStore(row.subscribe, row.getSnapshot);
  return <li>
    <span><bdi>{name}</bdi> · {status ? reviewDeliveryStatus[status] : "Status unavailable"}</span>
    {retryableNotice(status) && <Button size="sm" label={`Retry delivery to ${name}`}
      disabled={!retry || retrying} onClick={() => retry?.()}>{retrying ? "Retrying…" : "Retry"}</Button>}
    {issue && <small role="alert">{issue === "unavailable" ? "Check delivery to confirm retry." : reviewErrors[issue]}</small>}
  </li>;
}
