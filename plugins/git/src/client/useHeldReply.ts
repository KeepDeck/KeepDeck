import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { lastReplyOf, stopInside, type DiscussionsView, type InlineDiscussions, type ReplyStart, type ThreadKey, type ThreadLayout } from "./branchReviewThreads";

/** A point in an open discussion, and where it stands in the view. */
export type HeldPoint = {
  key: ThreadKey;
  /** A reply by its number, the last one once it is read, the answer being
   * written, or the discussion itself. */
  at?: number | "end" | "field";
  top: number;
  /** The part of it above the view, which a new width lays out anew. */
  above?: number;
  /** Its replies are not read yet. Whatever height the discussion has until
   * then says nothing of where the person is. */
  waiting?: boolean;
  /** Nobody asked for them yet. */
  ask?: boolean;
  /** The person goes there, rather than stays: the focus comes along. */
  focus?: boolean;
  /** Its page, when this was read elsewhere. */
  page?: ReplyStart;
  /** The last reply that was in view with it. */
  through?: number;
  /** All that was in view is read again. */
  returned?: boolean;
  /** It stands in the room kept for it already. */
  placed?: boolean;
};

type Input = {
  scroll: RefObject<HTMLElement | null>;
  list: {
    rowAt(offset: number): { index: number; start: number } | null | undefined;
    rowOf(index: number): { start: number; end: number } | null | undefined;
    movedItself(): void;
    measureDrawn(): void;
  };
  talk: DiscussionsView;
  published: InlineDiscussions;
  model: { subscribe(listener: () => void): () => void };
  open: ReadonlySet<ThreadKey>;
  rowOf(key: ThreadKey): number | undefined;
  threadAt(index: number): ThreadKey | undefined;
  layoutOf(key: ThreadKey): ThreadLayout | undefined;
  /** The discussion the person asked for more of. */
  loading(): ThreadKey | undefined;
  /** The list is on its way elsewhere. */
  paused: boolean;
  start?: HeldPoint;
};

function threadNode(list: HTMLElement, key: ThreadKey) {
  for (const node of list.querySelectorAll<HTMLElement>("[data-thread]")) if (node.dataset.thread === key) return node;
}

/** How the replies drawn in a thread stand in it. */
export function repliesLayout(node: HTMLElement): ThreadLayout | undefined {
  const replies = [...node.querySelectorAll<HTMLElement>("[data-reply]")];
  if (!replies.length) return;
  const { top, height } = node.getBoundingClientRect();
  return { height, first: Number(replies[0].dataset.reply), tops: replies.map(reply => reply.getBoundingClientRect().top - top) };
}

/** Keeps what a person reads in a discussion where it is, whatever comes, goes
 * or changes its height around it. The point is taken before a change, and put
 * back after every layout until the person moves the list. The list itself
 * only knows rows, and a discussion is one row of any length. */
