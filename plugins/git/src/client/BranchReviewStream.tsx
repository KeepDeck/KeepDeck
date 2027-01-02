import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { useHighlights } from "@keepdeck/code-kit";
import type { PaneSnapshot, ReviewDraft, ReviewRound, ReviewSummary, ReviewThread, TeamSnapshot } from "@keepdeck/plugin-api";
import { Button, Checkbox, ChevronDownIcon, ChevronUpIcon, DisclosureChevron } from "@keepdeck/ui-kit";
import { DiffLineCells, type ChangeGutter } from "@keepdeck/ui-kit/DiffView";
import { useRowWindow } from "@keepdeck/ui-kit/useRowWindow";
import { describeFile } from "./Comparison";
import { BranchDraftTransfer, BranchEditor, BranchPost, SavedBranchDraft, reviewInputLabel, type CopyReviewText } from "./BranchReviewNotes";
import { BranchReviewFinish, type ReviewProblem } from "./BranchReviewFinish";
import { BranchReviewNotify } from "./BranchReviewNotify";
import { BranchReviewImplementer } from "./BranchReviewImplementer";
import { BranchReviewDiscussions } from "./BranchReviewDiscussions";
import { ThreadHead, ThreadPartRow, ThreadPin } from "./BranchReviewThread";
import { BranchReviewSidebar, FileStats } from "./BranchReviewSidebar";
import { ReviewLineButton } from "./ReviewLineButton";
import { rangeProblem } from "./Range";
import { reviewErrors } from "./ReviewPanel";
import { reviewRecipientDirectory, reviewRecipientLabel } from "./ReviewRecipients";
import { ReviewThreadClosing, threadStatus } from "./ReviewThreadActions";
import { createBranchReviewAssignment } from "./branchReviewAssignment";
import type { AssignmentChanges } from "./reviewModel";
import type { BranchReviewFiles, ReviewFile } from "./branchReviewFiles";
import {
  fileOnPath, sameRound, transferThread, type BranchInput, type BranchLineInput, type BranchReviewInputs, type BranchReviewModel, type ReviewLocation,
  type TransferDestination, type TransferSource,
} from "./branchReviewModel";
import {
  changeContext, contextStep, estimateStreamRow, fileDiffs, rememberInlineNotes, streamRowKey, streamRows, type ContextAction, type ContextRow,
  type InlineNote, type ReviewContext, type ReviewMode, type StreamRow,
} from "./branchReviewRows";
import {
  noDiscussions, noticeThreads, readThread, rememberThreadParts, replyRow, threadKey, type InlineDiscussions, type ThreadKey, type ThreadReading,
} from "./branchReviewThreadRows";
import "./branchReview.css";

type Location = { file: string; line?: ReviewLocation; note?: string;
  /** The row of the discussion `note` belongs to, for when that one is gone. */
  thread?: string; gap?: string; offset?: number; focus?: boolean };
type Destination = Location & { contextFocus?: { key: string; action: ContextAction } };
export type ReviewView = {
  place?: Location;
  filter: string;
  hideViewed: boolean;
  mode: ReviewMode;
  viewed: Set<string>;
  closed: Set<string>;
  collapseAll: boolean;
  current?: ReturnType<BranchReviewModel["getSnapshot"]>["current"];
  published?: ReturnType<BranchReviewModel["getSnapshot"]>["current"];
  threads?: ThreadReading;
};
const editorKey = (id: string) => "editor/" + id;
const draftKey = (id: string) => "draft/" + id;
const threadRow = (key: ThreadKey) => "thread/" + key;
const scrollKeys = new Set(["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End", " "]);

function linePlace(file: string, side: ReviewLocation["side"], first: number): ReviewLocation {
  return { file, side, first, end: first + 1 };
}

function rowPlace(row: StreamRow, offset: number): Location {
  const file = row.file.key;
  if (row.kind === "note") return { file, line: row.note.location, note: row.note.key, offset };
  if (row.kind === "part") return { file, line: row.note.location, note: row.key, thread: row.note.key, offset };
  if (row.kind === "gap") return { file, gap: row.key,
    line: linePlace(file, "after", Math.max(0, row.after - Number(row.count === 0))), offset };
  if (row.kind === "line") {
    const first = row.line.after ?? row.line.before;
    if (first !== undefined) return { file, line: linePlace(file, row.line.after === undefined ? "before" : "after", first), offset };
  }
  return { file, offset };
}

type Props = {
  comparison: string;
  files: BranchReviewFiles;
  model: BranchReviewModel;
  inputs: BranchReviewInputs;
  discussions?: InlineDiscussions;
  related(input: BranchInput): boolean;
  view: ReviewView;
  panes: PaneSnapshot[];
  teams?: TeamSnapshot[];
  comparisonLabel?: string;
  copy: CopyReviewText;
  restart(): void;
  nextRound?: ReactNode;
  changes?: AssignmentChanges;
  back(): void;
  header: ReactNode;
};

