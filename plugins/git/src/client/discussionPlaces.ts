import type { GitReviewAccessAction, GitReviewAccessAnswer, GitReviewResult, ReviewDiscussionPlace, ReviewDiscussionScope } from "@keepdeck/plugin-api";
import { threadKey, type ThreadKey, type ThreadPlace } from "./branchReviewThreads";

/** Where a thread stands in the list: enough to read it, or on from it. */
export type ThreadSpot = { key: ThreadKey; reviewUid: string; threadId: string; number: number; at: number };
type Placed = ThreadSpot & { place: ThreadPlace; open: boolean };
/** Where the threads of a branch stand, without a word of them. */
export type HeldPlaces = {
  /** The state they are of. */
  revision: number;
  /** False when there were more than are held. */
  complete: boolean;
  threads: ReadonlyMap<ThreadKey, Placed>;
  /** In the order of the list. The same array until one comes, goes or moves. */
  order: readonly ThreadPlace[];
  /** What they take of the limit. */
  characters: number;
};
type Page = Extract<GitReviewResult, { kind: "discussionPlaces" }>;
type Reading = HeldPlaces & { edit?: Map<ThreadKey, Placed> };
/** Undefined means that nothing may be done with the answer any more. */
type Ask = (action: GitReviewAccessAction) => Promise<GitReviewAccessAnswer | undefined>;

const placeLimit = 4096;
const placeCharacters = 1024 * 1024;
// Past so many pages of changes it costs less to read everything again.
const changePages = 8;

const sizeOf = ({ key, place: { path, snapshot } }: Placed) =>
  key.length + (typeof path === "string" ? path : path.bytes).length + snapshot.length;

const inOrder = (a: ThreadSpot, b: ThreadSpot) => b.number - a.number || a.at - b.at;

/** Put `added`, in order themselves, where they belong among the others. */
function merge(order: readonly ThreadPlace[], added: readonly Placed[], threads: HeldPlaces["threads"]) {
  const merged: ThreadPlace[] = [];
  let next = 0;
  for (const place of order) {
    const item = threads.get(place.key);
    while (item && next < added.length && inOrder(added[next], item) < 0) merged.push(added[next++].place);
    merged.push(place);
  }
  for (; next < added.length; next++) merged.push(added[next].place);
  return merged;
}

/** Take a page in. What is held is copied only when the page changes it. */
function take(reading: Reading, { left, items }: Page, changes: boolean) {
  const edit = () => {
    reading.edit ??= new Map(reading.threads);
    reading.threads = reading.edit;
    return reading.edit;
  };
  const numbers = new Set(left);
  const gone = left.length ? [...reading.threads.values()].filter(({ number }) => numbers.has(number)) : [];
  if (gone.length) {
    const threads = edit();
    for (const item of gone) {
      threads.delete(item.key);
      reading.characters -= sizeOf(item);
    }
    reading.order = reading.order.filter(({ key }) => threads.has(key));
  }
  const added: Placed[] = [];
  for (const { reviewUid, number, snapshot, threads } of items) for (const { threadId, at, open, span } of threads) {
    const key = threadKey(reviewUid, threadId);
    const known = reading.threads.get(key);
    if (known) {
      // What a thread was started on never changes.
      if (known.open !== open) edit().set(key, { ...known, open });
      continue;
    }
    const item: Placed = { key, reviewUid, threadId, number, at, open,
      place: { key, path: span.path, side: span.side, first: span.lines.start, end: span.lines.end, snapshot } };
    const size = sizeOf(item);
    if (reading.threads.size >= placeLimit || reading.characters + size > placeCharacters) {
      reading.complete = false;
      continue;
    }
    edit().set(key, item);
    reading.characters += size;
    added.push(item);
  }
  if (!added.length) return;
  // Changes come in the order they were made, and everything in that of the list.
  if (changes) added.sort(inOrder);
  reading.order = merge(reading.order, added, reading.threads);
}

/** The places as they are now. They are read once, and after that only what
 * has changed since. Undefined when that came to nothing: the old ones stay. */
export async function readPlaces(ask: Ask, of: ReviewDiscussionScope, held: HeldPlaces | undefined, latest: number): Promise<HeldPlaces | undefined> {
  async function page(since: number | undefined, after: ReviewDiscussionPlace | undefined) {
    const answer = await ask({ kind: "discussionPlaces", of, since, after });
    if (!answer) return "failed" as const;
    if (!answer.ok) return answer.error === "conflict" ? "conflict" as const : "failed" as const;
    return answer.result.kind === "discussionPlaces" ? answer.result : "failed" as const;
  }

  async function everything() {
    const reading: Reading = { revision: 0, complete: true, characters: 0, threads: new Map(), order: [] };
    let after: ReviewDiscussionPlace | undefined;
    let until = 0;
    do {
      const found = await page(undefined, after);
      if (typeof found === "string") return;
      if (!after) reading.revision = found.revision;
      until = found.revision;
      take(reading, found, false);
      after = found.next ?? undefined;
    } while (after && reading.complete && reading.threads.size < placeLimit);
    if (after) reading.complete = false;
    return { reading, until };
  }

  /** False when it has to be read from the start. */
  async function follow(reading: Reading, until: number, anew: boolean) {
    // What changes while the changes are read takes one pass more. What
    // changes during that one is asked for the next time.
    for (let pass = 0; pass < 2 && reading.revision < until; pass++) {
      let after: ReviewDiscussionPlace | undefined;
      let first: number | undefined;
      let pages = 0;
      do {
        const found = await page(reading.revision, after);
        if (found === "failed") return;
        if (found === "conflict" || ++pages > changePages) return false;
        // Room was made for some of those left out before.
        if (!anew && found.left.length && !reading.complete) return false;
        first ??= found.revision;
        until = found.revision;
        take(reading, found, true);
        after = found.next ?? undefined;
      } while (after);
      reading.revision = first;
    }
    return true;
  }

  for (let from = held, attempt = 0; attempt < 2; attempt++, from = undefined) {
    const started = from ? { until: latest, reading: { ...from } as Reading } : await everything();
    if (!started) return;
    const { reading, until } = started;
    const done = await follow(reading, until, !from);
    if (done === undefined) return;
    if (!done) continue;
    const { revision, complete, threads, order, characters } = reading;
    return { revision, complete, threads, order, characters };
  }
}
