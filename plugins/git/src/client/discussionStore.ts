import type {
  DiscussedReview, GitReviewAccessAction, GitReviewAccessAnswer, GitReviewFailure, ListedDiscussion, ReplySpan, ReviewAuthor, ReviewDiscussion, ReviewDiscussionPlace,
  ReviewDiscussionScope, ReviewPost, ReviewRound, ReviewThread,
} from "@keepdeck/plugin-api";
import type { BranchReviewFiles } from "./branchReviewFiles";
import {
  deletedPost, lastReplyOf, threadKey, type DeleteComment, type DiscussedThread, type DiscussionsView, type InlineDiscussions, type ReplyStart, type ShownThread, type ThreadKey, type ThreadPlace, type ThreadReplies,
} from "./branchReviewThreads";
import { readPlaces, type HeldPlaces, type ThreadSpot } from "./discussionPlaces";
import type { AssignmentChange, AssignmentChanges } from "./reviewModel";

/** What the list shows of a thread. Its text is read apart. */
export type ListedThread = Omit<ListedDiscussion, "reviewUid"> & Pick<DiscussedThread, "review"> & { key: ThreadKey };
/** A thread with its text. */
export type ReadThread = DiscussedThread & { key: ThreadKey; at: number };
/** A review to narrow the list to. */
export type ReviewChoice = {
  reviewUid: string;
  number: number;
  round: number;
  snapshot: string;
  author: ReviewAuthor;
  open: number;
  /** The commit its latest round shows. Undefined if it was not recorded. */
  commit?: string;
};
export type DiscussionFilter = {
  /** Undefined is every review of this branch and base. `unrecorded` is every
   * review that never said what it compared. */
  review?: ReviewChoice | "unrecorded";
  openOnly: boolean;
};
type Choices = { items: ReviewChoice[]; more: boolean };
export type DiscussionListView = Omit<DiscussionsView, "thread"> & {
  thread(key: ThreadKey): ReadThread | undefined;
  /** Where a known thread stands, to go on from it later. */
  spot(key: ThreadKey): ThreadSpot | undefined;
  /** Threads of this branch and base that are not closed. Undefined until read. */
  open?: number;
  /** The same for the reviews that belong to no known branch. */
  unrecorded?: number;
  filter: DiscussionFilter;
  items: readonly ListedThread[];
  /** There are threads before or after those shown. */
  newer: boolean;
  more: boolean;
  /** The first page has been read. */
  read: boolean;
  loading: boolean;
  failure?: GitReviewFailure;
  /** Where a thread stands in the list. Its number, from 1, and `total` are
   * there only while they are known for certain. */
  position(key: ThreadKey): { number?: number; total?: number; first: boolean; last: boolean } | undefined;
  /** Undefined until the panel asks for them. */
  reviews?: { branch: Choices; unrecorded: Choices };
};
export type BranchDiscussions = Omit<InlineDiscussions, "getSnapshot"> & {
  getSnapshot(): DiscussionListView;
  start(): () => void;
  /** The comparison is gone, and the right to show what was read with it. */
  comparisonLost(): void;
  /** Ask for the totals, and read again only what they say has changed. */
  refresh(): Promise<void>;
  setFilter(filter: DiscussionFilter): void;
  turn(where: "newer" | "more"): Promise<void>;
  /** The thread next to this one in the list, over the edge of what is held
   * and even when this one is held no more. Without one, the first. Its text
   * is read by then. Undefined at the end. */
  step(from: ThreadSpot | undefined, where: "newer" | "more"): Promise<ThreadKey | undefined>;
  readReviews(): Promise<void>;
  moreReviews(group: "branch" | "unrecorded"): Promise<void>;
};

// Of a list only what it shows is held. Texts are held for the threads on the
// page, and replies have as much of their own.
const listPages = 3;
const keptThreads = 64;
const keptCharacters = 1024 * 1024;
// As many as one request names.
const namedThreads = 16;
const replyLimit = 128;
const replyCharacters = 2 * 1024 * 1024;
const choiceLimit = 128;
// Three numbers for each page of replies ever read, so they outlive its text.
const markedThreads = 128;
const markedPages = 128;

type Item = ReadThread & { characters: number };
/** A run of whole pages, all from one state of the list. Any of its threads
 * can be read on from, so nothing is kept about the pages let go. */
type List = {
  id: object;
  of: ReviewDiscussionScope;
  openOnly: boolean;
  pages: ListedThread[][];
  /** How many threads stand before them, while that is known. */
  offset?: number;
  total?: number;
  newer: boolean;
  more: boolean;
  open?: number;
  revision?: number;
  loading?: boolean;
  failure?: GitReviewFailure;
};
type ReplyPage = ReplySpan & { rows: ReviewPost[]; characters: number };
/** `gone` is how many replies of the thread were deleted when the first of the
 * pages was asked for. */
