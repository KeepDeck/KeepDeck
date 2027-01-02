import type {
  DiscussedReview, GitReviewAccessAction, GitReviewFailure, ReplySpan, ReviewAuthor, ReviewDiscussion, ReviewDiscussionPlace,
  ReviewDiscussionScope, ReviewPost, ReviewRound,
} from "@keepdeck/plugin-api";
import type { BranchReviewFiles } from "./branchReviewFiles";
import {
  threadKey, type DiscussedThread, type DiscussionsView, type InlineDiscussions, type ThreadKey, type ThreadPlace, type ThreadReplies,
} from "./branchReviewThreads";
import type { AssignmentChange, AssignmentChanges } from "./reviewModel";

export type ListedThread = DiscussedThread & { key: ThreadKey };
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
  /** Something changed while it was being read on, so it starts over. */
  restarted: boolean;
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
  readReviews(): Promise<void>;
  moreReviews(group: "branch" | "unrecorded"): Promise<void>;
};

// The list, a narrowed list and the threads open in the diff share 128
// threads and 2 Mi characters. Replies have as much of their own.
const listPages = 4;
const listCharacters = 768 * 1024;
const keptThreads = 32;
const keptCharacters = 512 * 1024;
const replyLimit = 128;
const replyCharacters = 2 * 1024 * 1024;
const choiceLimit = 128;
// Three numbers for each page of replies ever read, so they outlive its text.
const markedThreads = 128;
const markedPages = 128;

type Item = ListedThread & { characters: number; place?: ThreadPlace };
/** A run of whole pages. `starts[i]` is where page i of the reading began, and
 * `from` is the first one still held. */
type List = {
  id: object;
  of: ReviewDiscussionScope;
  openOnly: boolean;
  starts: (ReviewDiscussionPlace | undefined)[];
  from: number;
  pages: Item[][];
  next?: ReviewDiscussionPlace | null;
  revision?: number;
  loading?: boolean;
  failure?: GitReviewFailure;
  restarted?: boolean;
};
type Mark = { first: number; start: number; count: number };
type ReplyPage = ReplySpan & { rows: ReviewPost[]; characters: number };
type Replies = { pages: ReplyPage[]; ended: boolean; reading?: boolean; failure?: GitReviewFailure; view?: ThreadReplies };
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