export function BranchReviewStream({ comparison, files, model, inputs, discussions = noDiscussions, related, view, panes, teams, comparisonLabel, copy, restart, nextRound, changes, back, header }: Props) {
  const listing = useSyncExternalStore(files.subscribe, files.getSnapshot);
  const review = useSyncExternalStore(model.subscribe, model.getSnapshot);
  const storedEntries = useSyncExternalStore(inputs.subscribe, inputs.getSnapshot);
  const talk = useSyncExternalStore(discussions.subscribe, discussions.getSnapshot);
  const { places } = talk;
  const entries = useMemo(() => review.inputsReadable ? storedEntries.filter(related) : [],
    [related, review.inputsReadable, storedEntries]);
  const scroll = useRef<HTMLDivElement>(null);
  const filesButton = useRef<HTMLButtonElement>(null);
  const discussionsButton = useRef<HTMLButtonElement>(null);
  const [prepare] = useState(fileDiffs);
  const [rememberNotes] = useState(rememberInlineNotes);
  const [rememberParts] = useState(rememberThreadParts);
  const [reading] = useState<ThreadReading>(() => view.threads ?? { open: new Set(), seen: new Map() });
  const [openThreads, setOpenThreads] = useState(reading.open);
  const measures = useRef(new Map<string, number>());
  const [mode, setMode] = useState(view.mode);
  const [context, setContext] = useState<ReviewContext>(() => new Map());
  const [filter, setFilter] = useState(view.filter);
  const [hideViewed, setHideViewed] = useState(view.hideViewed);
  const [viewed, setViewed] = useState(view.viewed);
  const [closed, setClosed] = useState(view.closed);
  const [allClosed, setAllClosed] = useState(view.collapseAll);
  const [drafts, setDrafts] = useState(false);
  const [drawer, setDrawer] = useState(false);
  const [discussions, setDiscussions] = useState(false);
  const [assignment] = useState(() => createBranchReviewAssignment(files, changes));
  const assignId = useId();
  const [assigning, setAssigning] = useState<{
    reviewUid: string; summary?: ReviewSummary; snapshot: string; selected?: ReviewRound; anchor: HTMLButtonElement; origin: string;
  }>();
  const [focusReply, setFocusReply] = useState<string>();
  const [active, setActive] = useState<string>();
  const [revealFile, setRevealFile] = useState(view.place?.file);
  const [pinned, setPinned] = useState<string>();
  const pin = useRef<HTMLDivElement>(null);
  // Of the open threads: how high their replies stood, how many were shown
  // to the end, and where a folded one was left.
  const threadHeights = useRef(new Map<string, number>());
  const shownReplies = useRef(new Map<ThreadKey, number>());
  const threadPlaces = useRef(new Map<string, Location>());
  const retained = useRef("[]");
  // The replies asked for, and the row that is to stay where it is.
  const loadingReplies = useRef<{ key: ThreadKey; file: string; row: string; where: "earlier" | "later"; edge: number;
    offset: number; focus: boolean }>(undefined);
  const [destination, jump] = useState<Destination | undefined>(view.place);
  const [returnPlace, setReturnPlace] = useState<Location>();
  const foldedPlace = useRef<Location | undefined>(undefined);
  const modePlace = useRef<Location | undefined>(undefined);
  const drawerPlace = useRef<Location | undefined>(undefined);
  const [focusLater, setFocusLater] = useState<Location>();
  // The file asked for that the list's end kept short of the top.
  const landed = useRef<string>(undefined);
  const [transfer, setTransfer] = useState<{
    source: TransferSource;
    current: ReviewRound;
    key: string;
    destination?: TransferDestination;
  }>();
  const round = review.current;
  const currentReview = useMemo(() => review.catalog.find(item => item.current.reviewUid === round?.reviewUid),
    [review.catalog, round?.reviewUid]);
  const recipientDirectory = useMemo(() => reviewRecipientDirectory(panes, teams), [panes, teams]);
  const people = useMemo(() => recipientDirectory(review.seats), [recipientDirectory, review.seats]);
  const implementerId = review.assignment?.assignmentUuid;
  const implementerName = implementerId && reviewRecipientLabel(people, implementerId);
  const assignmentOpen = assigning && review.ready && review.snapshot === assigning.snapshot &&
    sameRound(round, assigning.selected) ? assigning : undefined;
  useLayoutEffect(() => {
    if (assigning && !assignmentOpen) setAssigning(undefined);
  }, [assigning, assignmentOpen]);
  const continueReview = !review.current && review.catalog.find(item => item.snapshot === review.snapshot);
  const otherInputs = entries.filter(input => input.comparison !== comparison ||
    (!!review.snapshot && input.snapshot !== review.snapshot) ||
    (input.round && input.round.reviewUid === round?.reviewUid && input.round.number < round.number)).length;
  const anotherSnapshot = !!currentReview && !!review.snapshot && currentReview.snapshot !== review.snapshot;
  const showDiscussions = !!currentReview && discussions;
  const choosing = transfer && sameRound(transfer.current, round) && (transfer.source.kind === "saved"
    ? review.past.includes(transfer.source.draft) : entries.includes(transfer.source.input)) ? transfer : undefined;
  const choosingReply = choosing && transferThread(choosing.source);
  const destinationThread = choosingReply ? model.thread(choosingReply) : undefined;
  const pickedKey = choosing?.destination?.location.file;
  const pickedFile = useMemo(() => pickedKey && listing.files.find(file => file.key === pickedKey), [listing.files, pickedKey]);

  // Persist names, flags and a logical place only. All Git capabilities and
  // code text remain in this mounted stream and are released when it closes.
  useLayoutEffect(() => {
    Object.assign(view, { mode, filter, hideViewed, viewed, closed, collapseAll: allClosed, current: round,
      threads: { open: openThreads, seen: reading.seen } });
    if (review.ready) view.published = currentReview?.current;
  }, [view, mode, filter, hideViewed, viewed, closed, allClosed, round, review.ready, currentReview, openThreads, reading]);

  const openInputs = useMemo(() => entries.filter((input): input is BranchLineInput => !!input.location && input.comparison === comparison &&
    input.snapshot === review.snapshot && sameRound(input.round, round)), [entries, comparison, review.snapshot, round]);
  const answering = entries.flatMap(input => !input.location && input.comparison === comparison && input.snapshot === review.snapshot
    ? [threadKey(input.round.reviewUid, input.threadId)] : []);
  const placed = useMemo(() => {
    const byFile = new Map<string, InlineNote[]>();
    const keys = new Map<string, ThreadKey>();
    if (!listing.complete) return { byFile, keys };
    for (const place of places) {
      if (place.snapshot !== review.snapshot) continue;
      const { key, side, first, end } = place;
      const file = fileOnPath(listing.files, side, place.path);
      if (!file) continue;
      const row = threadRow(key);
      const note = { key: row, location: { file, side, first, end } };
      const list = byFile.get(file);
      keys.set(row, key);
      if (list) list.push(note);
      else byFile.set(file, [note]);
    }
    return { byFile, keys };
  }, [places, listing.complete, listing.files, review.snapshot]);
  const notes = useMemo(() => {
    const byFile = new Map<string, InlineNote[]>();
    const editors = new Map(openInputs.map(input => [editorKey(input.id), input]));
    const edited = new Set(openInputs.map(input => input.edit?.message.messageId));
    const saved = new Map<string, ReviewDraft>();
    const threads = new Map<string, string>();
    function add(key: string, location: ReviewLocation) {
      const row = { key, location };
      const list = byFile.get(location.file);
      if (list) list.push(row);
      else byFile.set(location.file, [row]);
    }
    if (!anotherSnapshot) {
      for (const draft of review.drafts) if (!edited.has(draft.message.messageId) &&
        sameRound(round, { reviewUid: draft.message.reviewUid, number: draft.round })) {
        const location = model.location(draft, listing);
        const key = draftKey(draft.message.messageId);
        if (location) {
          add(key, location);
          saved.set(key, draft);
        }
      }
      if (discussions === noDiscussions) for (const { revision: draft } of review.roots) {
        if (draft.round !== round?.number) continue;
        const location = model.location(draft, listing);
        const key = threadRow(threadKey(draft.message.reviewUid, draft.threadId));
        if (location) {
          add(key, location);
          threads.set(key, draft.threadId);
        }
      }
      for (const [key, input] of editors) add(key, input.location);
    }
    return { byFile, editors, saved, threads };
  }, [anotherSnapshot, model, openInputs, round, review.drafts, review.roots, listing, discussions]);
  // Only the files of open threads and of private notes are put together
  // again when a reply arrives or a key is pressed.
  const inlineNotes = useMemo(() => {
    const byFile = new Map<string, readonly InlineNote[]>(placed.byFile);
    for (const [file, own] of notes.byFile) {
      const threads = byFile.get(file);
      if (!threads) byFile.set(file, own);
      else byFile.set(file, [...own.filter(note => !notes.editors.has(note.key)), ...threads, ...own.filter(note => notes.editors.has(note.key))]);
    }
    return byFile;
  }, [placed, notes]);
  const withReplies = useMemo(() => {
    const asked: Parameters<typeof rememberParts>[0] = new Map([...openThreads].flatMap(key => {
      const item = placed.keys.has(threadRow(key)) ? talk.thread(key) : undefined;
      if (!item?.replies) return [];
      const replies = talk.replies(key);
      const row = threadRow(key);
      return [[row, { replies, total: item.replies, seen: reading.seen.get(key) ?? item.replies,
        height: replies?.rows.length ? undefined : threadHeights.current.get(row) }] as const];
    }));
    const parts = rememberParts(asked);
    if (!parts.size) return inlineNotes;
    const byFile = new Map(inlineNotes);
    for (const [file, threads] of placed.byFile) {
      if (!threads.some(note => parts.has(note.key))) continue;
      byFile.set(file, (byFile.get(file) ?? threads).map(note => {
        const open = parts.get(note.key);
        return open ? { ...note, parts: open.parts } : note;
      }));
    }
    return byFile;
  }, [inlineNotes, placed, openThreads, talk, rememberParts, reading]);

  const visible = useMemo(() => {
    const search = filter.trim().toLowerCase();
    return listing.files.filter(file => file.key === revealFile ||
      (file.path.toLowerCase().includes(search) && (!hideViewed || !viewed.has(file.key))));
  }, [filter, hideViewed, listing.files, revealFile, viewed]);

  const noteRows = rememberNotes(withReplies);
  const rowsView = useMemo(() => streamRows(visible, listing.data, key => allClosed !== closed.has(key),
    noteRows, measures.current, (file, value, notes) => prepare(file, value, mode, notes, context.get(file.key))),
  [visible, listing.data, allClosed, closed, noteRows, prepare, mode, context]);
  const { rows, fileAt, noteAt, gapAt, lineAt } = rowsView;
  const window = useRowWindow({ rows, keyOf: streamRowKey, scrollRef: scroll, estimate: estimateStreamRow });
  const rowWindow = useRef(window);
  rowWindow.current = window;

  function readingPlace(inputPreferred = false): Location | undefined {
    const node = scroll.current;
    if (!node) return;
    if (inputPreferred) {
      const selected = node.ownerDocument.activeElement?.closest<HTMLElement>("[data-review-editor]");
      const key = selected?.dataset.reviewEditor;
      const input = key && notes.editors.get(key);
      if (input && selected) {
        const offset = selected.getBoundingClientRect().top - node.getBoundingClientRect().top;
        return { file: input.location.file, note: key, line: input.location, offset, focus: true };
      }
    }
    const position = window.rowAt(node.scrollTop + 1);
    const row = position && rows[position.index];
    if (!position || !row) return;
    return rowPlace(row, position.start - node.scrollTop);
  }

  /** Scrolling keeps what stands over the list and what is to stay put. */
  function followThreads(node: HTMLElement) {
    const position = window.rowAt(node.scrollTop + 1);
    const row = position && rows[position.index];
    const over = row?.kind === "part" ? row.note.key : undefined;
    if (pinned !== over) setPinned(over);
    const loading = loadingReplies.current;
    const index = loading && noteAt.get(loading.row);
    const held = index === undefined ? undefined : window.rowOf(index);
    if (loading && held) loading.offset = held.start - node.scrollTop;
  }

  function recordPlace() {
    const node = scroll.current;
    if (node) followThreads(node);
    if (destination || !node) return;
    const place = readingPlace();
    if (place) view.place = place;
    // It stays the chosen one while the list stands at its end.
    if (node.scrollHeight - node.clientHeight - node.scrollTop > 1) landed.current = undefined;
    const file = landed.current ?? place?.file;
    if (active !== file) setActive(file);
  }

  // Replies that arrived go in around the row the person stood at. Ahead of the
  // effect that follows that row, which would already find it moved.
  useLayoutEffect(() => {
    const loading = loadingReplies.current;
    if (!loading) return;
    const { key, file, row, where, edge, offset } = loading;
    const replies = talk.replies(key);
    const last = replies && replies.first + replies.rows.length - 1;
    if (replies && last !== undefined && (where === "earlier" ? replies.first < edge : last > edge)) {
      loadingReplies.current = undefined;
      const post = where === "later" && replies.rows[edge + 1 - replies.first];
      const note = post ? replyRow(threadRow(key), post) : row;
      jump({ file, note, thread: threadRow(key), offset, focus: loading.focus });
    } else if (!replies?.reading) loadingReplies.current = undefined;
  }, [talk]);

  useLayoutEffect(() => {
    recordPlace();
    const node = scroll.current;
    if (!node) return;
    const position = window.rowAt(node.scrollTop + 1);
    const next = new Map<string, ReviewFile>();
    const want = (index: number) => {
      const { file } = rows[index];
      if (allClosed === closed.has(file.key)) next.set(file.key, file);
    };
    if (position) {
      // Every open file in view, however many: at the list's end nothing
      // scrolls further to bring one up. Then a few of the nearest drawn.
      const bottom = window.rowAt(node.scrollTop + node.clientHeight - 1) ?? position;
      for (let index = position.index; index <= bottom.index; index++) want(index);
      for (const item of [...window.items].sort((a, b) => Math.abs(a.index - position.index) - Math.abs(b.index - position.index))) {
        if (next.size >= 8) break;
        want(item.index);
      }
    }
    if (destination && !next.has(destination.file)) {
      const index = fileAt.get(destination.file)?.first;
      const file = index === undefined ? undefined : rows[index].file;
      if (file && allClosed === closed.has(file.key)) next.set(file.key, file);
    }
    if (!position && !next.size && rows.length && allClosed === closed.has(rows[0].file.key)) next.set(rows[0].file.key, rows[0].file);
    // Keep an estimate when a file leaves the data window so other file
    // positions don't shrink back to the unopened placeholder height.
    const last = window.readTotal();
    listing.data.forEach((value, key) => {
      const range = fileAt.get(key);
      if (!range || !value.comparison || allClosed !== closed.has(key)) return;
      const header = window.rowOf(range.first);
      const end = range.end === rows.length ? last : window.rowOf(range.end)?.start;
      if (header && end !== undefined) measures.current.set(key, end - header.end);
    });
    if (pickedFile) next.set(pickedFile.key, pickedFile);
    files.retain([...next.values()]);
  });

  useLayoutEffect(() => { noticeThreads(reading.seen, talk); }, [talk, reading]);

  // Runs after every layout, over the rows drawn alone.
  useLayoutEffect(() => {
    const node = scroll.current;
    if (!node) return;
    const bottom = node.scrollTop + node.clientHeight;
    const keys = new Set(answering);
    for (const item of window.items) {
      const row = rows[item.index];
      if (row.kind !== "part") continue;
      const thread = row.note.key;
      const key = placed.keys.get(thread);
      if (!key) continue;
      keys.add(key);
      if (row.part.kind !== "foot") continue;
      const replies = talk.replies(key);
      const first = noteAt.get(thread);
      const top = first === undefined ? undefined : window.rowOf(first)?.end;
      if (!replies?.rows.length || top === undefined) continue;
      threadHeights.current.set(thread, item.start - top);
      if (!replies.more && item.start < bottom && item.end > node.scrollTop) {
        shownReplies.current.set(key, replies.first + replies.rows.length - 1);
      }
    }
    const loading = loadingReplies.current;
    if (loading) {
      const focused = node.ownerDocument.activeElement?.closest<HTMLElement>("[data-thread-load]")?.dataset.threadLoad;
      loading.focus = focused === threadRow(loading.key) + "/" + loading.where;
    }
    const wanted = JSON.stringify([...keys]);
    if (wanted === retained.current) return;
    retained.current = wanted;
    discussions.retainReplies([...keys]);
  });

  useEffect(() => {
    const shown = shownReplies.current;
    return () => shown.forEach((count, key) => readThread(reading.seen, key, count));
  }, [reading]);

  // Kept over a move of the list to another window: the width there is a
  // change from the one here.
  const listWidth = useRef<number>(undefined);
  useLayoutEffect(() => {
    const node = scroll.current;
    const owner = node?.ownerDocument.defaultView;
    if (!node || !owner) return;
    listWidth.current ??= node.clientWidth;
    const observer = new owner.ResizeObserver(() => {
      if (node.clientWidth === listWidth.current) return;
      listWidth.current = node.clientWidth;
      measures.current.clear();
      threadHeights.current.clear();
      rowWindow.current.measureDrawn("reset");
    });
    observer.observe(node);
    return () => observer.disconnect();
  }, [window.movedTo]);

  // A file or note jump has two stages. Its header exists immediately,
  // then the line becomes addressable when the immutable diff arrives.
  // Near the list's end it also waits for the end to stop moving.
  useLayoutEffect(() => {
    const node = scroll.current;
    if (!destination || !node) return;
    const headerAt = fileAt.get(destination.file)?.first;
    if (headerAt === undefined) {
      if (listing.complete) jump(undefined);
      return;
    }
    const note = (destination.note && noteAt.get(destination.note)) ?? (destination.thread && noteAt.get(destination.thread));
    const gap = destination.gap && gapAt.get(destination.gap);
    const line = destination.line && lineAt(destination.line);
    const index = typeof note === "number" ? note : typeof gap === "number" ? gap : line ?? headerAt;
    const positioned = window.rowOf(index);
    if (!positioned) return;
    const waiting = !!destination.line && index === headerAt && !listing.data.get(destination.file);
    const top = Math.max(0, positioned.start - (destination.offset ?? 0));
    const from = node.scrollTop;
    if (Math.abs(node.scrollTop - top) > 1) {
      node.scrollTop = top;
      window.movedItself();
    }
    setActive(destination.file);
    const short = node.scrollTop < top - 1;
    if (destination.offset === undefined) landed.current = short ? destination.file : undefined;
    if (waiting) return;
    if (short) {
      // Files not yet listed or read, and rows not yet drawn or measured,
      // can still move the end. After a move, its scroll draws the list again.
      if (node.scrollTop !== from || (!listing.complete && !listing.failure)) return;
      window.measureDrawn();
      const first = window.rowAt(node.scrollTop + 1);
      if (!first || !window.atEnd || window.items[0].index > first.index || window.readTotal() !== window.totalSize) return;
      // A failed list reads no more files.
      if (!listing.failure && window.items.some(({ index }) => {
        const row = rows[index];
        return index >= first.index && row.kind === "placeholder" && !row.failure;
      })) return;
    }
    const { contextFocus, ...place } = destination;
    if (contextFocus) {
      const gapIndex = gapAt.get(contextFocus.key);
      const control = gapIndex === undefined ? null : node.querySelector<HTMLElement>('[data-index="' + gapIndex + '"]');
      const button = control?.querySelector<HTMLElement>(`[data-context-action="${contextFocus.action}"]`) ??
        control?.querySelector<HTMLElement>("button");
      (button ?? node).focus({ preventScroll: true });
    } else if (destination.focus) {
      const row = node.querySelector<HTMLElement>('[data-index="' + index + '"]');
      if (!row) return;
      const control = row.querySelector<HTMLElement>(
        destination.note ? "textarea, [data-note-focus]" : rows[index].kind === "line" ? ".kdg-add-note" : "button",
      );
      (control ?? node).focus({ preventScroll: true });
    }
    view.place = place;
    jump(undefined);
  }, [destination, rows, fileAt, noteAt, gapAt, lineAt, window, listing.data, listing.complete, listing.failure, view]);

  useLayoutEffect(() => {
    if (focusLater && !review.loading) {
      setFocusLater(undefined);
      jump(focusLater);
    }
  }, [focusLater, review.loading]);

  function go(place: Location, expand = true) {
    setRevealFile(place.file);
    if (expand && allClosed !== closed.has(place.file)) {
      const next = new Set(closed);
      if (allClosed) next.add(place.file);
      else next.delete(place.file);
      setClosed(next);
    }
    jump(place);
  }

  function toggleThread(key: ThreadKey, note: InlineNote) {
    const next = new Set(openThreads);
    const { file } = note.location;
    if (!next.delete(key)) {
      next.add(key);
      if (!talk.replies(key)?.rows.length) discussions.openReplies(key);
      else if (threadPlaces.current.has(note.key)) jump(threadPlaces.current.get(note.key));
      threadPlaces.current.delete(note.key);
    } else {
      const place = readingPlace();
      const inside = place?.thread === note.key;
      if (inside) {
        // Its rows go from above and under the top edge. Stand at its head.
        threadPlaces.current.set(note.key, place);
        jump({ file, note: note.key, offset: 0, focus: true });
      }
      const shown = shownReplies.current.get(key);
      if (shown !== undefined) readThread(reading.seen, key, shown);
      shownReplies.current.delete(key);
      threadHeights.current.delete(note.key);
    }
    setOpenThreads(next);
  }

  function loadReplies(key: ThreadKey, note: InlineNote, where: "first" | "earlier" | "later") {
    const replies = talk.replies(key);
    if (where === "first" || !replies?.rows.length) return discussions.openReplies(key);
    const row = where === "later" ? threadRow(key) + "/later" : replyRow(threadRow(key), replies.rows[0]);
    const index = noteAt.get(row);
    const at = index === undefined ? undefined : window.rowOf(index);
    const edge = where === "later" ? replies.first + replies.rows.length - 1 : replies.first;
    if (at && scroll.current) {
      loadingReplies.current = { key, file: note.location.file, row, where, edge, offset: at.start - scroll.current.scrollTop, focus: false };
    }
    discussions.moreReplies(key, where);
  }

  function showCode({ location }: InlineNote) {
    const height = scroll.current?.clientHeight ?? 0;
    jump({ file: location.file, line: location, offset: Math.round(height / 2), focus: true });
  }

  /** Below what stands over the list. */
  function showMessage({ key, location }: InlineNote, row: string) {
    jump({ file: location.file, note: row, thread: key, offset: row === key ? 0 : pin.current?.offsetHeight ?? 0, focus: true });
  }

  function showContext(row: ContextRow, index: number, action: ContextAction) {
    const node = scroll.current;
    const position = window.rowOf(index);
    setContext(value => changeContext(value, row, action));
    const contextFocus = { key: row.key, action };
    const following = action === "up" ? window.rowOf(index + 1) : null;
    // Reveal toward the gap while keeping the adjacent code in place.
    if (node && following) {
      jump({ ...rowPlace(rows[index + 1], following.start - node.scrollTop), contextFocus });
    } else {
      const { file: { key }, after, gap } = row;
      jump({ file: key, gap: action === "less" ? row.key : undefined,
        line: linePlace(key, "after", action === "less" ? gap : after),
        offset: node && position ? position.start - node.scrollTop : undefined, contextFocus });
    }
  }

  function fold(file: ReviewFile) {
    const place = readingPlace(true);
    const open = allClosed === closed.has(file.key);
    if (open && place?.file === file.key) foldedPlace.current = place;
    const next = new Set(closed);
    if (next.has(file.key)) next.delete(file.key);
    else next.add(file.key);
    setClosed(next);
    if (!open && foldedPlace.current?.file === file.key) {
      jump(foldedPlace.current);
      foldedPlace.current = undefined;
    } else if (open && place?.file === file.key) jump({ file: file.key });
  }

  function collapse() {
    if (!allClosed) {
      foldedPlace.current = readingPlace(true);
      if (foldedPlace.current) jump({ file: foldedPlace.current.file });
    } else if (foldedPlace.current) {
      jump(foldedPlace.current);
      foldedPlace.current = undefined;
    }
    setAllClosed(!allClosed);
    setClosed(new Set());
  }

  function closeDrawer(restore: boolean) {
    setDrawer(false);
    const place = drawerPlace.current;
    drawerPlace.current = undefined;
    if (!restore) return;
    if (place?.focus) go(place);
    else filesButton.current?.focus({ preventScroll: true });
  }

  function openInput(input: BranchInput) {
    if (!input.location) {
      closeDrawer(false);
      setFocusReply(input.id);
      setDiscussions(true);
      void model.openInputThread(input);
      return;
    }
    setDiscussions(false);
    if (!returnPlace) setReturnPlace(readingPlace());
    if (!sameRound(input.round, review.current)) void model.select(input.round);
    closeDrawer(false);
    setFocusLater({ file: input.location.file, line: input.location, note: editorKey(input.id), focus: true });
    go({ file: input.location.file }, true);
  }

  function beginTransfer(source: TransferSource) {
    if (!round || !model.canTransfer(source)) return;
    closeDrawer(false);
    setDiscussions(false);
    setTransfer({ source, current: round, key: crypto.randomUUID() });
    void model.loadTransferThread(source);
  }

  function confirmTransfer() {
    if (!choosing) return;
    const { source, current, key, destination } = choosing;
    void model.confirmTransfer(source, current, key, destination)?.then(result => {
      if (!result) return;
      setTransfer(value => value?.key === key ? undefined : value);
      if ("input" in result) openInput(result.input);
      else if (result.draft) openDraft(result.draft);
    });
  }

  function openDraft(draft: ReviewDraft) {
    if (draft.isReply) {
      const thread = model.thread(draft.threadId);
      if (thread) openDiscussion(thread);
      return;
    }
    const location = model.location(draft);
    if (!location) return;
    setDiscussions(false);
    if (!returnPlace) setReturnPlace(readingPlace());
    const round = { reviewUid: draft.message.reviewUid, number: draft.round };
    if (!sameRound(round, review.current)) void model.select(round);
    closeDrawer(false);
    setFocusLater({ file: location.file, line: location, note: draftKey(draft.message.messageId), focus: true });
    go({ file: location.file });
  }

  function openDiscussion(thread?: ReviewThread) {
    closeDrawer(false);
    setFocusReply(undefined);
    setDiscussions(true);
    void model.openThread(thread);
  }

  function closeDiscussions() {
    setDiscussions(false);
    discussionsButton.current?.focus();
  }

  function assignButton(reviewUid: string, origin: string) {
    const snapshot = review.snapshot;
    if (!snapshot || !review.ready) return;
    const toolbar = origin === "toolbar";
    const summary = currentReview?.current.reviewUid === reviewUid ? currentReview : undefined;
    const name = !toolbar && round?.reviewUid === reviewUid ? implementerName : undefined;
    const target = summary ? `Review #${summary.number}` : "this discussion";
    const label = name ? `Change implementer for ${target}. Current implementer: ${name}` : `Assign implementer for ${target}`;
    const open = assignmentOpen?.origin === origin;
    return <Button size="sm" label={label} title={label} expanded={open} controls={open ? assignId : undefined}
      className={toolbar ? undefined : "kdg-discussion-implementer"}
      variant={toolbar ? "secondary" : "ghost"} onClick={event => {
        if (open) return setAssigning(undefined);
        setAssigning({ reviewUid, summary, snapshot, selected: round, anchor: event.currentTarget, origin });
      }}>{name ? <>Implementer{summary && ` #${summary.number}`} · <bdi>{name}</bdi></>
        : toolbar || !summary ? "Assign…" : `Assign #${summary.number}`}</Button>;
  }

  function freshReplies(key: ThreadKey, replies: number) {
    return replies - (reading.seen.get(key) ?? replies);
  }

  /** The same thread with the steps the person may take. They are known for
   * the chosen review alone. */
  function actingThread({ root: { revision } }: ReviewThread) {
    if (revision.message.reviewUid === round?.reviewUid) return model.thread(revision.threadId);
  }

  function partContent({ note, part }: Extract<StreamRow, { kind: "part" }>) {
    const key = placed.keys.get(note.key);
    const item = key && talk.thread(key);
    if (!key || !item) return;
    const acting = part.kind === "foot" ? actingThread(item.thread) : undefined;
    return <ThreadPartRow part={part} total={item.replies} replies={talk.replies(key)} seats={review.seats} panes={panes} copy={copy}
      load={where => loadReplies(key, note, where)} code={() => showCode(note)}>
      {acting && <Button size="sm" disabled={review.loading} onClick={() => openDiscussion(acting)}>Open discussion</Button>}
    </ThreadPartRow>;
  }

  function threadPin() {
    const key = pinned && placed.keys.get(pinned);
    const item = key && talk.thread(key);
    const index = pinned && noteAt.get(pinned);
    const head = typeof index === "number" ? rows[index] : undefined;
    if (!key || !item || head?.kind !== "note" || !openThreads.has(key)) return;
    const { note } = head;
    const replies = talk.replies(key);
    const last = replies && !replies.more ? replies.rows[replies.rows.length - 1] : undefined;
    return <ThreadPin pin={pin} item={item} fresh={freshReplies(key, item.replies)} open toggle={() => toggleThread(key, note)}
      code={() => showCode(note)} first={() => showMessage(note, note.key)}
      latest={last && (() => showMessage(note, replyRow(note.key, last)))} />;
  }

  function noteContent(row: Extract<StreamRow, { kind: "note" }>) {
    const { note: { key, location } } = row;
    const inline = placed.keys.get(key);
    const item = inline && talk.thread(inline);
    if (inline && item) {
      const acting = actingThread(item.thread);
      return <ThreadHead item={item} fresh={freshReplies(inline, item.replies)} open={openThreads.has(inline)}
        toggle={() => toggleThread(inline, row.note)} seats={review.seats} panes={panes} copy={copy}>
        {assignButton(item.review.current.reviewUid, "inline/" + inline)}
        {acting && <ReviewThreadClosing thread={acting} locked={!model.canWrite()} submit={action => void model.submit(acting, action)} />}
      </ThreadHead>;
    }
    const input = notes.editors.get(key);
    if (input) return <div data-review-editor={key}>
      <BranchEditor input={input} model={model} copy={copy} done={draft => go({ file: location.file, line: location,
        note: draft && draftKey(draft.message.messageId), focus: true })} />
    </div>;
    const draft = notes.saved.get(key);
    if (draft) return <SavedBranchDraft item={draft} location={location} copy={copy} enabled={model.canWrite()} edit={() => {
      const created = model.createInput(location, draft);
      if (created) jump({ file: location.file, note: editorKey(created.id), line: location, focus: true });
    }} />;
    const threadId = notes.threads.get(key);
    const thread = threadId && model.thread(threadId);
    if (!thread) return;
    return <article className="kdg-stream-note" tabIndex={-1} data-note-focus>
      <BranchPost post={thread.root} seats={review.seats} panes={panes} copy={copy} />
      <div className="kdg-review-row">
        <Button size="sm" disabled={review.loading} onClick={() => openDiscussion(thread)}>
          Open discussion · {threadStatus(thread)}
        </Button>
        {assignButton(thread.root.revision.message.reviewUid, "inline/" + thread.root.revision.threadId)}
        <ReviewThreadClosing thread={thread} locked={!model.canWrite()} submit={action => void model.submit(thread, action)} />
      </div>
    </article>;
  }

  // The first one is said in full: what the last operation came to, ahead of a
  // recovery that has been failing since before it.
  const problems: ReviewProblem[] = [];
  if (listing.failure) problems.push({ key: "listing", text: rangeProblem(listing.failure) ?? "Couldn’t read this comparison.",
    action: <Button size="sm" onClick={restart}>Reload comparison</Button> });
  if (review.draftFailure) {
    const { input, error } = review.draftFailure;
    problems.push({ key: "draft", text: reviewErrors[error], where: `${input.path} · ${reviewInputLabel(input)}` });
  }
  if (review.failure) problems.push({ key: "review", text: review.failure === "inputLimit"
    ? "Finish or discard an unsaved input before opening another editor." : reviewErrors[review.failure] });
  if (review.inputFailure) problems.push({ key: "recovery", text: "Private recovery: " + reviewErrors[review.inputFailure],
    action: <Button size="sm" disabled={review.loading} onClick={() => { void model.refresh(); }}>Retry recovery</Button> });

  const groups = new Map<string, typeof window.items[number][]>();
  for (const item of window.items) {
    const key = rows[item.index].file.key;
    const group = groups.get(key);
    if (group) group.push(item);
    else groups.set(key, [item]);
  }

  return <section className="kdg-branch-review kdg-review" aria-label="Branch review" onPointerDownCapture={event => {
    const target = event.target;
    const Element = event.currentTarget.ownerDocument.defaultView?.Element;
    if (!Element || !(target instanceof Element)) return;
    if (target.closest("[data-review-mode-switch]")) modePlace.current = readingPlace(true);
    if (!drawer && filesButton.current?.contains(target)) drawerPlace.current = readingPlace(true);
  }} onKeyDown={event => {
    if (event.key !== "Escape" || event.defaultPrevented || event.nativeEvent.isComposing) return;
    event.stopPropagation();
    if (assignmentOpen) {
      assignmentOpen.anchor.focus({ preventScroll: true });
      setAssigning(undefined);
    } else if (choosing) {
      if (!review.loading) setTransfer(undefined);
    } else if (drawer) closeDrawer(true);
    else if (showDiscussions) closeDiscussions();
    else back();
  }}>
    <header className="kdg-stream-bar">
      <div className="kdg-stream-comparison">{header}</div>
      <div role="group" aria-label="Review diff view" className="kdg-stream-views">
        {(["inline", "split"] as const).map(value => <Button key={value} size="sm" pressed={mode === value}
          data-review-mode-switch={mode !== value ? value : undefined}
          onClick={() => {
            if (value === mode) return;
            jump(modePlace.current ?? readingPlace(true) ?? view.place);
            modePlace.current = undefined;
            setMode(value);
          }}>{value === "inline" ? "Inline" : "Split"}</Button>)}
        <Button size="sm" onClick={collapse}>{allClosed ? "Expand all" : "Collapse all"}</Button>
      </div>
      <span role="status" className="kdg-review-busy">{review.loading && "Updating review…"}</span>
    </header>
    <BranchReviewFinish review={review} model={model} inputs={entries} comparison={comparison} comparisonLabel={comparisonLabel}
      people={people} copy={copy} problems={problems} openDrafts={() => {
        setDrafts(true);
        if (filesButton.current?.offsetParent) setDrawer(true);
      }} actions={<>
      {returnPlace && <Button size="sm" onClick={() => {
        setDiscussions(false);
        go(returnPlace);
        setReturnPlace(undefined);
        setDrafts(false);
        setRevealFile(returnPlace.file);
      }}>Back to reading</Button>}
      {currentReview && review.snapshot && <Button size="sm" ref={discussionsButton} expanded={showDiscussions}
        disabled={!showDiscussions && review.loading} onClick={() => showDiscussions ? closeDiscussions() : openDiscussion()}>
        {showDiscussions ? "Back to changes" : "Discussions"}
      </Button>}
      {currentReview && assignButton(currentReview.current.reviewUid, "toolbar")}
      <BranchReviewNotify key={round && JSON.stringify([round.reviewUid, round.number])} round={round}
        current={currentReview && sameRound(currentReview.current, round) ? currentReview : undefined}
        notifications={model.notifications} directory={recipientDirectory} knownPeople={people} />
      <Button size="sm" className="kdg-stream-files-toggle" ref={filesButton} expanded={drawer}
        onClick={() => {
          if (drawer) closeDrawer(true);
          else {
            drawerPlace.current ??= readingPlace(true);
            setDrawer(true);
          }
        }}>{drawer ? "Hide files" : "Files & drafts"}</Button>
      </>} />
    {assignmentOpen && <BranchReviewImplementer key={assignmentOpen.origin} id={assignId}
      model={assignment} reviewUid={assignmentOpen.reviewUid} summary={assignmentOpen.summary} snapshot={assignmentOpen.snapshot}
      anchor={assignmentOpen.anchor} panes={panes} teams={teams} close={() => setAssigning(undefined)} />}
    {(anotherSnapshot || continueReview || otherInputs > 0) &&
      <div className="kdg-stream-status">
        {continueReview && <Button size="sm" disabled={review.loading} onClick={() => void model.select(continueReview.current)}>
          Continue review #{continueReview.number}
        </Button>}
        {otherInputs > 0 && <div role="status">
          Unsaved inputs from another comparison or round ({otherInputs})
          <Button size="sm" onClick={() => {
            setDrafts(true);
            if (filesButton.current?.offsetParent) setDrawer(true);
          }}>Show drafts</Button>
        </div>}
        {anotherSnapshot && (nextRound ?? <span role="status">This round covers another snapshot. Choose a review for this comparison.</span>)}
      </div>}
    {choosing && <BranchDraftTransfer source={choosing.source} destination={choosing.destination}
      thread={destinationThread} round={choosing.current.number} enabled={model.canTransfer(choosing.source)} busy={review.loading}
      cancel={() => setTransfer(undefined)} confirm={confirmTransfer} />}
    <div className="kdg-stream-layout">
      <div className="kdg-stream-scroll" ref={scroll} role="region" aria-label="Branch changes" tabIndex={0}
        inert={showDiscussions}
        onScroll={recordPlace} onWheel={() => { if (destination) jump(undefined); }}
        onTouchStart={() => { if (destination) jump(undefined); }}
        onKeyDown={event => { if (destination && scrollKeys.has(event.key)) jump(undefined); }}>
        {!rows.length && <p className="kdg-stream-empty" role="status">{listing.failure ? "Comparison unavailable."
          : !listing.complete ? "Reading branch changes…" : listing.files.length ? "No matching files." : "No file changes."}</p>}
        {threadPin()}
        <div className="kdg-stream-content" style={{ height: window.totalSize }}>
          {[...groups].map(([key, items]) => {
            const file = rows[items[0].index].file;
            const source = items.map(item => rows[item.index]).find(row => row.kind === "line");
            return <LineColors key={key} row={source} render={colors => items.map(item => {
              const row = rows[item.index];
              let content: ReactNode;
              if (row.kind === "header") {
                const expanded = allClosed === closed.has(key);
                content = <header className="kdg-stream-file-header">
                  <Button size="sm" variant="ghost" expanded={expanded} label={(expanded ? "Collapse " : "Expand ") + file.path}
                    onClick={() => fold(file)}><DisclosureChevron open={expanded} /></Button>
                  <bdi dir="ltr" title={file.path}>{file.path}</bdi>
                  <FileStats counts={listing.counts.get(key)} />
                  <label><Checkbox checked={viewed.has(key)} onChange={() => {
                    const next = new Set(viewed);
                    if (next.has(key)) next.delete(key);
                    else next.add(key);
                    if (hideViewed && next.has(key)) setRevealFile(undefined);
                    setViewed(next);
                  }} /> Viewed</label>
                </header>;
              } else if (row.kind === "placeholder") {
                content = <div className="kdg-stream-placeholder" style={{ height: row.height }}>
                  {row.failure ? <>{rangeProblem(row.failure) ?? "Couldn’t read this file."}
                    <Button size="sm" onClick={() => row.failure === "stale" ? restart() : files.retry(file)}>Retry</Button>
                  </> : "Reading file…"}
                </div>;
              } else if (row.kind === "info") {
                const { before, after, edits } = row.comparison;
                content = <div className="kdg-stream-placeholder">
                  <strong>{edits?.length === 0 ? "No line changes" : "Line comparison unavailable"}</strong>
                  <div>Before · {describeFile(before)}</div><div>After · {describeFile(after)}</div>
                </div>;
              } else if (row.kind === "note") {
                content = noteContent(row);
              } else if (row.kind === "part") {
                content = partContent(row);
              } else if (row.kind === "gap") {
                content = <ContextControls row={row} change={action => showContext(row, item.index, action)} />;
              } else {
                const destination = choosing?.destination?.location;
                const changeGutter: ChangeGutter = {
                  width: 22,
                  render: (side, line) => <ReviewLineButton side={side} line={line}
                    active={choosing
                      ? destination?.file === key && destination.side === side && destination.first <= line && destination.end > line
                      : openInputs.some(input => input.location.file === key && input.location.side === side &&
                        input.location.first <= line && input.location.end > line)}
                    disabled={choosing && (!!choosingReply || review.loading)}
                    pick={(side, line, extend) => {
                      const location = { file: key, side, first: line, end: line + 1 };
                      if (choosing) {
                        if (choosingReply || review.loading) return;
                        const destination = model.transferDestination(location, choosing.destination, extend);
                        setTransfer({ ...choosing, key: crypto.randomUUID(), destination });
                        return;
                      }
                      if (!review.snapshot) {
                        void model.refresh();
                        return;
                      }
                      const input = model.createInput(location, undefined, extend);
                      if (input) jump({ file: key, line: input.location, note: editorKey(input.id), focus: true });
                    }} />,
                };
                content = <div className={`kd-code kd-diff kd-diff--${mode} kd-code--wrap`}>
                  <div className="kd-code__row">
                    <DiffLineCells row={row.line} mode={mode} side={row.text.sources.after.text ? "after" : "before"}
                      colors={colors ?? undefined} sources={row.text.sources} changeGutter={changeGutter} />
                  </div>
                </div>;
              }
              return <div className="kdg-stream-row" ref={window.measure} key={item.key} data-index={item.index}
                style={{ top: item.start }}>{content}</div>;
            })} />;
          })}
        </div>
      </div>
      {showDiscussions && <BranchReviewDiscussions model={model} inputs={entries} focusInput={focusReply} panes={panes} copy={copy}
        assign={assignButton} />}
      <aside className="kdg-stream-sidebar" data-drawer={drawer || undefined} aria-label="Review navigation">
        <BranchReviewSidebar files={visible} listing={listing} viewed={viewed} active={active} filter={filter}
          setFilter={value => { setRevealFile(undefined); setFilter(value); }} hideViewed={hideViewed}
          hide={value => { setRevealFile(undefined); setHideViewed(value); }} open={file => {
            setDiscussions(false);
            go({ file: file.key, focus: drawer });
            closeDrawer(false);
          }} drafts={drafts} setDrafts={setDrafts} model={model} inputs={entries}
          comparison={comparison} copy={copy} openInput={openInput} openDraft={openDraft}
          beginTransfer={beginTransfer} />
      </aside>
    </div>
  </section>;
}