export function useHeldReply(input: Input) {
  const { scroll, list, talk, published, model, open, rowOf, threadAt, layoutOf, loading, paused, start } = input;
  const held = useRef<HeldPoint | undefined>(start);
  /** The list has not heard of the move that ended a return. By where it was
   * before, it would let go of a discussion that got shorter. */
  const unheard = useRef(false);
  const [, redraw] = useState(0);
  /** Where the list was left, and how tall the discussion was then. */
  const left = useRef({ scroll: 0, height: 0 });
  const seen = useRef<HeldPoint>(undefined);
  const watched = useRef<{ node: HTMLElement; height: number; observer: ResizeObserver }>(undefined);

  function hold(point?: HeldPoint) {
    held.current = point;
    leave();
  }

  function leave() {
    const node = scroll.current;
    const thread = node && held.current && threadNode(node, held.current.key);
    left.current = { scroll: node?.scrollTop ?? 0, height: thread?.offsetHeight ?? 0 };
  }

  /** Where the room kept for the replies has a place for one of them. */
  function roomTop(thread: HTMLElement, { key, at }: HeldPoint) {
    const room = thread.querySelector('[data-replies="away"]');
    const layout = room && layoutOf(key);
    const inside = layout && typeof at === "number" ? layout.tops[at - layout.first] : undefined;
    return room && inside !== undefined ? room.getBoundingClientRect().top + inside : undefined;
  }

  /** How far a reply is from where it is held. */
  function gap(thread: HTMLElement, target: HTMLElement | null, point: HeldPoint) {
    const top = scroll.current?.getBoundingClientRect().top ?? 0;
    const box = target?.getBoundingClientRect();
    if (box) return box.top - top - (point.above === undefined ? point.top : -point.above * box.height);
    const room = roomTop(thread, point);
    return room === undefined ? undefined : room - top - point.top;
  }

  /** The person scrolled. The list moves itself too, by what grew above the
   * view: then the reply is where it was, or the discussion itself grew. */
  function isScrolled() {
    const node = scroll.current;
    const point = held.current;
    if (!node || !point || (point.waiting && !point.placed) || Math.abs(node.scrollTop - left.current.scroll) <= 1) return false;
    const thread = threadNode(node, point.key);
    if (!thread || thread.offsetHeight !== left.current.height) return false;
    const off = typeof point.at === "number" ? gap(thread, thread.querySelector<HTMLElement>(`[data-reply="${point.at}"]`), point) : undefined;
    return off === undefined || Math.abs(off) > 1;
  }

  /** What is read now: the field being written in, or the first reply in view
   * of the discussion at the top of it. */
  function read(wanted?: ThreadKey, fields = true): HeldPoint | undefined {
    const node = scroll.current;
    if (!node) return;
    const view = node.getBoundingClientRect();
    const inView = (box: DOMRect) => box.bottom > view.top && box.top < view.bottom;
    const field = node.ownerDocument.activeElement;
    const writing = fields && field?.matches("textarea") && node.contains(field) && field.closest<HTMLElement>("[data-thread]")?.dataset.thread;
    if (field && writing) {
      const box = field.getBoundingClientRect();
      if (inView(box)) return { key: writing, at: "field", top: box.top - view.top };
    }
    const asked = wanted && threadNode(node, wanted);
    const chosen = asked && inView(asked.getBoundingClientRect()) ? wanted : undefined;
    const row = list.rowAt(node.scrollTop + 1);
    const key = chosen ?? (row && row.start < node.scrollTop ? threadAt(row.index) : undefined);
    const thread = key === undefined ? undefined : threadNode(node, key);
    if (key === undefined || !thread) return;
    const room = thread.querySelector('[data-replies="away"]');
    if (room) {
      const layout = layoutOf(key);
      const inside = view.top - room.getBoundingClientRect().top;
      if (!layout || inside <= 0) return;
      const { number, top } = stopInside(layout, inside);
      return { key, at: number, top, waiting: true };
    }
    let last: HeldPoint | undefined;
    for (const reply of thread.querySelectorAll<HTMLElement>("[data-reply]")) {
      const box = reply.getBoundingClientRect();
      const top = box.top - view.top;
      last = { key, at: Number(reply.dataset.reply), top, above: top < 0 && box.height ? -top / box.height : undefined };
      if (box.bottom > view.top) return last;
    }
    return chosen === undefined ? undefined : last;
  }

  /** The numbers of the replies of a discussion in view. */
  function shown(key: ThreadKey) {
    const node = scroll.current;
    const view = node?.getBoundingClientRect();
    let first: number | undefined;
    let last: number | undefined;
    for (const reply of node && view ? threadNode(node, key)?.querySelectorAll<HTMLElement>("[data-reply]") ?? [] : []) {
      const box = reply.getBoundingClientRect();
      if (!view || box.top >= view.bottom) break;
      if (box.bottom <= view.top) continue;
      last = Number(reply.dataset.reply);
      first ??= last;
    }
    return first === undefined ? undefined : { first, last };
  }

  function buttonTop(key: ThreadKey, where: "earlier" | "later") {
    const node = scroll.current;
    const button = node && threadNode(node, key)?.querySelector(`[data-thread-load="${where}"]`);
    return node && button ? button.getBoundingClientRect().top - node.getBoundingClientRect().top : 0;
  }

  /** A point to come back to from elsewhere, with the page it is on. */
  function leaveFor(key: ThreadKey, fields = true): { point: HeldPoint; layout?: ThreadLayout } | undefined {
    const thread = scroll.current && threadNode(scroll.current, key);
    if (!scroll.current || !thread) return;
    const replies = talk.replies(key);
    const view = shown(key);
    const found = read(key, fields);
    const point = found?.key === key ? found : { key, top: thread.getBoundingClientRect().top - scroll.current.getBoundingClientRect().top };
    // Over a field stand the replies in view, not the first of all read.
    const near = typeof point.at === "number" ? point.at : view?.first ?? (replies && replies.first + Math.max(replies.rows.length - 1, 0));
    const room = thread.querySelector<HTMLElement>("[data-replies]");
    return {
      point: { ...point, page: near === undefined ? undefined : published.replyPage?.(key, near), through: view?.last },
      layout: room ? repliesLayout(room) ?? layoutOf(key) : undefined,
    };
  }

  function focusReply(key: ThreadKey, number: number) {
    const thread = scroll.current && threadNode(scroll.current, key);
    thread?.querySelector<HTMLElement>(`[data-reply="${number}"]`)?.focus({ preventScroll: true });
  }

  function move(by: number) {
    const node = scroll.current;
    if (!node) return;
    if (Math.abs(by) > 0.5) {
      // By an old height of its row the list would take it for out of view.
      const before = node.scrollTop;
      list.measureDrawn();
      by += before - node.scrollTop;
      node.scrollTop += by;
      list.movedItself();
    }
    leave();
  }

  /** Before a change, while the page still shows what was there. */
  function take() {
    if (paused) return;
    if (!held.current || isScrolled()) hold(read(loading()));
  }

  /** After a change, before it is painted. */
  function keep() {
    const node = scroll.current;
    let point = held.current;
    // A point the list has left for another place is not read any more.
    if (paused && !point?.waiting) return hold();
    if (!node || !point || paused) return;
    const { key } = point;
    if (!open.has(key)) return hold();
    const head = () => threadNode(node, key)?.querySelector<HTMLElement>(".kdg-thread-head")?.offsetHeight ?? 0;
    const focus = point.waiting && point.focus;
    let more = false;
    if (point.at !== "field" && point.at !== undefined) {
      const replies = talk.replies(key);
      if (!replies?.rows.length) {
        const item = talk.thread(key);
        const ask = point.ask && !replies && !!item && lastReplyOf(item) > 0;
        // The room kept for the replies already has a place for this one.
        const thread = threadNode(node, key);
        const off = thread ? gap(thread, null, point) : undefined;
        held.current = { ...point, waiting: true, ask: point.ask && !ask, placed: off !== undefined };
        if (off !== undefined) move(off);
        if (ask) published.openReplies(key, typeof point.at === "number" ? point.at : undefined, point.page);
        return;
      }
      if (point.waiting && replies.reading) return;
      // What was to come did not, and the person is still where they were.
      if (point.waiting && replies.failure) return hold();
      const last = replies.first + replies.rows.length - 1;
      if (point.at === "end") {
        if (replies.more) return hold();
        point = { key, at: last, top: head() };
      } else if (point.at < replies.first || point.at > last) {
        // It cannot be found any more: the nearest one there is.
        point = { key, at: Math.min(Math.max(point.at, replies.first), last), top: head() };
      }
    }
    const loaded = talk.replies(key);
    if (point.through !== undefined && loaded?.rows.length && !loaded.reading) {
      // Without the rest of what was in view the list may end too soon.
      if (point.through >= loaded.first + loaded.rows.length && loaded.more && !loaded.failure && !loaded.full) more = true;
      else point = { ...point, through: undefined, returned: true };
    }
    const waited = point;
    point = { ...point, waiting: false, focus: undefined, page: undefined, placed: undefined, returned: undefined };
    held.current = point;
    const thread = threadNode(node, key);
    if (!thread) {
      // The list had it out of view at a height it has no more.
      const index = rowOf(key);
      const row = index === undefined ? undefined : list.rowOf(index);
      if (row && (row.end <= node.scrollTop || row.start >= node.scrollTop + node.clientHeight)) {
        node.scrollTop = row.start;
        list.movedItself();
      }
      leave();
      return;
    }
    const field = node.ownerDocument.activeElement;
    const target = point.at === "field" ? [...thread.querySelectorAll<HTMLElement>("textarea")].find(node => node === field) ??
        (focus ? thread.querySelector<HTMLElement>("[data-answer] textarea") : undefined)
      : point.at === undefined ? thread : thread.querySelector<HTMLElement>(`[data-reply="${point.at}"]`);
    if (!target) {
      // An answer to come back to is restored after the discussion.
      if (focus && point.at === "field") held.current = waited;
      else hold();
      return;
    }
    const from = node.scrollTop;
    move(gap(thread, target, point) ?? 0);
    if (waited.returned) {
      unheard.current = node.scrollTop !== from;
      if (!unheard.current) redraw(count => count + 1);
    }
    if (focus) target.focus({ preventScroll: true });
    if (more) published.moreReplies(key, "later");
  }

  /** Remember what is read, to hold it when a change is heard of too late. */
  function note() {
    seen.current = read();
    return held.current?.waiting ? held.current : seen.current;
  }

  /** A change of height that no one told of ahead. `measure` lets the list
   * take it first. */
  function resized(measure: () => void) {
    if (!held.current) hold(seen.current);
    measure();
    keep();
  }

  /** Ahead of the list's own listener, which lays it out at once. */
  function scrolled() {
    unheard.current = false;
    if (paused || !held.current) return;
    if (isScrolled()) held.current = undefined;
    else keep();
  }

  const latest = useRef({ take, resized, list });
  latest.current = { take, resized, list };
  useLayoutEffect(() => {
    const before = () => latest.current.take();
    const ends = [published.subscribe(before), model.subscribe(before)];
    return () => ends.forEach(end => end());
  }, [published, model]);

  // The list's own observer is older and is told first, so this one has the
  // last word before the paint.
  useLayoutEffect(() => {
    const key = held.current?.key ?? seen.current?.key;
    const node = key && scroll.current ? threadNode(scroll.current, key) : undefined;
    if (watched.current?.node === node) return;
    watched.current?.observer.disconnect();
    watched.current = undefined;
    const owner = node?.ownerDocument.defaultView;
    if (!node || !owner) return;
    const now = { node, height: node.offsetHeight, observer: new owner.ResizeObserver(() => {
      if (node.offsetHeight === now.height || !node.isConnected) return;
      now.height = node.offsetHeight;
      latest.current.resized(() => latest.current.list.measureDrawn());
    }) };
    now.observer.observe(node);
    watched.current = now;
  });
  useLayoutEffect(() => () => {
    watched.current?.observer.disconnect();
    watched.current = undefined;
  }, []);

  /** The discussion that is held, drawn or not. */
  const heldKey = () => held.current?.key;

  /** What was in view is not all read yet, or the list not told of it. */
  const settling = (key: ThreadKey) => held.current?.key === key && (held.current.through !== undefined || unheard.current);

  return { hold, read, leaveFor, shown, heldKey, settling, focusReply, buttonTop, keep, note, resized, scrolled };
}