function listed(item: DiscussedThread): Item {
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
  const list = (scope: ReviewDiscussionScope, openOnly: boolean): List => ({ id: {}, of: scope, openOnly, starts: [undefined], from: 0, pages: [] });
  const group = (scope: ReviewDiscussionScope): Group => ({ of: scope, items: [] });
  let epoch: object | undefined;
  // The diff shows threads of the whole pair, so they stay when the panel
  // narrows its own list.
  let pair = list(of, false);
  let narrowed: List | undefined;
  let filter: DiscussionFilter = { openOnly: false };
  let totals: { pair?: number; unrecorded?: number } = {};
  let groups: { branch: Group; unrecorded: Group } | undefined;
  let kept = new Map<ThreadKey, Item>();
  let retained: readonly ThreadKey[] = [];
  // Held until the diff retains it as it does the others.
  let brought: ThreadKey | undefined;
  const replies = new Map<ThreadKey, Replies>();
  // Where the pages began, so that a person can return to one let go.
  const marks = new Map<ThreadKey, Mark[]>();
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
    const choices = ({ items, next }: Group): Choices => ({ items, more: !!next });
    return {
      places, thread: key => all.get(key), replies: key => repliesView(all.get(key), replies.get(key)),
      open: totals.pair, unrecorded: totals.unrecorded, filter,
      items: items(current), newer: current.from > 0, more: !!current.next, read: current.revision !== undefined,
      loading: !!current.loading, failure: current.failure, restarted: !!current.restarted,
      reviews: groups && { branch: choices(groups.branch), unrecorded: choices(groups.unrecorded) },
    };
  }

  function repliesView(item: Item | undefined, value: Replies | undefined): ThreadReplies | undefined {
    if (!value) return;
    const { pages, ended, reading, failure } = value;
    const first = pages[0]?.first ?? 1;
    const last = first + pages.reduce((count, page) => count + page.rows.length, 0) - 1;
    const more = !ended || (item?.replies ?? 0) > last;
    const old = value.view;
    if (!old || old.more !== more) value.view = { first, rows: old?.rows ?? pages.flatMap(page => page.rows), more, reading, failure };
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
    if (old.view && next.pages === old.pages) next.view = { ...old.view, reading: next.reading, failure: next.failure, more: !next.ended };
    replies.delete(key);
    replies.set(key, next);
  }

  function clear(failure?: GitReviewFailure) {
    pair = { ...list(of, false), failure };
    narrowed = undefined;
    filter = { openOnly: false };
    totals = {};
    groups = undefined;
    kept = new Map();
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
    for (const key of brought ? [brought, ...retained] : retained) {
      const item = listed.has(key) ? undefined : known.get(key);
      if (!item || next.size >= keptThreads || size + item.characters > keptCharacters) continue;
      next.set(key, item);
      size += item.characters;
    }
    kept = next;
  }

  async function read(from: Pick<List, "of" | "openOnly">, place?: ReviewDiscussionPlace) {
    const answer = await ask({ kind: "discussions", of: from.of, openOnly: from.openOnly, after: place });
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

  /** Read a kept thread from its own place. No page of the list has to stand
   * there, and the page that answers begins with it. */
  async function readKept(key: ThreadKey) {
    const item = kept.get(key);
    if (item?.at === undefined) return;
    const { review: { number, current: { reviewUid } }, at } = item;
    const scope: ReviewDiscussionScope = { kind: "review", reviewUid };
    const now = await total(scope);
    const answer = now && await read({ of: scope, openOnly: false }, { revision: now.revision, review: number, message: at - 1 });
    if (!answer || answer.failure || !kept.has(key)) return;
    const found = answer.page.find(other => other.key === key);
    kept = new Map(kept);
    if (found) kept.set(key, found);
    else kept.delete(key);
    changedView();
  }

  /** Read the list from its start, as many pages as it holds. They are shown
   * together and come from one state: if it changes on the way, those read
   * so far stand, and nothing is tried again until it is asked for. */
  async function reload(old: List, restarted = false) {
    // A page on its way for the old reading must not be added to this one.
    const from = { ...old, id: {}, loading: true };
    if (!replace(from, old.id)) return;
    changedView();
    const fresh: List = { ...list(from.of, from.openOnly), id: from.id, restarted };
    const wanted = Math.max(1, from.pages.length);
    while (fresh.pages.length < wanted) {
      const answer = await read(fresh, fresh.next ?? undefined);
      if (!answer) return;
      if (answer.failure) {
        if (answer.failure === "conflict" && fresh.pages.length) break;
        if (replace({ ...from, loading: false, failure: answer.failure })) changedView();
        return;
      }
      if (fresh.pages.length) fresh.starts.push(fresh.next ?? undefined);
      fresh.pages.push(answer.page);
      fresh.next = answer.next;
      fresh.revision = answer.revision;
      if (from.of === of) totals.pair = answer.open;
      if (!answer.next) break;
    }
    if (!replace(trim(fresh, "more"))) return;
    keep();
    changedView();
  }

  function trim(value: List, where: "newer" | "more"): List {
    let { from, pages } = value;
    let next = value.next;
    while (pages.length > 1 && (pages.length > listPages || sum(pages.flat()) > listCharacters)) {
      if (where === "more") {
        pages = pages.slice(1);
        from++;
      } else {
        pages = pages.slice(0, -1);
        next = value.starts[from + pages.length];
      }
    }
    return { ...value, from, pages, next };
  }

  async function turn(where: "newer" | "more") {
    const from = shown();
    if (!epoch || from.loading) return;
    if (where === "more" ? !from.next : from.from === 0) return;
    const index = where === "more" ? from.from + from.pages.length : from.from - 1;
    const place = where === "more" ? from.next ?? undefined : from.starts[index];
    replace({ ...from, loading: true, failure: undefined, restarted: false });
    changedView();
    const answer = await read(from, place);
    if (!answer) return;
    // The first page needs no place and never conflicts: it may be newer.
    if (answer.failure === "conflict" || (!answer.failure && answer.revision !== from.revision)) return reload(from, true);
    if (answer.failure) {
      if (replace({ ...from, loading: false, failure: answer.failure })) changedView();
      return;
    }
    const more = where === "more";
    const next = trim({ ...from, loading: false, failure: undefined, restarted: false,
      starts: more ? [...from.starts.slice(0, index), place] : from.starts,
      from: more ? from.from : index, pages: more ? [...from.pages, answer.page] : [answer.page, ...from.pages],
      next: more ? answer.next : from.next }, where);
    if (!replace(next)) return;
    keep();
    changedView();
  }

  async function total(scope: ReviewDiscussionScope) {
    const answer = await ask({ kind: "openDiscussions", of: scope });
    return answer?.ok && answer.result.kind === "openDiscussions" ? answer.result : undefined;
  }

  async function check() {
    const started = epoch;
    const found = pair.revision === undefined ? undefined : await total(of);
    if (epoch !== started) return;
    if (found) totals.pair = found.open;
    if (!found || found.revision !== pair.revision || pair.failure) await reload(pair);
    if (epoch !== started) return;
    const loose = await total(unrecorded);
    if (epoch !== started) return;
    if (loose) {
      totals.unrecorded = loose.open;
      changedView();
    }
    if (narrowed) {
      const own = await total(narrowed.of);
      if (epoch !== started) return;
      if (narrowed && (own?.revision !== narrowed.revision || narrowed.failure)) await reload(narrowed);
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

  /** Make room for the replies just read. Those nobody looks at go first, then
   * the least needed of the others, and last the far side of this thread. */
  function makeRoom(key: ThreadKey, where: "earlier" | "later") {
    const needed = new Set(retained);
    const full = () => {
      let count = 0;
      let size = 0;
      for (const { pages } of replies.values()) for (const page of pages) {
        count += page.rows.length;
        size += page.characters;
      }
      return count > replyLimit || size > replyCharacters;
    };
    const others = [...[...replies.keys()].filter(other => !needed.has(other)), ...[...retained].reverse()];
    for (const other of others) {
      if (!full()) return;
      if (other !== key && !replies.get(other)?.reading) replies.delete(other);
    }
    for (let value = replies.get(key); value && value.pages.length > 1 && full(); value = replies.get(key)) {
      if (where === "later") put(key, { pages: value.pages.slice(1) });
      else put(key, { pages: value.pages.slice(0, -1), ended: false });
    }
  }

  async function readReplies(key: ThreadKey, where: "latest" | "earlier" | "later", near = Infinity) {
    const item = view.thread(key);
    const old = replies.get(key);
    if (!item || !epoch || old?.reading) return;
    const { message: { reviewUid }, threadId, anchor } = item.thread.root.revision;
    const held = old?.pages ?? [];
    const edge = where === "earlier" ? held[0] : held[held.length - 1];
    if (where !== "latest" && !edge) return;
    const marked = near === Infinity ? undefined : marks.get(key)?.find(({ first, count }) => first <= near && near < first + count);
    put(key, { reading: true, failure: undefined });
    changedView();
    const answer = await ask({ kind: "review", reviewUid, page: where === "later" || marked
      ? { kind: "replies", threadId, after: marked ? marked.start - 1 : edge.end }
      : { kind: "earlierReplies", threadId, before: where === "earlier" ? edge.start : undefined } });
    if (!answer || !replies.has(key)) return;
    const result = answer.ok && answer.result.kind === "review" && answer.result.items.kind === "replies" ? answer.result : undefined;
    if (!result || result.items.kind !== "replies") {
      put(key, { reading: false, failure: answer.ok ? "unavailable" : answer.error });
      changedView();
      return;
    }
    // Each reply repeats the quotation of its thread. Keep it once.
    const rows = result.items.rows.map(post => post.revision.anchor?.quote === anchor?.quote
      ? { ...post, revision: { ...post.revision, anchor: null } } : post);
    const page = result.span && { ...result.span, rows, characters: rows.reduce((size, post) => size + characters(post), 0) };
    if (page) mark(key, page);
    const ended = where === "later" || marked ? !result.next : where === "latest" || !!old?.ended;
    put(key, { reading: false, ended,
      pages: !page ? held : where === "latest" ? [page] : where === "earlier" ? [page, ...held] : [...held, page] });
    makeRoom(key, where === "later" ? "later" : "earlier");
    changedView();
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
    turn,
    readReviews,
    moreReviews: name => readGroup(name, true),
    retainReplies(keys) {
      retained = keys;
      if (brought && keys.includes(brought)) brought = undefined;
      keep();
    },
    openReplies: (key, near) => { void readReplies(key, "latest", near); },
    latestReplies: key => { void readReplies(key, "latest"); },
    moreReplies: (key, where) => { void readReplies(key, where); },
    bring(key, item) {
      if (!epoch) return;
      brought = key;
      kept = new Map(kept).set(key, listed(item));
      changedView();
      void readKept(key);
    },
    changed(key, thread) {
      if (thread) patchItems(item => item.key === key && thread.version > item.thread.version ? { ...item, thread } : item);
      const known = view.replies(key);
      const atEnd = known ? !known.more : view.thread(key)?.replies === 0;
      void refresh().then(() => readKept(key)).then(() => atEnd ? readReplies(key, replies.get(key)?.pages.length ? "later" : "latest") : undefined);
    },
  };
}
