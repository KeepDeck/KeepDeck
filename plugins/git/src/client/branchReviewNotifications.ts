import type {
  GitReviewAccessAction, GitReviewFailure, ReviewAuthor, ReviewReceipt, ReviewRecipient, ReviewRound, ReviewSummary,
} from "@keepdeck/plugin-api";
import type { BranchReviewFiles } from "./branchReviewFiles";
import { notificationText, notificationTextFits } from "./reviewNotificationMessage";

/** What a notice is about: a round, or one published thread of it. */
export type NoticeTopic = ReviewRound & { threadId?: string };
type Notify = Extract<GitReviewAccessAction, { kind: "notify" }>;
type Delivery = ReviewReceipt["status"];
type Issue = GitReviewFailure | "attemptLimit";
type StoredStatus = "working" | "uncertain" | "receipt";
type StoredAttempt = { id: number; group: string; round: number; attempt: Attempt };
type Attempt = { review: ReviewSummary } & (
  | { action: Notify; sending: boolean; issue?: GitReviewFailure }
  | { receipt: NotificationReceipt; checking: boolean; issue?: GitReviewFailure }
);
export type NotificationReceipt = ReturnType<typeof createReceipt>;
export type NotificationRow = ReturnType<typeof createRow>;
type RowState = { status?: Delivery; retrying?: boolean; issue?: GitReviewFailure };

const unavailable = { ok: false, error: "unavailable" } as const;
const attemptLimit = 32;
const recipientLimit = 256;

export function noticeRecipientKey(recipient: ReviewAuthor) {
  return recipient.kind === "agent" ? recipient.assignmentUuid : "user";
}

export function noticeRecipients(seats: readonly ReviewRecipient[], selected: ReadonlySet<string>) {
  if (selected.size > recipientLimit) return;
  const recipients: ReviewAuthor[] = seats.filter(seat => selected.has(seat.assignmentUuid))
    .map(seat => ({ kind: "agent", assignmentUuid: seat.assignmentUuid }));
  return recipients.length === selected.size ? recipients : undefined;
}

export function retryableNotice(status?: Delivery) {
  return status === "stopped" || status === "refused";
}

function createRow(recipient: ReviewAuthor) {
  const listeners = new Set<() => void>();
  let snapshot: RowState = {};
  return {
    recipient,
    getSnapshot: () => snapshot,
    subscribe(listener: () => void) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    set(next: RowState) {
      snapshot = next;
      for (const listener of listeners) listener();
    },
  };
}

function createReceipt(id: string, recipients: readonly ReviewAuthor[]) {
  const rows = new Map(recipients.map(recipient => [noticeRecipientKey(recipient), createRow(recipient)]));
  const retryListeners = new Set<() => void>();
  let undelivered = rows.size;
  let retries = 0;
  return {
    id,
    rows,
    ordered: [...rows.values()],
    allDelivered: () => undelivered === 0,
    isRetrying: () => retries !== 0,
    subscribeRetrying(listener: () => void) {
      retryListeners.add(listener);
      return () => { retryListeners.delete(listener); };
    },
    changeRetries(change: 1 | -1) {
      const wasRetrying = retries !== 0;
      retries += change;
      if (wasRetrying === (retries !== 0)) return false;
      for (const listener of retryListeners) listener();
      return true;
    },
    update(row: NotificationRow, next: RowState) {
      const wasDelivered = row.getSnapshot().status === "delivered";
      const delivered = next.status === "delivered";
      if (wasDelivered !== delivered) undelivered += delivered ? -1 : 1;
      row.set(next);
    },
  };
}

function storedStatus(attempt: Attempt): StoredStatus {
  if ("action" in attempt) return attempt.sending ? "working" : "uncertain";
  return attempt.checking || attempt.receipt.isRetrying() ? "working" : "receipt";
}

// Retain exact requests and receipts by checkout, thread and round. A quiet, fully
// delivered receipt is the only record that can be removed automatically.
export class ReviewNotificationMemory {
  private readonly groups = new Map<string, Map<number, StoredAttempt>>();
  private readonly records = new Map<number, StoredAttempt>();
  private readonly listeners = new Set<() => void>();
  private nextId = 0;
  private revision = 0;

