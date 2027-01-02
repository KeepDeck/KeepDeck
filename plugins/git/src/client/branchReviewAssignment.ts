import type {
  GitReviewAction, GitReviewFailure, ReviewAssignment, ReviewRecipient, ReviewRound, ReviewSummary,
} from "@keepdeck/plugin-api";
import type { BranchReviewFiles } from "./branchReviewFiles";
import { sameRound } from "./branchReviewModel";
import { AssignmentChanges, type AssignmentChange } from "./reviewModel";

type Target = { reviewUid: string; snapshot: string; expected?: ReviewRound };
type AssignmentState = {
  busy: boolean;
  review?: ReviewSummary;
  assignment?: ReviewAssignment | null;
  seats: ReviewRecipient[];
  failure?: GitReviewFailure;
  updated?: "assigned" | "removed";
};
const empty: AssignmentState = { busy: false, seats: [] };

/** A single picker per branch comparison. Retain at most the open target
 * and one outstanding request. Reopening while busy replaces the next read. */
export function createBranchReviewAssignment(
  files: Pick<BranchReviewFiles, "review">, changes = new AssignmentChanges(),
) {
  let target: Target | undefined;
  let state = empty;
  let pending = false;
  let reload = false;
  let revision = 0;
  let seatIds = new Set<string>();
  const listeners = new Set<() => void>();

  function set(next: AssignmentState) {
    if (next.seats !== state.seats) seatIds = new Set(next.seats.map(seat => seat.assignmentUuid));
    state = next;
    for (const listener of listeners) listener();
  }

  const changed: AssignmentChange = (current, assignment) => {
    if (target?.reviewUid !== current.reviewUid) return;
    revision++;
    const latest = sameRound(state.review?.current, current) ? assignment : undefined;
    set({ ...state, updated: undefined, assignment: state.failure ? undefined : latest,
      failure: state.failure ?? (latest === undefined ? "conflict" : undefined) });
  };

  function send(opened: Target, action: GitReviewAction) {
    return files.review(undefined, opened.snapshot, action, () => action.kind === "assign" || target === opened)
      .catch(() => ({ ok: false, error: "unavailable" } as const));
  }

  function run(work: () => Promise<void>) {
    pending = true;
    return work().finally(() => {
      pending = false;
      void read();
    });
  }

  function read() {
    const opened = target;
    if (!opened || !reload || pending) return;
    reload = false;
    const { reviewUid, expected } = opened;
    const reading = revision;
    return run(() => changes.track(reviewUid, async () => {
      const answer = await send(opened, { kind: "review", reviewUid, page: { kind: "rounds", after: 0 } });
      if (target !== opened) return;
      if (!answer.ok) return set({ ...empty, failure: answer.error });
      const { result } = answer;
      if (answer.snapshot !== opened.snapshot || result.kind !== "review" || result.items.kind !== "rounds" ||
          result.review.current.reviewUid !== reviewUid || (expected && !sameRound(expected, result.review.current))) {
        return set({ ...empty, failure: "conflict" });
      }
      const latest = changes.confirm(reviewUid, result.assignment);
      const assignment = reading === revision || state.assignment !== undefined ? latest : undefined;
      set({ busy: false, review: result.review, seats: answer.recipients, assignment,
        failure: assignment === undefined ? "conflict" : undefined });
    }));
  }

  function refresh() {
    if (!target || (state.busy && !reload)) return;
    reload = true;
    set({ ...empty, busy: true });
    return read();
  }

  function assign(assignmentUuid: string | null) {
    const opened = target;
    const { review, assignment, busy, seats } = state;
    if (!opened || !review || pending || busy || assignment === undefined ||
        (assignmentUuid === null ? !assignment?.assignmentUuid :
          assignmentUuid === assignment?.assignmentUuid || !seatIds.has(assignmentUuid))) return;
    let failure: GitReviewFailure | undefined;
    let roster = seats;
    set({ ...state, busy: true, failure: undefined, updated: undefined });
    return run(async () => {
      const updated = await changes.assign(review.current, assignment, assignmentUuid, changed, async action => {
        const answer = await send(opened, action);
        if (!answer.ok || answer.snapshot !== opened.snapshot || answer.result.kind !== "assignment") {
          failure = answer.ok ? "conflict" : answer.error;
          return;
        }
        roster = answer.recipients;
        return answer.result.assignment;
      });
      if (target !== opened) return;
      set({ busy: false, review, assignment: failure ? undefined : updated, seats: roster, failure,
        updated: !failure && updated?.assignmentUuid === assignmentUuid ? assignmentUuid ? "assigned" : "removed" : undefined });
    });
  }

  return {
    subscribe(listener: () => void) { listeners.add(listener); return () => { listeners.delete(listener); }; },
    getSnapshot: () => state,
    open(reviewUid: string, snapshot: string, expected?: ReviewRound) {
      const opened = { reviewUid, snapshot, expected };
      target = opened;
      changes.listeners.add(changed);
      reload = true;
      set({ ...empty, busy: true });
      void read();
      return () => {
        if (target !== opened) return;
        target = undefined;
        reload = false;
        changes.listeners.delete(changed);
        set(empty);
      };
    },
    refresh,
    assign,
  };
}

export type BranchReviewAssignment = ReturnType<typeof createBranchReviewAssignment>;
