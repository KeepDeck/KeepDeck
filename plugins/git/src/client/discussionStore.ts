import type {
  DiscussedReview, GitReviewAccessAction, GitReviewFailure, ReplySpan, ReviewAuthor, ReviewDiscussion, ReviewDiscussionPlace,
  ReviewDiscussionScope, ReviewPost, ReviewRound,
} from "@keepdeck/plugin-api";
import type { BranchReviewFiles } from "./branchReviewFiles";
import {
  threadKey, type DiscussedThread, type DiscussionsView, type InlineDiscussions, type ReplyStart, type ShownThread, type ThreadKey, type ThreadPlace, type ThreadReplies,
} from "./branchReviewThreads";
import type { AssignmentChange, AssignmentChanges } from "./reviewModel";

export type ListedThread = DiscussedThread & { key: ThreadKey; at: number };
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
  thread(key: ThreadKey): ListedThread | undefined;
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
   * and even when this one is held no more. Without a thread, the first.
   * Undefined at the end. */
  step(from: DiscussedThread | undefined, where: "newer" | "more"): Promise<ThreadKey | undefined>;
  readReviews(): Promise<void>;
  moreReviews(group: "branch" | "unrecorded"): Promise<void>;
};

// The list, a narrowed list and the threads open in the diff share 128
// threads and 2 Mi characters. Replies have as much of their own.
const listPages = 3;
const listCharacters = 768 * 1024;
const keptThreads = 32;
const keptCharacters = 512 * 1024;
// As many as one request names.
const namedThreads = 16;
const replyLimit = 128;
const replyCharacters = 2 * 1024 * 1024;
const choiceLimit = 128;
// Three numbers for each page of replies ever read, so they outlive its text.
const markedThreads = 128;
const markedPages = 128;

type Item = ListedThread & { characters: number; place?: ThreadPlace };
/** A run of whole pages, all from one state of the list. Any of its threads
 * can be read on from, so nothing is kept about the pages let go. */