type Replies = { pages: ReplyPage[]; ended: boolean; gone?: number; reading?: boolean; failure?: GitReviewFailure; full?: ThreadReplies["full"]; view?: ThreadReplies };
type Group = { of: ReviewDiscussionScope; items: ReviewChoice[]; revision?: number; next?: { revision: number; review: number } | null };

const unavailable = { ok: false, error: "unavailable" } as const;

function characters({ revision: { body, anchor } }: ReviewPost) {
  return body.length + (anchor?.quote.length ?? 0);
}

function whole(item: DiscussedThread & { at: number }): Item {
  const { message, threadId } = item.thread.root.revision;
  return { ...item, key: threadKey(message.reviewUid, threadId), characters: characters(item.thread.root) };
}

const spotOf = (item: ListedThread | Item): ThreadSpot => ({
  key: item.key, reviewUid: item.review.current.reviewUid, threadId: "thread" in item ? item.thread.root.revision.threadId : item.threadId,
  number: item.review.number, at: item.at });

/** The place of a thread known only by the page or the text it came with. */
function placeOfRead(item: ListedThread | Item): ThreadPlace | undefined {
  const { key, snapshot } = item;
  const span = "span" in item ? item.span : item.thread.root.revision.anchor;
  return span ? { key, path: span.path, side: span.side, first: span.lines.start, end: span.lines.end, snapshot } : undefined;
}

function choice({ current, number, snapshot, author, open, provenance }: DiscussedReview): ReviewChoice {
  return { reviewUid: current.reviewUid, number, round: current.number, snapshot, author, open, commit: provenance?.after ?? undefined };
}

const reviewsOf = (reviews: readonly DiscussedReview[]) => new Map(reviews.map(({ current, number, snapshot, assignment, provenance }) =>
  [current.reviewUid, { current, number, snapshot, assignment, provenance }]));

/** The one owner of published discussions for an open branch and base. Every
 * page is asked for by the person, and the threads stay those of the pair
 * whichever review is chosen for writing. */