function ContextControls({ row, change }: { row: ContextRow; change(action: ContextAction): void }) {
  return <div className="kdg-stream-gap">
    <span>{row.count ? `${row.count} unchanged line${row.count === 1 ? "" : "s"}` : `All ${row.total} lines shown`}</span>
    {row.down && <Button size="sm" variant="ghost" data-context-action="down"
      title="Continue from the code above" label={`Show ${contextStep} more lines after the code above`}
      onClick={() => change("down")}><ChevronDownIcon />{contextStep} more</Button>}
    {row.up && <Button size="sm" variant="ghost" data-context-action="up"
      title="Show what comes before the code below" label={`Show ${contextStep} more lines before the code below`}
      onClick={() => change("up")}><ChevronUpIcon />{contextStep} more</Button>}
    {row.count > 0 && <Button size="sm" variant="ghost" data-context-action="all" onClick={() => change("all")}>Show all</Button>}
    {row.reset && <Button size="sm" variant="ghost" data-context-action="less" onClick={() => change("less")}>Show less</Button>}
  </div>;
}

function LineColors({ row, render }: {
  row?: StreamRow;
  render(colors: ReturnType<typeof useHighlights>): ReactNode;
}) {
  const text = row?.kind === "line" ? row.text : undefined;
  const values = useMemo(() => text ? [text.sources.before.text, text.sources.after.text] : null, [text]);
  const colors = useHighlights(values, text?.lang ?? null);
  return render(colors);
}