type List = {
  id: object;
  of: ReviewDiscussionScope;
  openOnly: boolean;
  pages: Item[][];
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
type Replies = { pages: ReplyPage[]; ended: boolean; reading?: boolean; failure?: GitReviewFailure; full?: ThreadReplies["full"]; view?: ThreadReplies };
type Group = { of: ReviewDiscussionScope; items: ReviewChoice[]; revision?: number; next?: { revision: number; review: number } | null };

const unavailable = { ok: false, error: "unavailable" } as const;
const sum = (values: Iterable<{ characters: number }>) => {
  let total = 0;
  for (const { characters } of values) total += characters;
  return total;
};

function characters({ revision: { body, anchor } }: ReviewPost) {
  return body.length + (anchor?.quote.length ?? 0);
}

function listed(item: DiscussedThread & { at: number }): Item {
  const { thread, snapshot } = item;
  const { message, threadId, anchor } = thread.root.revision;
  const key = threadKey(message.reviewUid, threadId);
  return { ...item, key, characters: characters(thread.root),
    place: anchor ? { key, path: anchor.path, side: anchor.side, first: anchor.lines.start, end: anchor.lines.end, snapshot } : undefined };
}

function choice({ current, number, snapshot, author, open, provenance }: DiscussedReview): ReviewChoice {
  return { reviewUid: current.reviewUid, number, round: current.number, snapshot, author, open, commit: provenance?.after ?? undefined };
}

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
  let kept = new Map<ThreadKey, Item>();
  // The state of both lists that the kept threads were last read in.
  let keptOf: string | undefined;
  let retained: readonly ShownThread[] = [];
  // Held until the diff retains it as it does the others.
  let brought: ThreadKey | undefined;
  const replies = new Map<ThreadKey, Replies>();
  // One page comes in at a time, so no more than one is ever held over the limit.
  let incoming = Promise.resolve();
  // Where the pages began, so that a person can return to one let go.
  const marks = new Map<ThreadKey, ReplyStart[]>();
  let known: ReadonlyMap<ThreadKey, Item> = new Map();
  let refreshing: Promise<void> | undefined;
  let again = false;
  let places: ThreadPlace[] = [];
  const listeners = new Set<() => void>();
  let view = build();

  function items(from: List | undefined) {
    return from ? from.pages.flat() : [];
  }

  function shown() {
    return narrowed ?? pair;
  }

  function build(): DiscussionListView {
    const all = new Map<ThreadKey, Item>(kept);
    for (const item of [...items(pair), ...items(narrowed)]) all.set(item.key, item);
    known = all;
    const next = [...all.values()].flatMap(item => item.place ? [item.place] : []);
    if (next.length !== places.length || next.some((place, index) => place.key !== places[index].key)) places = next;
    const current = shown();
    const shownItems = items(current);
    const choices = ({ items, next }: Group): Choices => ({ items, more: !!next });
    return {
      places, complete: pair.revision !== undefined && !pair.newer && !pair.more, thread: key => all.get(key), replies: key => repliesView(all.get(key), replies.get(key)),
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

  function repliesView(item: Item | undefined, value: Replies | undefined): ThreadReplies | undefined {
    if (!value) return;
    const { pages, ended, reading, failure, full } = value;
    const first = pages[0]?.first ?? 1;
    const last = first + pages.reduce((count, page) => count + page.rows.length, 0) - 1;
    const more = !ended || (item?.replies ?? 0) > last;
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

  function clear(failure?: GitReviewFailure) {
    pair = { ...list(of, false), failure };
    narrowed = undefined;
    filter = { openOnly: false };
    loose = undefined;
    groups = undefined;
    kept = new Map();
    keptOf = undefined;
    brought = undefined;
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

  /** The threads open in the diff outlive the page that brought them. */
  function keep() {
    const listed = new Map([...items(pair), ...items(narrowed)].map(item => [item.key, item]));
    const next = new Map<ThreadKey, Item>();
    let size = 0;
    for (const key of [...(brought ? [brought] : []), ...retained.map(({ key }) => key)]) {
      const item = listed.has(key) ? undefined : known.get(key);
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
    const reviews = new Map(result.reviews.map(({ current, number, snapshot, assignment, provenance }) =>
      [current.reviewUid, { current, number, snapshot, assignment, provenance }]));
    return { revision: result.revision, open: result.open, next: result.next,
      page: result.items.flatMap((item: ReviewDiscussion) => {
        const review = reviews.get(item.thread.root.revision.message.reviewUid);
        return review ? listed({ ...item, review }) : [];
      }) };
  }

  /** Read again the threads that stand on no page of the lists, each from its
   * own place. One that is gone is let go here too. */
  async function readKept() {
    const asked = [...kept.values()];
    for (let from = 0; from < asked.length; from += namedThreads) {
      const part = asked.slice(from, from + namedThreads);
      const answer = await read({ of: { kind: "threads", threads: part.map(({ review, at }) => ({ reviewUid: review.current.reviewUid, at })) },
        openOnly: false });
      if (!answer || answer.failure) return false;
      const found = new Map(answer.page.map(item => [item.key, item]));
      kept = new Map([...kept].flatMap(([key, item]) => {
        const now = part.includes(item) ? found.get(key) : item;
        return now ? [[key, now] as const] : [];
      }));
    }
    return true;
  }

  const placeOf = ({ review, at }: Pick<Item, "review" | "at">, revision: number): ReviewDiscussionPlace => ({ revision, review: review.number, message: at });

  /** Read a list anew where it stands, as many pages as it holds and all from
   * one state. The caller shows it, together with what has to agree with it.
   * Nothing is tried a third time until it is asked for. */
  async function load(old: List, revision?: number): Promise<List | undefined> {
    // A page on its way for the old reading must not be added to this one.
    const from: List = { ...old, id: {}, loading: true };
    if (!replace(from, old.id)) return;
    changedView();
    const first = from.newer ? from.pages[0]?.[0] : undefined;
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
        const answer = await read(fresh, after && { after });
        if (!answer) return;
        if (answer.failure) {
          failure = answer.failure;
          break;
        }
        fresh.pages.push(answer.page);
        fresh.more = !!answer.next;
        fresh.open = answer.open;
        if (from.openOnly) fresh.total = answer.open;
        fresh.revision = answer.revision;
        after = answer.next ?? undefined;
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
    while (pages.length > 1 && (pages.length > listPages || sum(pages.flat()) > listCharacters)) {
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
    const place = placeOf(edge, from.revision);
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

  async function step(stood: DiscussedThread | undefined, where: "newer" | "more", again = false): Promise<ThreadKey | undefined> {
    if (shown().loading) await refreshing;
    if (stood?.at === undefined) {
      if (!items(shown()).length) await refresh();
      return items(shown())[0]?.key;
    }
    const { message, threadId } = stood.thread.root.revision;
    const key = threadKey(message.reviewUid, threadId);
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
    const place = placeOf({ review: stood.review, at: stood.at }, from.revision);
    const answer = await read(from, back ? { before: place } : { after: place });
    if (!answer || shown() !== from) return;
    if (answer.failure) {
      if (answer.failure === "conflict") {
        await refresh();
        return again ? undefined : step(stood, where, true);
      }
      if (replace({ ...from, failure: answer.failure })) changedView();
      return;
    }
    const { page, next } = answer;
    if (!page.length) return;
    replace({ ...from, id: {}, pages: [page], offset: back && !next ? 0 : undefined, total: undefined,
      newer: back ? !!next : true, more: back ? true : !!next }, from.id);
    keep();
    changedView();
    return page[back ? page.length - 1 : 0].key;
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
      if (now !== seen.revision || seen.failure) own = await load(seen, now);
      if (lost()) return;
    }
    if (fresh) replace(fresh);
    if (own) replace(own);
    loose = unplaced ?? loose;
    keep();
    const now = JSON.stringify([pair.revision, loose?.revision]);
    if (now !== keptOf && await readKept()) keptOf = now;
    if (lost()) return;
    changedView();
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
    if (!epoch || !view.thread(key) || old?.reading || (where !== "latest" && !old?.pages.length)) return Promise.resolve();
    const started = epoch;
    put(key, { reading: true, failure: undefined, full: undefined });
    changedView();
    incoming = incoming.then(() => epoch === started ? readPage(key, where, near, page) : undefined);
    return incoming;
  }

  async function readPage(key: ThreadKey, where: "latest" | "earlier" | "later", near: number, known?: ReplyStart) {
    const item = view.thread(key);
    const held = replies.get(key)?.pages;
    const done = (patch: Partial<Replies>) => {
      put(key, { ...patch, reading: false });
      dropEmpty(key);
      changedView();
    };
    if (!held) return;
    // Another page took its room, or its thread, while this one waited.
    if (!item || (where !== "latest" && !held.length)) return done({});
    const { message: { reviewUid }, threadId, anchor } = item.thread.root.revision;
    const first = held[0];
    const last = held[held.length - 1];
    const has = ({ first, count }: ReplyStart) => first <= near && near < first + count;
    const marked = near === Infinity ? undefined : marks.get(key)?.find(has);
    const after = where === "later" ? last.end : where === "earlier" ? undefined : marked ? marked.start - 1
      : last && near === last.first + last.rows.length ? last.end : undefined;
    const before = where === "earlier" || (after === undefined && first && near === first.first - 1) ? first.start : undefined;
    const from = after ?? (before === undefined && known && has(known) ? known.start - 1 : undefined);
    const answer = await ask({ kind: "review", reviewUid, page: from !== undefined
      ? { kind: "replies", threadId, after: from } : { kind: "earlierReplies", threadId, before } });
    const now = replies.get(key);
    if (!answer || !now) return;
    const result = answer.ok && answer.result.kind === "review" && answer.result.items.kind === "replies" ? answer.result : undefined;
    if (!result || result.items.kind !== "replies") return done({ failure: answer.ok ? "unavailable" : answer.error });
    // Each reply repeats the quotation of its thread. Keep it once.
    const rows = result.items.rows.map(post => post.revision.anchor?.quote === anchor?.quote
      ? { ...post, revision: { ...post.revision, anchor: null } } : post);
    const page = result.span && { ...result.span, rows, characters: rows.reduce((size, post) => size + characters(post), 0) };
    const ended = from !== undefined ? !result.next : where === "earlier" ? now.ended : before === undefined;
    if (!page) return done({ ended });
    mark(key, page);
    const pages = where === "latest" ? [page] : where === "earlier" ? [page, ...held] : [...held, page];
    const side = where === "latest" ? before === undefined ? "later" : "earlier" : where;
    done(makeRoom(key, pages, ended, page, side) ? {} : { full: side });
  }

  function patchItems(patch: (item: Item) => Item) {
    const all = (from: List): List => ({ ...from, pages: from.pages.map(page => page.map(patch)) });
    pair = all(pair);
    narrowed = narrowed && all(narrowed);
    kept = new Map([...kept].map(([key, item]) => [key, patch(item)]));
    changedView();
  }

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
    step: (from, where) => step(from, where),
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
      keep();
    },
    openReplies(key, near, page) { void readReplies(key, "latest", near, page); },
    replyPage: (key, number) => marks.get(key)?.find(({ first, count }) => first <= number && number < first + count),
    latestReplies: key => { void readReplies(key, "latest"); },
    moreReplies: (key, where) => { void readReplies(key, where); },
    bring(key, item) {
      const { at } = item;
      if (!epoch || at === undefined) return;
      const before = brought;
      brought = key;
      if (before) dropEmpty(before);
      kept = new Map(kept).set(key, listed({ ...item, at }));
      changedView();
      void readKept().then(changedView);
    },
    changed(key, thread) {
      if (thread) patchItems(item => item.key === key && thread.version > item.thread.version ? { ...item, thread } : item);
      const known = view.replies(key);
      const atEnd = known ? !known.more : view.thread(key)?.replies === 0;
      void refresh().then(() => atEnd ? readReplies(key, replies.get(key)?.pages.length ? "later" : "latest") : undefined);
    },
  };
}