  private groupKey(checkout: string, topic: NoticeTopic) {
    return JSON.stringify([checkout, topic.reviewUid, topic.threadId]);
  }

  get(checkout: string, round: NoticeTopic) {
    return this.groups.get(this.groupKey(checkout, round))?.get(round.number)?.attempt;
  }

  has(checkout: string, round: NoticeTopic) {
    return this.groups.has(this.groupKey(checkout, round));
  }

  earlier(checkout: string, round: NoticeTopic) {
    return [...this.groups.get(this.groupKey(checkout, round))?.values() ?? []]
      .filter(record => record.round < round.number)
      .sort((a, b) => b.round - a.round)
      .map(record => record.attempt);
  }

  private remove(record: StoredAttempt) {
    this.records.delete(record.id);
    const group = this.groups.get(record.group);
    group?.delete(record.round);
    if (!group?.size) this.groups.delete(record.group);
  }

  changed() {
    this.revision++;
    for (const listener of this.listeners) listener();
  }

  set(checkout: string, round: NoticeTopic, attempt?: Attempt) {
    const key = this.groupKey(checkout, round);
    const existing = this.groups.get(key)?.get(round.number);
    if (existing) {
      if (attempt) existing.attempt = attempt;
      else this.remove(existing);
    } else if (attempt) {
      if (this.records.size === attemptLimit) {
        const replaceable = [...this.records.values()].find(({ attempt }) =>
          "receipt" in attempt && storedStatus(attempt) === "receipt" && attempt.receipt.allDelivered());
        if (!replaceable) return false;
        this.remove(replaceable);
      }
      const record = { id: ++this.nextId, group: key, round: round.number, attempt };
      let group = this.groups.get(key);
      if (!group) {
        group = new Map<number, StoredAttempt>();
        this.groups.set(key, group);
      }
      group.set(round.number, record);
      this.records.set(record.id, record);
    }
    this.changed();
    return true;
  }

  // The storage manager can release records from an inaccessible checkout.
  // Expose an opaque handle and recovery state without the original content.
  listStored() {
    return [...this.records.values()].map(({ id, attempt }) => ({ id, status: storedStatus(attempt) }));
  }

  discardStored(id: number, status: Exclude<StoredStatus, "working">) {
    const record = this.records.get(id);
    if (!record) return false;
    const current = storedStatus(record.attempt);
    if (current === "working" || current !== status) return false;
    this.remove(record);
    this.changed();
    return true;
  }

  getRevision = () => this.revision;

  subscribe = (listener: () => void) => {
    this.listeners.add(listener);
    return () => { this.listeners.delete(listener); };
  };
}