export function createBranchDiscussions(
  access: BranchReviewFiles["reviewAccess"], of: Extract<ReviewDiscussionScope, { kind: "branch" }>, changes?: AssignmentChanges,
): BranchDiscussions {
  const unrecorded: ReviewDiscussionScope = { kind: "unrecorded" };
  const list = (scope: ReviewDiscussionScope, openOnly: boolean): List =>
    ({ id: {}, of: scope, openOnly, pages: [], offset: 0, newer: false, more: false });
  const group = (scope: ReviewDiscussionScope): Group => ({ of: scope, items: [] });
  let epoch: object | undefined;
  // The diff shows threads of the whole pair, so they stay when the panel
  // narrows its own list.
  let pair = list(of, false);
  let narrowed: List | undefined;
  let filter: DiscussionFilter = { openOnly: false };
  let loose: { open: number; revision: number } | undefined;
  let groups: { branch: Group; unrecorded: Group } | undefined;
  // The texts held, the most needed first.
  let kept = new Map<ThreadKey, Item>();
  // The state of both lists that they were last read in.
  let keptOf: string | undefined;
  let retained: readonly ShownThread[] = [];
  let drawn: readonly ThreadKey[] = [];
  // Held until the diff retains it as it does the others.
  let brought: ThreadKey | undefined;
  // Not asked for again by itself: there was no answer, no thread or no room.
  const refused = new Set<ThreadKey>();
  let reading: Promise<void> | undefined;
  let placed: HeldPlaces | undefined;
  const replies = new Map<ThreadKey, Replies>();
  // How many times texts were erased here. An answer asked for before the last
  // time may still hold one, so it is asked for again.
  let erasures = 0;
  // One page comes in at a time, so no more than one is ever held over the limit.
  let incoming = Promise.resolve();
  // Where the pages began, so that a person can return to one let go.
  const marks = new Map<ThreadKey, ReplyStart[]>();
  let refreshing: Promise<void> | undefined;
  let again = false;
  let places: readonly ThreadPlace[] = [];
  const listeners = new Set<() => void>();
  let view = build();

  function items(from: List | undefined) {
    return from ? from.pages.flat() : [];
  }

  function shown() {
    return narrowed ?? pair;
  }

  function listedThread(key: ThreadKey) {
    return [...items(narrowed), ...items(pair)].find(item => item.key === key);
  }

  function spot(key: ThreadKey): ThreadSpot | undefined {
    const known = placed?.threads.get(key);
    if (known) return known;
    const item = kept.get(key) ?? listedThread(key);
    return item && spotOf(item);
  }

  function build(): DiscussionListView {
    const all = new Map(kept);
    const extra = new Map<ThreadKey, { place: ThreadPlace; closed: boolean }>();
    // A page or a text can come before the places do, or from past the last
    // one held.
    for (const item of [...items(pair), ...items(narrowed), ...kept.values()]) {
      const place = placed?.threads.has(item.key) ? undefined : placeOfRead(item);
      if (place) extra.set(item.key, { place, closed: ("status" in item ? item : item.thread).status === "closed" });
    }
    const order = placed?.order ?? [];
    const next = extra.size ? [...order, ...[...extra.values()].map(({ place }) => place)] : order;
    if (next.length !== places.length || next.some((place, index) => place.key !== places[index].key)) places = next;
    const current = shown();
    const shownItems = items(current);
    const choices = ({ items, next }: Group): Choices => ({ items, more: !!next });
    return {
      places, complete: !!placed?.complete, closed: key => extra.get(key)?.closed ?? placed?.threads.get(key)?.open === false,
      thread: key => all.get(key), unread: key => refused.has(key), spot, replies: key => repliesView(all.get(key) ?? listedThread(key), replies.get(key)),
      open: pair.open, unrecorded: loose?.open, filter,
      items: shownItems, newer: current.newer, more: current.more, read: current.revision !== undefined,
      loading: !!current.loading, failure: current.failure,
      position(key) {
        const index = shownItems.findIndex(item => item.key === key);
        if (index < 0) return;
        return { number: current.offset === undefined ? undefined : current.offset + index + 1, total: current.total,
          first: !index && !current.newer, last: index === shownItems.length - 1 && !current.more };
      },
      reviews: groups && { branch: choices(groups.branch), unrecorded: choices(groups.unrecorded) },
    };
  }

  function repliesView(item: Item | ListedThread | undefined, value: Replies | undefined): ThreadReplies | undefined {
    if (!value) return;
    const { pages, ended, reading, failure, full } = value;
    const first = pages[0]?.first ?? 1;
    const last = first + pages.reduce((count, page) => count + page.rows.length, 0) - 1;
    const more = !ended || (item ? lastReplyOf(item) : 0) > last;
    const old = value.view;
    if (!old || old.more !== more) value.view = { first, rows: old?.rows ?? pages.flatMap(page => page.rows), more, reading, failure, full };
    return value.view;
  }

  function changedView() {
    view = build();
    for (const listener of listeners) listener();
  }

  function put(key: ThreadKey, patch: Partial<Replies>) {
    const old = replies.get(key) ?? { pages: [], ended: false };
    const next: Replies = { ...old, ...patch, view: undefined };
    // The rows are laid out again only when they are others.
    if (old.view && next.pages === old.pages) next.view = { ...old.view, reading: next.reading, failure: next.failure, full: next.full, more: !next.ended };
    replies.delete(key);
    replies.set(key, next);
  }

  /** Without a reply it takes none of the room there is for them, so it is
   * never let go for another. It stays only while it is read or open. */
  function dropEmpty(key: ThreadKey) {
    const value = replies.get(key);
    if (value && !value.pages.length && !value.reading && key !== brought && !retained.some(item => item.key === key)) replies.delete(key);
  }

  /** Keep one thread besides those that are open, in the place of the last. */
  function hold(key: ThreadKey) {
    const before = brought;
    brought = key;
    if (before !== undefined) dropEmpty(before);
  }

  function clear(failure?: GitReviewFailure) {
    pair = { ...list(of, false), failure };
    narrowed = undefined;
    filter = { openOnly: false };
    loose = undefined;
    groups = undefined;
    kept = new Map();
    keptOf = undefined;
    brought = undefined;
    refused.clear();
    reading = undefined;
    placed = undefined;
    replies.clear();
    marks.clear();
  }

  /** Undefined means that nothing may be done with the answer any more. */
  async function ask(action: GitReviewAccessAction) {
    const started = epoch;
    if (!started || !access) return;
    const answer = await access(action).catch(() => unavailable);
    if (epoch !== started) return;
    if (!answer.ok && answer.error === "denied") {
      // Every other answer on its way belongs to the access that is gone.
      epoch = {};
      clear("denied");
      changedView();
      return;
    }
    return answer;
  }

  /** False when the list was read anew, or narrowed otherwise, meanwhile. */
  function replace(next: List, id = next.id) {
    if (id === pair.id) pair = next;
    else if (id === narrowed?.id) narrowed = next;
    else return false;
    return true;
  }

  /** What the person is at, what is open, and then what has a row. */
  function wanted() {
    return new Set([...(brought ? [brought] : []), ...retained.map(({ key }) => key), ...drawn]);
  }

  /** Hold the texts that are needed, and while there is room those that were
   * needed last. */
  function keep(only = false) {
    const next = new Map<ThreadKey, Item>();
    const needed = wanted();
    let size = 0;
    for (const key of only ? needed : new Set([...needed, ...kept.keys()])) {
      const item = kept.get(key);
      if (!item || next.size >= keptThreads || size + item.characters > keptCharacters) continue;
      next.set(key, item);
      size += item.characters;
    }
    kept = next;
  }

  async function read({ of, openOnly }: Pick<List, "of" | "openOnly">, from?: { after: ReviewDiscussionPlace } | { before: ReviewDiscussionPlace }) {
    const answer = await ask({ kind: "discussions", of, openOnly, from });
    if (!answer) return;
    if (!answer.ok) return { failure: answer.error };
    const { result } = answer;
    if (result.kind !== "discussions") return { failure: "unavailable" as const };
    const reviews = reviewsOf(result.reviews);
    return { revision: result.revision, open: result.open, next: result.next,
      page: result.items.flatMap(({ reviewUid, ...item }): ListedThread[] => {
        const review = reviews.get(reviewUid);
        return review ? [{ ...item, key: threadKey(reviewUid, item.threadId), review }] : [];
      }) };
  }

  /** The texts of these threads, at most as many as one request names. Those
   * that are gone are left out. */
  async function readTexts(threads: readonly ThreadSpot[]) {
    const answer = await ask({ kind: "discussionsAt", threads: threads.map(({ reviewUid, at }) => ({ reviewUid, at })) });
    if (!answer?.ok || answer.result.kind !== "discussionsAt") return;
    const { result } = answer;
    const reviews = reviewsOf(result.reviews);
    return new Map(result.items.flatMap((item: ReviewDiscussion) => {
      const review = reviews.get(item.thread.root.revision.message.reviewUid);
      const read = review && whole({ ...item, review });
      return read ? [[read.key, read] as const] : [];
    }));
  }

  /** Read the texts that are needed and not held, until there are none. */
  function readMissing(): Promise<void> {
    if (reading) return reading;
    const started = epoch;
    const mine = (async () => {
      while (epoch && epoch === started) {
        const missing = [...wanted()].filter(key => !kept.has(key) && !refused.has(key)).flatMap(key => spot(key) ?? []).slice(0, namedThreads);
        if (!missing.length) return;
        const of = keptOf;
        const before = erasures;
        const found = await readTexts(missing);
        if (epoch !== started) return;
        // The others were read again meanwhile. These have to agree with them.
        if (found && (of !== keptOf || before !== erasures)) continue;
        for (const [key, item] of found ?? []) kept.set(key, item);
        keep();
        for (const { key } of missing) if (!kept.has(key)) refused.add(key);
        changedView();
      }
    })().finally(() => { if (reading === mine) reading = undefined; });
    return reading = mine;
  }

  /** Read the texts held again. One that is gone is let go here too, and one
   * that was erased meanwhile stays as it is. */
  async function readKept() {
    keep(true);
    const asked = [...kept.values()];
    for (let from = 0; from < asked.length; from += namedThreads) {
      const part = asked.slice(from, from + namedThreads);
      const found = await readTexts(part.map(spotOf));
      if (!found) return false;
      kept = new Map([...kept].flatMap(([key, item]) => {
        const now = part.includes(item) ? found.get(key) : item;
        return now ? [[key, now] as const] : [];
      }));
    }
    return true;
  }

  const placeOf = ({ number, at }: Pick<ThreadSpot, "number" | "at">, revision: number): ReviewDiscussionPlace => ({ revision, review: number, message: at });

  /** Read a list anew where it stands, as many pages as it holds and all from
   * one state. The caller shows it, together with what has to agree with it.
   * Nothing is tried a third time until it is asked for. */
  async function load(old: List, revision?: number): Promise<List | undefined> {
    // A page on its way for the old reading must not be added to this one.
    const from: List = { ...old, id: {}, loading: true };
    if (!replace(from, old.id)) return;
    changedView();
    const top = from.newer ? from.pages[0]?.[0] : undefined;
    const first = top && spotOf(top);
    const wanted = Math.max(1, from.pages.length);
    let failure: GitReviewFailure = "conflict";
    for (let attempt = 0; attempt < 2 && failure === "conflict"; attempt++) {
      let after: ReviewDiscussionPlace | undefined;
      if (first) {
        const now = attempt || revision === undefined ? (await total(from.of))?.revision : revision;
        if (now === undefined) return epoch ? { ...from, loading: false, failure: "unavailable" } : undefined;
        after = placeOf({ ...first, at: first.at - 1 }, now);
      }
      const fresh: List = { ...list(from.of, from.openOnly), id: from.id, newer: !!first, offset: first ? undefined : 0 };
      do {
        let answer = await read(fresh, after && { after });
        let back = false;
        if (first && answer && !answer.failure && !answer.page.length) {
          // All that stood from here on is gone. Show what stands before it.
          back = true;
          answer = await read(fresh, { before: placeOf(first, answer.revision) });
        }
        if (!answer) return;
        if (answer.failure) {
          failure = answer.failure;
          break;
        }
        fresh.pages.push(answer.page);
        if (back) {
          fresh.newer = !!answer.next;
          fresh.offset = answer.next ? undefined : 0;
        } else fresh.more = !!answer.next;
        fresh.open = answer.open;
        if (from.openOnly) fresh.total = answer.open;
        fresh.revision = answer.revision;
        after = back ? undefined : answer.next ?? undefined;
      } while (after && fresh.pages.length < wanted);
      // What was read before a change is of one state still.
      if (fresh.pages.length) return trim(fresh, "more");
    }
    return { ...from, loading: false, failure };
  }

  async function reload(old: List) {
    const fresh = await load(old);
    if (!fresh || !replace(fresh)) return;
    keep();
    changedView();
  }

  function trim(value: List, where: "newer" | "more"): List {
    let { pages, offset, newer, more } = value;
    if (!more && offset !== undefined) value = { ...value, total: offset + pages.flat().length };
    while (pages.length > listPages) {
      if (where === "more") {
        offset = offset === undefined ? undefined : offset + pages[0].length;
        pages = pages.slice(1);
        newer = true;
      } else {
        pages = pages.slice(0, -1);
        more = true;
      }
    }
    return { ...value, pages, offset, newer, more };
  }

  async function turn(where: "newer" | "more", again = false): Promise<void> {
    const from = shown();
    const held = items(from);
    const edge = where === "more" ? held[held.length - 1] : held[0];
    if (!epoch || from.loading || !from[where] || !edge || from.revision === undefined) return;
    replace({ ...from, loading: true, failure: undefined });
    changedView();
    const place = placeOf(spotOf(edge), from.revision);
    const answer = await read(from, where === "more" ? { after: place } : { before: place });
    if (!answer) return;
    if (answer.failure === "conflict") {
      const asked = filter;
      if (!replace({ ...from, loading: false })) return;
      await refresh();
      // The person asked for the next page, not for the same one again.
      if (!again && filter === asked && !shown().failure) await turn(where, true);
      return;
    }
    if (answer.failure) {
      if (replace({ ...from, loading: false, failure: answer.failure })) changedView();
      return;
    }
    const { page, next } = answer;
    const back = where === "newer";
    const pages = !page.length ? from.pages : back ? [page, ...from.pages] : [...from.pages, page];
    if (!replace(trim({ ...from, loading: false, failure: undefined, pages, [where]: !!next,
      offset: !back ? from.offset : !next ? 0 : from.offset === undefined ? undefined : from.offset - page.length }, where))) return;
    keep();
    changedView();
  }

  async function next(stood: ThreadSpot | undefined, where: "newer" | "more", again = false): Promise<ThreadKey | undefined> {
    if (shown().loading) await refreshing;
    if (!stood) {
      if (!items(shown()).length) await refresh();
      return items(shown())[0]?.key;
    }
    const { key } = stood;
    const held = () => items(shown()).findIndex(other => other.key === key);
    const beside = () => items(shown())[held() + (where === "more" ? 1 : -1)]?.key;
    if (held() >= 0) {
      if (!beside()) await turn(where);
      if (held() >= 0) return beside();
    }
    // It stands outside of what is held, or the filter leaves it out. Its
    // place is enough: what follows it is read, and the list moves there.
    const from = shown();
    if (from.loading || from.revision === undefined) return;
    const back = where === "newer";
    const place = placeOf(stood, from.revision);
    const answer = await read(from, back ? { before: place } : { after: place });
    if (!answer || shown() !== from) return;
    if (answer.failure) {
      if (answer.failure === "conflict") {
        await refresh();
        return again ? undefined : next(stood, where, true);
      }
      if (replace({ ...from, failure: answer.failure })) changedView();
      return;
    }
    const { page, next: beyond } = answer;
    if (!page.length) return;
    replace({ ...from, id: {}, pages: [page], offset: back && !beyond ? 0 : undefined, total: undefined,
      newer: back ? !!beyond : true, more: back ? true : !!beyond }, from.id);
    keep();
    changedView();
    return page[back ? page.length - 1 : 0].key;
  }

  async function step(from: ThreadSpot | undefined, where: "newer" | "more") {
    const key = await next(from, where);
    if (key === undefined || kept.has(key)) return key;
    hold(key);
    refused.delete(key);
    await readMissing();
    return key;
  }

  async function total(scope: ReviewDiscussionScope) {
    const answer = await ask({ kind: "openDiscussions", of: scope });
    return answer?.ok && answer.result.kind === "openDiscussions" ? answer.result : undefined;
  }

  /** What is shown together changes together: the count, the lists and the
   * threads kept for the diff. */
  async function check() {
    const started = epoch;
    const lost = () => epoch !== started;
    const found = pair.revision === undefined ? undefined : await total(of);
    if (lost()) return;
    const stale = !found || found.revision !== pair.revision || !!pair.failure;
    const fresh = stale ? await load(pair, found?.revision) : undefined;
    if (lost()) return;
    const unplaced = await total(unrecorded);
    if (lost()) return;
    let own: List | undefined;
    const seen = narrowed;
    if (seen && !seen.loading) {
      const now = seen.of === of ? (fresh ?? pair).revision
        : seen.of.kind === "unrecorded" ? unplaced?.revision : (await total(seen.of))?.revision;
      if (lost()) return;
      if (now !== seen.revision || seen.revision === undefined || seen.failure) own = await load(seen, now);
      if (lost()) return;
    }
    if (fresh) replace(fresh);
    if (own) replace(own);
    loose = unplaced ?? loose;
    const now = JSON.stringify([pair.revision, loose?.revision]);
    if (now !== keptOf && await readKept()) keptOf = now;
    if (lost()) return;
    refused.clear();
    releaseStale();
    changedView();
    void readMissing();
    incoming = incoming.then(readDeleted);
    if (pair.revision !== undefined && (placed?.revision ?? -1) < pair.revision) {
      const now = await readPlaces(ask, of, placed, pair.revision);
      if (lost()) return;
      if (now) {
        placed = now;
        changedView();
      }
    }
    if (groups && (groups.branch.revision !== pair.revision || groups.unrecorded.revision !== loose?.revision)) await readReviews();
  }

  /** A call during another one is answered by one more pass, never by many. */
  function refresh() {
    again = true;
    refreshing ??= (async () => {
      while (again && epoch) {
        again = false;
        await check();
      }
    })().finally(() => { refreshing = undefined; });
    return refreshing;
  }

  async function readGroup(name: "branch" | "unrecorded", more: boolean) {
    const old = groups?.[name];
    if (!old || (more && !old.next)) return;
    const answer = await ask({ kind: "discussedReviews", of: old.of, after: more ? old.next ?? undefined : undefined });
    if (!groups || groups[name] !== old || !answer) return;
    if (!answer.ok) {
      if (more && answer.error === "conflict") return readGroup(name, false);
      return;
    }
    if (answer.result.kind !== "discussedReviews") return;
    const { items, next, revision } = answer.result;
    const read = items.map(choice);
    groups = { ...groups, [name]: { ...old, revision, next, items: more ? [...old.items, ...read].slice(-choiceLimit) : read } };
    changedView();
  }

  async function readReviews() {
    groups ??= { branch: group(of), unrecorded: group(unrecorded) };
    await readGroup("branch", false);
    await readGroup("unrecorded", false);
  }

  function mark(key: ThreadKey, { first, start, rows }: ReplyPage) {
    const old = marks.get(key) ?? [];
    marks.delete(key);
    marks.set(key, [...old.filter(item => item.first !== first), { first, start, count: rows.length }].slice(-markedPages));
    if (marks.size > markedThreads) for (const oldest of marks.keys()) {
      marks.delete(oldest);
      break;
    }
  }

  /** Make room for a page just read. Those nobody has open go first, then the
   * far side of its own thread, and last what the other open threads have out
   * of view. What is in view stays: false when that leaves no room, and then
   * nothing was let go. */
  function makeRoom(key: ThreadKey, own: ReplyPage[], ended: boolean, arrived: ReplyPage, where: "earlier" | "later") {
    const held = new Map([...replies].map(([other, { pages }]) => [other, [...pages]]));
    held.set(key, [...own]);
    const shown = new Map(retained.map(item => [item.key, item]));
    let count = 0;
    let size = 0;
    for (const pages of held.values()) for (const page of pages) {
      count += page.rows.length;
      size += page.characters;
    }
    const full = () => count > replyLimit || size > replyCharacters;
    /** How many replies lie between a page and those in view. */
    const away = (other: ThreadKey, page: ReplyPage) => {
      const { first, last } = shown.get(other) ?? {};
      if (first === undefined || last === undefined) return Infinity;
      return Math.max(page.first - last, first - (page.first + page.rows.length - 1), 0);
    };
    const shorten = (other: ThreadKey, side: "first" | "last") => {
      const page = side === "first" ? held.get(other)?.shift() : held.get(other)?.pop();
      count -= page?.rows.length ?? 0;
      size -= page?.characters ?? 0;
    };
    for (const [other, pages] of held) if (other !== key && !shown.has(other)) while (full() && pages.length) shorten(other, "last");
    const mine = held.get(key) ?? [];
    for (const side = where === "later" ? "first" : "last"; full() && mine.length > 1;) {
      const page = side === "first" ? mine[0] : mine[mine.length - 1];
      if (page === arrived || !away(key, page)) break;
      shorten(key, side);
    }
    for (const { key: other } of [...retained].reverse()) {
      const pages = other === key ? [] : held.get(other) ?? [];
      while (full() && pages.length) {
        const before = away(other, pages[0]);
        const after = away(other, pages[pages.length - 1]);
        if (!Math.max(before, after)) break;
        shorten(other, before > after ? "first" : "last");
      }
    }
    if (full()) return false;
    for (const [other, pages] of held) {
      const old = replies.get(other);
      if (!old || other === key || pages.length === old.pages.length) continue;
      if (!pages.length && !old.reading) replies.delete(other);
      else put(other, { pages, ended: old.ended && pages[pages.length - 1] === old.pages[old.pages.length - 1] });
    }
    put(key, { pages: mine, ended: ended && mine[mine.length - 1] === own[own.length - 1] });
    return true;
  }

  function readReplies(key: ThreadKey, where: "latest" | "earlier" | "later", near = Infinity, page?: ReplyStart): Promise<void> {
    const old = replies.get(key);
    if (!epoch || !spot(key) || old?.reading || (where !== "latest" && !old?.pages.length)) return Promise.resolve();
    const started = epoch;
    put(key, { reading: true, failure: undefined, full: undefined, gone: old?.pages.length ? old.gone : goneFrom(key) });
    changedView();
    incoming = incoming.then(() => epoch === started ? readPage(key, where, near, page) : undefined);
    return incoming;
  }

  async function readPage(key: ThreadKey, where: "latest" | "earlier" | "later", near: number, page?: ReplyStart) {
    const known = spot(key);
    const held = replies.get(key)?.pages;
    const done = (patch: Partial<Replies>) => {
      put(key, { ...patch, reading: false });
      dropEmpty(key);
      changedView();
    };
    if (!held) return;
    // Another page took its room, or its thread, while this one waited.
    if (!known || (where !== "latest" && !held.length)) return done({});
    const { reviewUid, threadId } = known;
    const first = held[0];
    const last = held[held.length - 1];
    const has = ({ first, count }: ReplyStart) => first <= near && near < first + count;
    const marked = near === Infinity ? undefined : marks.get(key)?.find(has);
    const after = where === "later" ? last.end : where === "earlier" ? undefined : marked ? marked.start - 1
      : last && near === last.first + last.rows.length ? last.end : undefined;
    const before = where === "earlier" || (after === undefined && first && near === first.first - 1) ? first.start : undefined;
    const from = after ?? (before === undefined && page && has(page) ? page.start - 1 : undefined);
    let answer: GitReviewAccessAnswer | undefined;
    let asked: number;
    do {
      asked = erasures;
      answer = await ask({ kind: "review", reviewUid, page: from !== undefined
        ? { kind: "replies", threadId, after: from } : { kind: "earlierReplies", threadId, before } });
    } while (answer && asked !== erasures);
    const now = replies.get(key);
    if (!answer || !now) return;
    const result = answer.ok && answer.result.kind === "review" && answer.result.items.kind === "replies" ? answer.result : undefined;
    if (!result || result.items.kind !== "replies") return done({ failure: answer.ok ? "unavailable" : answer.error });
    // Each reply repeats the quotation of its thread, which is held with it.
    const rows = result.items.rows.map(post => ({ ...post, revision: { ...post.revision, anchor: null } }));
    const arrived = result.span && { ...result.span, rows, characters: rows.reduce((size, post) => size + characters(post), 0) };
    const ended = from !== undefined ? !result.next : where === "earlier" ? now.ended : before === undefined;
    if (!arrived) return done({ ended });
    mark(key, arrived);
    const pages = where === "latest" ? [arrived] : where === "earlier" ? [arrived, ...now.pages] : [...now.pages, arrived];
    const side = where === "latest" ? before === undefined ? "later" : "earlier" : where;
    done(makeRoom(key, pages, ended, arrived, side) ? {} : { full: side });
  }

  function patchItems(patch: <T extends Item | ListedThread>(item: T) => T) {
    const all = (from: List): List => ({ ...from, pages: from.pages.map(page => page.map(item => patch(item))) });
    pair = all(pair);
    narrowed = narrowed && all(narrowed);
    kept = new Map([...kept].map(([key, item]) => [key, patch(item)]));
    changedView();
  }

  /** The person's own step is shown at once, wherever the thread is. */
  function decided(key: ThreadKey, thread: ReviewThread) {
    const { status, closure, version } = thread;
    const spot = placed?.threads.get(key);
    if (placed && spot) placed = { ...placed, threads: new Map(placed.threads).set(key, { ...spot, open: status !== "closed" }) };
    patchItems(item => {
      if (item.key !== key || version <= ("thread" in item ? item.thread.version : item.version)) return item;
      return "thread" in item ? { ...item, thread: item.thread.root.deleted ? { ...thread, root: item.thread.root } : thread } : { ...item, status, closure, version };
    });
  }

  const textOf = (key: ThreadKey) => kept.get(key) ?? listedThread(key);

  function goneFrom(key: ThreadKey) {
    const item = textOf(key);
    return item?.lastReply === undefined ? undefined : item.lastReply - item.replies;
  }

  /** Whether some of the replies held may have been deleted since they were
   * read: there are more deleted ones now, or nothing here to tell. */
  function stale(key: ThreadKey, { pages, gone }: Replies) {
    if (!pages.length) return false;
    const now = goneFrom(key);
    return now === undefined ? !textOf(key) : now !== gone;
  }

  /** Let go of deleted texts wherever they are held, and of every answer that
   * was asked for before. Nothing moves, and the counts come with the next
   * reading. */
  function erase(key: ThreadKey, messages: ReadonlySet<string>, root = false) {
    erasures++;
    const left = (post: ReviewPost) => messages.has(post.revision.message.messageId) ? deletedPost(post) : post;
    if (root) {
      // As a new list it takes in nothing that was being read for the old one.
      const without = (from: List): List => ({ ...from, id: {}, loading: false, pages: from.pages.map(page =>
        page.map(item => item.key === key ? { ...item, deleted: true, preview: "", cut: false } : item)) });
      pair = without(pair);
      narrowed = narrowed && without(narrowed);
      const item = kept.get(key);
      if (item) kept = new Map(kept).set(key, { ...item, thread: { ...item.thread, root: left(item.thread.root) } });
    }
    const held = replies.get(key);
    if (held?.pages.length) put(key, { pages: held.pages.map(page => {
      const rows = page.rows.map(left);
      return { ...page, rows, characters: rows.reduce((size, post) => size + characters(post), 0) };
    }) });
    changedView();
  }

  /** What nobody has open is read again when it is opened. */
  function releaseStale() {
    for (const [key, value] of [...replies]) {
      if (!value.reading && stale(key, value) && !retained.some(item => item.key === key)) replies.delete(key);
    }
  }

  /** Replies that are open stay where they are. Only which of them were
   * deleted elsewhere is asked, and only of a thread that may have lost any. */
  async function readDeleted() {
    for (const [key, value] of [...replies]) {
      const known = spot(key);
      if (!known || !stale(key, value)) continue;
      const { pages } = value;
      const now = goneFrom(key);
      const deleted = new Set<string>();
      const { end } = pages[pages.length - 1];
      let after = pages[0].start - 1;
      while (after < end) {
        const answer = await ask({ kind: "review", reviewUid: known.reviewUid, page: { kind: "replies", threadId: known.threadId, after } });
        if (!answer) return;
        const result = answer.ok && answer.result.kind === "review" && answer.result.items.kind === "replies" ? answer.result : undefined;
        // Asked again with the next reading.
        if (!result?.span || result.items.kind !== "replies" || result.span.end <= after) break;
        for (const post of result.items.rows) if (post.deleted) deleted.add(post.revision.message.messageId);
        after = result.span.end;
      }
      if (deleted.size) erase(key, deleted);
      if (after >= end && replies.has(key)) put(key, { gone: now });
    }
  }

  const remove: DeleteComment = async ({ revision: { message, threadId, isReply } }) => {
    const answer = await ask({ kind: "deleteComment", message });
    if (!answer) return "denied";
    if (!answer.ok) return answer.error;
    erase(threadKey(message.reviewUid, threadId), new Set([message.messageId]), !isReply);
    void refresh();
  };

  const assigned: AssignmentChange = ({ reviewUid }: ReviewRound, assignment) => {
    if (!epoch) return;
    patchItems(item => item.review.current.reviewUid === reviewUid ? { ...item, review: { ...item.review, assignment } } : item);
    void refresh();
  };

  return {
    subscribe(listener) {
      listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    getSnapshot: () => view,
    start() {
      epoch = {};
      changes?.listeners.add(assigned);
      return () => {
        epoch = undefined;
        changes?.listeners.delete(assigned);
        clear();
        retained = [];
        drawn = [];
        view = build();
      };
    },
    comparisonLost() {
      if (!epoch) return;
      epoch = {};
      clear("denied");
      changedView();
    },
    refresh,
    setFilter(next) {
      filter = next;
      const scope: ReviewDiscussionScope = next.review === "unrecorded" ? unrecorded
        : next.review ? { kind: "review", reviewUid: next.review.reviewUid } : of;
      narrowed = next.review || next.openOnly ? list(scope, next.openOnly) : undefined;
      keep();
      changedView();
      if (narrowed) void reload(narrowed);
    },
    turn: where => turn(where),
    step,
    readReviews,
    moreReviews: name => readGroup(name, true),
    retainReplies(shown) {
      const same = shown.length === retained.length && shown.every(({ key }, index) => key === retained[index].key);
      const left = same ? [] : retained;
      retained = shown;
      // Scrolling within the same threads asks nothing more of their roots.
      if (same) return;
      if (shown.some(({ key }) => key === brought)) brought = undefined;
      for (const { key } of left) dropEmpty(key);
      void readMissing();
    },
    drawThreads(keys) {
      if (keys.length === drawn.length && keys.every((key, index) => key === drawn[index])) return;
      drawn = keys;
      // One that comes back to the page is tried once more.
      const needed = wanted();
      for (const key of refused) if (!needed.has(key)) refused.delete(key);
      void readMissing();
    },
    retryThreads() {
      refused.clear();
      changedView();
      void readMissing();
    },
    openReplies(key, near, page) { void readReplies(key, "latest", near, page); },
    replyPage: (key, number) => marks.get(key)?.find(({ first, count }) => first <= number && number < first + count),
    latestReplies: key => { void readReplies(key, "latest"); },
    moreReplies: (key, where) => { void readReplies(key, where); },
    bring(key, item) {
      const { at } = item;
      if (!epoch || at === undefined) return;
      hold(key);
      kept = new Map(kept).set(key, whole({ ...item, at }));
      changedView();
      void readKept().then(changedView);
    },
    remove: access && remove,
    changed(key, thread) {
      if (thread) decided(key, thread);
      const known = view.replies(key);
      const item = view.thread(key);
      const atEnd = known ? !known.more : !!item && lastReplyOf(item) === 0;
      void refresh().then(() => atEnd ? readReplies(key, replies.get(key)?.pages.length ? "later" : "latest") : undefined);
    },
  };
}