export function createBranchReviewNotifications(
  call: BranchReviewFiles["reviewAccess"], checkout: string, memory: ReviewNotificationMemory,
  active: () => boolean, canCompose: (topic: NoticeTopic) => boolean,
) {
  const get = (round: NoticeTopic) => memory.get(checkout, round);
  const set = (round: NoticeTopic, attempt?: Attempt) => memory.set(checkout, round, attempt);

  async function loadRecipients(round: NoticeTopic) {
    if (!call || !canCompose(round)) return { ok: false, error: "denied" } as const;
    const answer = await call({ kind: "reviews" }).catch(() => unavailable);
    if (!canCompose(round)) return { ok: false, error: "conflict" } as const;
    if (!answer.ok) return answer;
    return answer.result.kind === "reviews" ? { ok: true, seats: answer.recipients } as const : unavailable;
  }

  async function send(review: ReviewSummary, choice?: {
    seats: readonly ReviewRecipient[]; selected: ReadonlySet<string>; message: string;
  }, threadId?: string): Promise<Issue | undefined> {
    if (!call || !active()) return "denied";
    const round: NoticeTopic = { ...review.current, threadId };
    const saved = get(round);
    let action: Notify;
    if (saved) {
      if (!("action" in saved) || saved.sending || choice) return;
      action = saved.action;
    } else {
      if (!choice || !canCompose(round) || !choice.selected.size || !notificationTextFits(choice.message)) return "invalid";
      const recipients = noticeRecipients(choice.seats, choice.selected);
      if (!recipients) return "denied";
      const message = notificationText(choice.message);
      action = { kind: "notify", current: review.current, key: crypto.randomUUID(), recipients,
        ...(threadId !== undefined && { threadId }),
        ...(message !== undefined && { notificationMessage: message }) };
    }

    if (!set(round, { review, action, sending: true })) return "attemptLimit";
    const answer = await call(action).catch(() => unavailable);
    if (!answer.ok || answer.result.kind !== "notification") {
      const issue = answer.ok ? "unavailable" : answer.error;
      // The reply guard can refuse after committing the batch. Keep the
      // exact request when its outcome is uncertain.
      if (issue === "denied" || issue === "unavailable") set(round, { review, action, issue, sending: false });
      else {
        set(round);
        return issue;
      }
      return;
    }
    set(round, { review, receipt: createReceipt(answer.result.id, action.recipients), checking: false });
    await check(round);
  }

  async function check(round: NoticeTopic) {
    const saved = get(round);
    if (!call || !active() || !saved || !("receipt" in saved) || saved.checking) return;
    const { receipt } = saved;
    const before = receipt.ordered.map(row => row.getSnapshot());
    set(round, { ...saved, checking: true, issue: undefined });
    const answer = await call({ kind: "notificationDeliveries", notificationId: receipt.id }).catch(() => unavailable);
    if (!answer.ok || answer.result.kind !== "deliveries") {
      set(round, { ...saved, checking: false, issue: answer.ok ? "unavailable" : answer.error });
      return;
    }
    const statuses = new Map(answer.result.items.map(item => [noticeRecipientKey(item.recipient), item.status]));
    receipt.ordered.forEach((row, index) => {
      const observed = before[index];
      if (!observed.retrying && row.getSnapshot() === observed) {
        receipt.update(row, { status: statuses.get(noticeRecipientKey(row.recipient)) });
      }
    });
    set(round, { ...saved, checking: false, issue: undefined });
  }

  async function retry(round: NoticeTopic, recipient: ReviewAuthor) {
    const saved = get(round);
    if (!call || !active() || !saved || !("receipt" in saved) || recipient.kind !== "agent") return;
    const { receipt } = saved;
    const key = noticeRecipientKey(recipient);
    const row = receipt.rows.get(key);
    const previous = row?.getSnapshot();
    if (!row || !previous || previous.retrying || !retryableNotice(previous.status)) return;
    if (receipt.changeRetries(1)) memory.changed();
    receipt.update(row, { status: previous.status, retrying: true });
    try {
      const answer = await call({ kind: "retryNotification", notificationId: receipt.id, recipient }).catch(() => unavailable);
      const result = answer.ok ? answer.result : undefined;
      if (result?.kind === "notification" && result.id === receipt.id && result.delivery &&
        noticeRecipientKey(result.delivery.recipient) === key) {
        receipt.update(row, { status: result.delivery.status });
      } else {
        receipt.update(row, { status: previous.status, issue: answer.ok ? "unavailable" : answer.error });
      }
    } finally {
      if (receipt.changeRetries(-1)) memory.changed();
    }
  }

  function dismiss(round: NoticeTopic) {
    const saved = get(round);
    if (!saved) return true;
    if ("action" in saved ? saved.sending || saved.issue !== "denied" : saved.checking || saved.receipt.isRetrying()) {
      return false;
    }
    set(round);
    return true;
  }

  return {
    subscribe: memory.subscribe,
    getStorageRevision: memory.getRevision,
    listStored: () => memory.listStored(),
    discardStored: (id: number, status: Exclude<StoredStatus, "working">) => memory.discardStored(id, status),
    get,
    has: (round: NoticeTopic) => memory.has(checkout, round),
    earlier: (round: NoticeTopic) => memory.earlier(checkout, round),
    canCheck: () => !!call && active(),
    canCompose,
    loadRecipients, send, check, retry, dismiss,
  };
}
