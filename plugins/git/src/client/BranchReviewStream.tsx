import { useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import { useHighlights } from "@keepdeck/code-kit";
import type { PaneSnapshot, ReviewDraft, ReviewProvenance, ReviewRound, ReviewSummary, ReviewThread, TeamSnapshot } from "@keepdeck/plugin-api";
import { Button, Checkbox, ChevronDownIcon, ChevronUpIcon, DisclosureChevron } from "@keepdeck/ui-kit";
import { DiffLineCells, type ChangeGutter } from "@keepdeck/ui-kit/DiffView";
import { useRowWindow } from "@keepdeck/ui-kit/useRowWindow";
import { describeFile } from "./Comparison";
import { BranchDraftTransfer, BranchEditor, BranchPost, SavedBranchDraft, reviewInputLabel, type CopyReviewText } from "./BranchReviewNotes";
import { BranchReviewFinish, type ReviewProblem } from "./BranchReviewFinish";
import { BranchReviewNotify } from "./BranchReviewNotify";
import { BranchReviewImplementer } from "./BranchReviewImplementer";
import { BranchReviewDiscussions } from "./BranchReviewDiscussions";
import { DiscussionList } from "./DiscussionList";
import type { ThreadSpot } from "./discussionPlaces";
import type { BranchDiscussions, DiscussionFilter, ReadThread } from "./discussionStore";
import { BranchReviewThread, ThreadAnswer } from "./BranchReviewThread";
import { BranchReviewSidebar, FileStats } from "./BranchReviewSidebar";
import { ReviewLineButton } from "./ReviewLineButton";
import { useHeldReply, type HeldPoint } from "./useHeldReply";
import { rangeProblem } from "./Range";
import { reviewErrors } from "./ReviewPanel";
import { reviewRecipientDirectory, reviewRecipientLabel } from "./ReviewRecipients";
import { ReviewThreadActions, ReviewThreadClosing, threadStatus } from "./ReviewThreadActions";
import { createBranchReviewAssignment } from "./branchReviewAssignment";
import type { AssignmentChanges } from "./reviewModel";
import type { BranchReviewFiles, ReviewFile } from "./branchReviewFiles";
import {
  fileOnPath, sameRound, transferThread, type BranchInput, type BranchLineInput, type BranchReplyInput, type BranchReviewInputs, type BranchReviewModel, type ReviewLocation,
  type TransferDestination, type TransferSource,
} from "./branchReviewModel";
import {
  changeContext, contextStep, estimateStreamRow, fileDiffs, rememberInlineNotes, streamRowKey, streamRows, type ContextAction, type ContextRow,
  type InlineNote, type ReviewContext, type ReviewMode, type StreamRow,
} from "./branchReviewRows";
import {
  keepRecent, lastReplyOf, noDiscussions, noticeThread, readThread, threadKey, withOpen, type DeleteComment, type DiscussedThread, type InlineDiscussions, type ReplyStop,
  type ThreadKey, type ThreadLayout, type ThreadReading,
} from "./branchReviewThreads";
import "./branchReview.css";

type Location = { file: string; line?: ReviewLocation; note?: string; gap?: string; offset?: number; focus?: boolean };
type Destination = Location & { contextFocus?: { key: string; action: ContextAction } };
export type ReviewView = {
  place?: Location;
  /** What was read in an open discussion there. */
  reading?: HeldPoint;
  filter: string;
  hideViewed: boolean;
  mode: ReviewMode;
  viewed: Set<string>;
  closed: Set<string>;
  collapseAll: boolean;
  current?: ReturnType<BranchReviewModel["getSnapshot"]>["current"];
  published?: ReturnType<BranchReviewModel["getSnapshot"]>["current"];
  threads?: ThreadReading;
  /** Reasons for a return begun and not sent. */
  reasons?: Map<ThreadKey, string>;
  /** Questions to an agent not sent yet, by review, round and thread. */
  questions?: Map<string, string>;
  arrive?: Arrival;
};
/** A discussion to open in another comparison: one to decide on there, or
 * the one a person left here, with the place it stood at. */
export type Arrival = {
  key: ThreadKey;
  item: DiscussedThread;
  place?: Location;
  /** What was read in it, and how its replies stood. */
  point?: HeldPoint;
  layout?: ThreadLayout;
  /** It was read beside its quotation, in a list narrowed so. */
  filter?: DiscussionFilter;
};
/** A panel with one discussion in it is all of a list. */
const quotationList = { rowAt: () => ({ index: 0, start: -1 }), rowOf: () => undefined, movedItself() {}, measureDrawn() {} };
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
  discussions?: InlineDiscussions | BranchDiscussions;
  related(input: BranchInput): boolean;
  view: ReviewView;
  panes: PaneSnapshot[];
  teams?: TeamSnapshot[];
  comparisonLabel?: string;
  previousComparison?: boolean;
  copy: CopyReviewText;
  restart(): void;
  nextRound?: ReactNode;
  /** The way to the comparison of a recorded round. Undefined when it is the
   * open one, and when this host cannot open it. `left` is where to come back to here. */
  openRound?(round: ReviewProvenance, current: ReviewRound): ((arrive: Arrival, left: Arrival) => void) | undefined;
  changes?: AssignmentChanges;
  back(): void;
  header: ReactNode;
};

export function BranchReviewStream({ comparison, files, model, inputs, discussions: published = noDiscussions, related, view, panes, teams, comparisonLabel, previousComparison, copy, restart, nextRound, openRound, changes, back, header }: Props) {
  const { recorded } = files;
  const listing = useSyncExternalStore(files.subscribe, files.getSnapshot);
  const review = useSyncExternalStore(model.subscribe, model.getSnapshot);
  const storedEntries = useSyncExternalStore(inputs.subscribe, inputs.getSnapshot);
  const talk = useSyncExternalStore(published.subscribe, published.getSnapshot);
  const { places } = talk;
  const entries = useMemo(() => review.inputsReadable ? storedEntries.filter(related) : [],
    [related, review.inputsReadable, storedEntries]);
  const scroll = useRef<HTMLDivElement>(null);
  const filesButton = useRef<HTMLButtonElement>(null);
  const discussionsButton = useRef<HTMLButtonElement>(null);
  const [prepare] = useState(fileDiffs);
  const [rememberNotes] = useState(rememberInlineNotes);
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
  const { remove: removeComment } = published;
  const remove = useMemo<DeleteComment | undefined>(() => removeComment && (async post => {
    const failure = await removeComment(post);
    if (!failure) model.commentDeleted(post.revision.message);
    return failure;
  }), [removeComment, model]);
  // All discussions of this branch and base, not those of the chosen review.
  const all = "readReviews" in published ? { store: published, view: published.getSnapshot() } : undefined;
  const [chosenOnly, setChosenOnly] = useState(false);
  const [quoted, setQuoted] = useState<{ open?: ThreadKey; last?: ThreadKey }>({});
  const standing = quoted.open ?? quoted.last;
  // Outlives the page of the list that brought it: the way goes on from there.
  const stood = useRef<ThreadSpot>(undefined);
  const standingSpot = standing === undefined ? undefined : all?.view.spot(standing);
  if (standingSpot) stood.current = standingSpot;
  const position = standing === undefined ? undefined : all?.view.position(standing);
  // The step being read, and the discussion it led to until it is shown.
  const stepping = useRef<object>(undefined);
  const [stepped, setStepped] = useState<ThreadKey>();
  const [assignment] = useState(() => createBranchReviewAssignment(files, changes));
  const assignId = useId();
  const [assigning, setAssigning] = useState<{
    reviewUid: string; summary?: ReviewSummary; snapshot: string; selected?: ReviewRound; anchor: HTMLButtonElement; origin: string;
  }>();
  const [focusReply, setFocusReply] = useState<string>();
  const [active, setActive] = useState<string>();
  const [revealFile, setRevealFile] = useState(view.place?.file);
  const [threadReading] = useState<ThreadReading>(() => view.threads ?? { open: new Set(), seen: new Map() });
  const [openThreads, setOpenThreads] = useState(threadReading.open);
  const [focusAnswer, setFocusAnswer] = useState<string>();
  // Of the threads opened last: where their replies stood, how many were
  // shown to the end, and where in a folded one the person was.
  const threadLayouts = useRef(new Map<ThreadKey, ThreadLayout>());
  const shownReplies = useRef(new Map<ThreadKey, number>());
  const threadStops = useRef(new Map<ThreadKey, ReplyStop>());
  // The list takes rows off the page, and another comparison all of it.
  const [returnReasons] = useState(() => view.reasons ?? new Map<ThreadKey, string>());
  const [questions] = useState(() => view.questions ?? new Map<string, string>());
  const retained = useRef("[]");
  const openKeys = useRef<ThreadKey[]>([]);
  // The replies asked for, and whether the keyboard is at the button for them.
  const loadingReplies = useRef<{ key: ThreadKey; where: "earlier" | "later"; edge: number; focus: boolean }>(undefined);
  // Replies left in the middle are read again first. Until then, their head.
  const [leftReading] = useState(() => view.reading && !view.arrive && view.place?.note === threadRow(view.reading.key)
    ? { ...view.reading, waiting: true, ask: true } : undefined);
  // Back at a quotation: the step the person left from is not there yet.
  const quoteReturn = useRef<ThreadKey>(undefined);
  const quotePanel = useRef<HTMLElement>(null);
  // Read at the press that leaves it, which takes the focus from its field.
  const quotePoint = useRef<{ key: ThreadKey; left: ReturnType<typeof reading.leaveFor> }>(undefined);
  const [destination, jump] = useState<Destination | undefined>(leftReading && view.place ? { ...view.place, offset: 0 } : view.place);
  const [returnPlace, setReturnPlace] = useState<Location>();
  const foldedPlace = useRef<Location | undefined>(undefined);
  const modePlace = useRef<Location | undefined>(undefined);
  const modePoint = useRef<HeldPoint>(undefined);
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
  const showDiscussions = (!!all || !!currentReview) && discussions;
  const list = showDiscussions && !chosenOnly ? all : undefined;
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
      threads: { open: openThreads, seen: threadReading.seen }, reasons: returnReasons, questions });
    if (review.ready) view.published = currentReview?.current;
  }, [view, mode, filter, hideViewed, viewed, closed, allClosed, round, review.ready, currentReview, openThreads, threadReading, returnReasons, questions]);

  // Its place is known once the page that brought it is drawn.
  const arrive = useRef(showThread);
  arrive.current = showThread;
  useLayoutEffect(() => {
    if (stepped === undefined) return;
    setStepped(undefined);
    arrive.current(stepped);
  }, [stepped]);

  const openInputs = useMemo(() => entries.filter((input): input is BranchLineInput => !!input.location && input.comparison === comparison &&
    input.snapshot === review.snapshot && sameRound(input.round, round)), [entries, comparison, review.snapshot, round]);
  const answers = useMemo(() => {
    const found = new Map<ThreadKey, BranchReplyInput>();
    for (const input of entries) if (!input.location && input.comparison === comparison && input.snapshot === review.snapshot &&
      (!input.edit || input.posting)) found.set(threadKey(input.round.reviewUid, input.threadId), input);
    return found;
  }, [entries, comparison, review.snapshot]);
  const placed = useMemo(() => {
    const byFile = new Map<string, InlineNote[]>();
    const threads = new Map<string, { key: ThreadKey; location: ReviewLocation }>();
    // Until the whole list is read another file may have the same path.
    if (listing.complete) for (const { key, path, side, first, end, snapshot } of places) {
      const file = snapshot === review.snapshot ? fileOnPath(listing.files, side, path) : undefined;
      if (!file) continue;
      const note = { key: threadRow(key), location: { file, side, first, end } };
      const list = byFile.get(file);
      threads.set(note.key, { key, location: note.location });
      if (list) list.push(note);
      else byFile.set(file, [note]);
    }
    return { byFile, threads };
  }, [places, listing.complete, listing.files, review.snapshot]);
  function discussed(file: string) {
    const threads = placed.byFile.get(file);
    return threads && { complete: talk.complete, total: threads.length, open: threads.filter(({ key }) => {
      const thread = placed.threads.get(key);
      return thread && !talk.closed(thread.key);
    }).length };
  }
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
      if (published === noDiscussions) for (const { revision: draft } of review.roots) {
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
  }, [anotherSnapshot, model, openInputs, round, review.drafts, review.roots, listing, published]);
  // A key pressed in a comment puts together only the files with private notes.
  const inlineNotes = useMemo(() => {
    const byFile = new Map<string, readonly InlineNote[]>(placed.byFile);
    for (const [file, own] of notes.byFile) {
      const threads = placed.byFile.get(file);
      byFile.set(file, threads ? [...threads, ...own] : own);
    }
    return byFile;
  }, [placed, notes]);

  const visible = useMemo(() => {
    const search = filter.trim().toLowerCase();
    return listing.files.filter(file => file.key === revealFile ||
      (file.path.toLowerCase().includes(search) && (!hideViewed || !viewed.has(file.key))));
  }, [filter, hideViewed, listing.files, revealFile, viewed]);

  // A note is a row only once the text of its file is here. Discussions read
  // for other files leave the rows as they are.
  const drawnNotes = useMemo(() => {
    const byFile = new Map<string, readonly InlineNote[]>();
    for (const file of listing.data.keys()) {
      const own = inlineNotes.get(file);
      if (own) byFile.set(file, own);
    }
    return byFile;
  }, [inlineNotes, listing.data]);
  const noteRows = rememberNotes(drawnNotes);
  const rowsView = useMemo(() => streamRows(visible, listing.data, key => allClosed !== closed.has(key),
    noteRows, measures.current, (file, value, notes) => prepare(file, value, mode, notes, context.get(file.key))),
  [visible, listing.data, allClosed, closed, noteRows, prepare, mode, context]);
  const { rows, fileAt, noteAt, gapAt, lineAt } = rowsView;
  const window = useRowWindow({ rows, keyOf: streamRowKey, scrollRef: scroll, estimate: estimateStreamRow });
  const rowWindow = useRef(window);
  rowWindow.current = window;
  const reading = useHeldReply({
    scroll, list: window, talk, published, model, open: openThreads, paused: !!destination, start: leftReading,
    rowOf: key => noteAt.get(threadRow(key)),
    threadAt: index => placed.threads.get(rows[index].key)?.key,
    layoutOf: key => threadLayouts.current.get(key),
    loading: () => loadingReplies.current?.key,
  });
  const quotedKey = list ? quoted.open : undefined;
  const quotedOpen = useMemo(() => new Set(quotedKey === undefined ? [] : [quotedKey]), [quotedKey]);
  const quote = useHeldReply({
    scroll: quotePanel, list: quotationList, talk, published, model, open: quotedOpen, paused: quotedKey === undefined,
    rowOf: () => undefined,
    threadAt: () => quotedKey,
    layoutOf: key => threadLayouts.current.get(key),
    loading: () => loadingReplies.current?.key,
  });
  /** A discussion is read under its line, or beside its quotation. */
  const holdOf = (key: ThreadKey) => key === quotedKey ? quote : reading;
  const latestReading = useRef(reading);
  latestReading.current = reading;
  const latestHold = useRef(holdOf);
  latestHold.current = holdOf;

  function readingPlace(inputPreferred = false): Location | undefined {
    const node = scroll.current;
    if (!node) return;
    if (inputPreferred) {
      const selected = node.ownerDocument.activeElement?.closest<HTMLElement>("[data-review-editor]");
      const key = selected?.dataset.reviewEditor;
      const location = key && (notes.editors.get(key) ?? placed.threads.get(key))?.location;
      if (location && selected) {
        const row = selected.closest(".kdg-stream-row") ?? selected;
        const offset = row.getBoundingClientRect().top - node.getBoundingClientRect().top;
        return { file: location.file, note: key, line: location, offset, focus: true };
      }
    }
    const position = window.rowAt(node.scrollTop + 1);
    const row = position && rows[position.index];
    if (!position || !row) return;
    return rowPlace(row, position.start - node.scrollTop);
  }

  function recordPlace() {
    const node = scroll.current;
    if (destination || !node) return;
    const point = reading.note();
    view.reading = typeof point?.at === "number" ? { ...point, page: published.replyPage?.(point.key, point.at) } : undefined;
    const place = readingPlace();
    if (place) view.place = place;
    // It stays the chosen one while the list stands at its end.
    if (node.scrollHeight - node.clientHeight - node.scrollTop > 1) landed.current = undefined;
    const file = landed.current ?? place?.file;
    if (active !== file) setActive(file);
  }

  // A thread grows or shrinks inside its row. Take its height at once: told
  // of it later, the list would move by all of it, as if it had changed above
  // the view.
  useLayoutEffect(() => {
    rowWindow.current.measureDrawn();
    const loading = loadingReplies.current;
    if (!loading) return;
    const { key, where, edge, focus } = loading;
    const replies = talk.replies(key);
    const last = replies && replies.first + replies.rows.length - 1;
    if (replies && last !== undefined && (where === "earlier" ? replies.first < edge : last > edge)) {
      loadingReplies.current = undefined;
      if (focus) latestHold.current(key).focusReply(key, where === "earlier" ? edge - 1 : edge + 1);
    } else if (!replies?.reading) loadingReplies.current = undefined;
    // Only a change of the threads themselves. A move of the rows around
    // them is the list's own to follow.
  }, [talk, openThreads, answers, review]);

  useLayoutEffect(() => {
    // An answer just opened comes into view by itself.
    if (focusAnswer) {
      reading.hold();
      quote.hold();
    }
    reading.keep();
    quote.keep();
    quote.note();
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
    const openFile = (key?: string) => {
      const index = key === undefined ? undefined : fileAt.get(key)?.first;
      const file = index === undefined ? undefined : rows[index].file;
      return file && allClosed === closed.has(file.key) ? file : undefined;
    };
    const going = openFile(destination?.file);
    if (going) next.set(going.key, going);
    // Without its lines a file has no discussion to come back to either.
    const heldFile = openFile(placed.threads.get(threadRow(reading.heldKey() ?? ""))?.location.file);
    if (heldFile) next.set(heldFile.key, heldFile);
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

  // After every layout, over the rows drawn alone.
  useLayoutEffect(() => {
    const node = scroll.current;
    if (!node) return;
    const bottom = node.scrollTop + node.clientHeight;
    const keys = new Set(answers.keys());
    if (list && quoted.open) keys.add(quoted.open);
    const drawn: { key: ThreadKey; away: number }[] = [];
    for (const item of window.items) {
      const key = placed.threads.get(rows[item.index].key)?.key;
      if (!key) continue;
      drawn.push({ key, away: Math.max(node.scrollTop - item.end, item.start - bottom, 0) });
      noticeThread(threadReading.seen, key, talk);
      if (!openThreads.has(key)) continue;
      keys.add(key);
      const replies = talk.replies(key);
      if (replies?.rows.length && !replies.more && item.end <= bottom && item.end > node.scrollTop) {
        keepRecent(shownReplies.current, key, replies.first + replies.rows.length - 1);
      }
    }
    const loading = loadingReplies.current;
    if (loading) loading.focus = !!node.ownerDocument.activeElement?.closest(`[data-thread-load="${loading.where}"]`);
    openKeys.current = [...keys];
    tellShown();
    // A row that took the focus before its text came passes it on.
    const focused = node.ownerDocument.activeElement;
    if (focused?.matches("[data-thread]:not([data-note-focus])") && node.contains(focused)) {
      focused.querySelector<HTMLElement>("[data-note-focus]")?.focus({ preventScroll: true });
    }
    published.drawThreads?.(drawn.sort((a, b) => a.away - b.away).map(({ key }) => key));
  });

  // To the discussion a person came for, once there is something to show it
  // in: its line, or the list with its quotation.
  useLayoutEffect(() => {
    if (!view.arrive || !talk.thread(view.arrive.key)) return;
    const { key, place, point, layout, filter } = view.arrive;
    const shown = !!review.snapshot && listing.complete;
    if (!shown && (review.loading || !(listing.failure || review.failure))) return;
    view.arrive = undefined;
    if (layout) keepRecent(threadLayouts.current, key, layout);
    if (place && placed.threads.has(threadRow(key))) {
      if (openThreads.has(key)) comeBack(reading, key, point);
      return go(place, false);
    }
    // What was read before is in the other comparison.
    if ((!filter && openThread(key, false)) || !all) return;
    if (filter?.review || filter?.openOnly) all.store.setFilter(filter);
    if (filter && point?.at !== "field") quoteReturn.current = key;
    openList(all, key);
    comeBack(quote, key, point);
  });

  /** To the same reply as it was left, by the page it is on. */
  function comeBack(at: typeof reading, key: ThreadKey, point?: HeldPoint) {
    if (point) at.hold({ ...point, waiting: true, focus: point.at === "field" });
    const number = typeof point?.at === "number" ? point.at : point?.page?.first;
    const held = talk.replies(key);
    const here = !!held?.rows.length && (number === undefined || (number >= held.first && number < held.first + held.rows.length));
    const item = talk.thread(key);
    if (item && lastReplyOf(item) > 0 && !here) published.openReplies(key, number, point?.page);
  }

  // The panel takes the focus to its heading as it opens. Then it goes back to
  // the step the person left from, unless they are writing by now.
  useLayoutEffect(() => {
    const panel = quotePanel.current;
    if (!quoteReturn.current || !panel || quoteReturn.current !== quotedKey) return;
    const writing = panel.contains(panel.ownerDocument.activeElement) && panel.ownerDocument.activeElement?.matches("textarea");
    const step = writing ? undefined : panel.querySelector<HTMLElement>(".kdg-thread-steps button:not(:disabled)");
    step?.focus({ preventScroll: true });
    if (writing || step || !review.loading) quoteReturn.current = undefined;
  });

  useEffect(() => {
    const shown = shownReplies.current;
    return () => shown.forEach((count, key) => readThread(threadReading.seen, key, count));
  }, [threadReading]);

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
      threadLayouts.current.clear();
      latestReading.current.resized(() => rowWindow.current.measureDrawn("reset"));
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
    const note = destination.note && noteAt.get(destination.note);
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
      // A reply being written in a thread keeps the focus it has.
      if (!row.contains(row.ownerDocument.activeElement)) (control ?? node).focus({ preventScroll: true });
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
    // Every file is gone through again only to bring back a hidden one.
    if (!fileAt.has(place.file)) setRevealFile(place.file);
    if (expand && allClosed !== closed.has(place.file)) {
      const next = new Set(closed);
      if (allClosed) next.add(place.file);
      else next.delete(place.file);
      setClosed(next);
    }
    jump(place);
  }

  /** Which replies must stay: a tall thread is scrolled through without the
   * list drawing anything. */
  function tellShown() {
    const shown = openKeys.current.map(key => ({ key, ...holdOf(key).shown(key) }));
    const wanted = JSON.stringify(shown);
    if (wanted === retained.current) return;
    retained.current = wanted;
    published.retainReplies(shown);
  }

  /** The person scrolls by hand: nothing may take the list elsewhere. */
  function leaveJump() {
    reading.hold();
    stepping.current = undefined;
    if (destination) jump(undefined);
  }

  function threadTop(key: ThreadKey) {
    const index = noteAt.get(threadRow(key));
    const row = index === undefined ? undefined : window.rowOf(index);
    return row && scroll.current ? row.start - scroll.current.scrollTop : undefined;
  }

  function toggleThread(key: ThreadKey, location: ReviewLocation) {
    const note = { file: location.file, line: location, note: threadRow(key) };
    const next = new Set(openThreads);
    if (next.delete(key)) {
      const top = threadTop(key);
      if (top !== undefined && top < 0) {
        // Folded from the middle: stand at its head, not at what came after.
        keepRecent(threadStops.current, key, replyStop(key, top));
        jump({ ...note, offset: 0 });
      }
      const shown = shownReplies.current.get(key);
      if (shown !== undefined) readThread(threadReading.seen, key, shown);
      shownReplies.current.delete(key);
    } else {
      unfoldThread(key);
      return;
    }
    setOpenThreads(next);
  }

  function loadReplies(key: ThreadKey, where: "open" | "earlier" | "later") {
    const held = holdOf(key);
    const replies = talk.replies(key);
    if (where === "open" || !replies?.rows.length) {
      const point = held.read(key);
      held.hold(point);
      return published.openReplies(key, typeof point?.at === "number" ? point.at : threadLayouts.current.get(key)?.first);
    }
    const edge = where === "earlier" ? replies.first : replies.first + replies.rows.length - 1;
    if (replies.full === where) {
      // No room beside these: the next one comes where the button for it is.
      const near = where === "earlier" ? edge - 1 : edge + 1;
      held.hold({ key, at: near, top: held.buttonTop(key, where), waiting: true, focus: true });
      return published.openReplies(key, near);
    }
    loadingReplies.current = { key, where, edge, focus: false };
    held.hold(held.read(key));
    published.moreReplies(key, where);
  }

  function goInThread(key: ThreadKey, location: ReviewLocation, where: "code" | "first" | "latest") {
    const node = scroll.current;
    const note = { file: location.file, line: location, note: threadRow(key) };
    if (!node) return;
    if (where === "code") return jump({ file: location.file, line: location, offset: Math.round(node.clientHeight / 2), focus: true });
    if (where === "first") return jump({ ...note, offset: 0 });
    reading.hold({ key, at: "end", top: 0, waiting: true, focus: true });
    if (talk.replies(key)?.more && published.latestReplies) return published.latestReplies(key);
    reading.keep();
  }

  /** The first reply in view of a thread that starts above the view. */
  function replyStop(key: ThreadKey, top: number): ReplyStop {
    const node = scroll.current;
    const index = noteAt.get(threadRow(key));
    const edge = node?.getBoundingClientRect().top ?? 0;
    for (const reply of node?.querySelectorAll<HTMLElement>(`[data-index="${index}"] [data-reply]`) ?? []) {
      const box = reply.getBoundingClientRect();
      if (box.bottom > edge) return { number: Number(reply.dataset.reply), top: box.top - edge };
    }
    return { top };
  }

  function unfoldThread(key: ThreadKey) {
    if (!openThreads.has(key)) setOpenThreads(withOpen(openThreads, key));
    const stop = threadStops.current.get(key);
    threadStops.current.delete(key);
    if (stop) reading.hold({ key, at: stop.number, top: stop.top, waiting: true });
    const held = talk.replies(key);
    const wanted = stop?.number;
    const here = !!held?.rows.length && (wanted === undefined || (wanted >= held.first && wanted < held.first + held.rows.length));
    // Its text may not be here yet to say that it has none.
    const item = talk.thread(key);
    if (!(item && lastReplyOf(item) === 0) && !here) published.openReplies(key, wanted);
  }

  /** Go to a discussion under its line. False when it has no line in this
   * comparison, and has to be read elsewhere. */
  function openThread(key: ThreadKey, comeBack = true) {
    const note = threadRow(key);
    const location = placed.threads.get(note)?.location;
    if (!location) return false;
    closeDrawer(false);
    setDiscussions(false);
    if (comeBack && !returnPlace) setReturnPlace(readingPlace());
    unfoldThread(key);
    reading.hold();
    go({ file: location.file, line: location, note, focus: true });
    return true;
  }

  /** A discussion under its line, or at its quotation when it has none. */
  function showThread(key: ThreadKey) {
    if (!all) return;
    if (openThread(key)) return setQuoted({ last: key });
    setQuoted({ open: key, last: key });
    if (!list) openList(all);
    const item = talk.thread(key);
    if (!(item && lastReplyOf(item) === 0) && !talk.replies(key)?.rows.length) published.openReplies(key);
  }

  /** To the discussion before or after the one shown last, in the order of the
   * list and under its filter. */
  async function stepThread(where: "newer" | "more") {
    if (!all || !listing.complete) return;
    const step = stepping.current = {};
    const key = await all.store.step(stood.current?.key === standing ? stood.current : undefined, where);
    // Whatever the person does meanwhile calls it off.
    if (key && stepping.current === step) setStepped(key);
  }

  function answerThread(key: ThreadKey) {
    const item = talk.thread(key);
    const input = item && model.answer(item.thread, item.review.current);
    if (!item || !input) return;
    unfoldThread(key);
    reading.hold();
    setFocusAnswer(input.id);
  }

  function answered(key: ThreadKey) {
    const item = talk.thread(key);
    // One's own reply is not news.
    if (item) readThread(threadReading.seen, key, lastReplyOf(item) + 1);
    setFocusAnswer(undefined);
    published.changed(key);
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
      const key = threadKey(input.round.reviewUid, input.threadId);
      if (answers.get(key) === input && openThread(key)) {
        setFocusAnswer(input.id);
        return;
      }
      closeDrawer(false);
      setFocusReply(input.id);
      setChosenOnly(true);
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
    setChosenOnly(true);
    void model.openThread(thread);
  }

  /** The list of discussions, at the quotation of `quote` when given. */
  function openList({ store }: NonNullable<typeof all>, quote?: ThreadKey) {
    if (quote) setQuoted({ open: quote });
    closeDrawer(false);
    setChosenOnly(false);
    setDiscussions(true);
    void store.refresh();
    void store.readReviews();
  }

  function closeDiscussions() {
    setDiscussions(false);
    discussionsButton.current?.focus();
  }

  function assignButton(reviewUid: string, origin: string, of?: DiscussedThread["review"]) {
    if (recorded) return null;
    const snapshot = review.snapshot;
    if (!snapshot || !review.ready) return;
    const toolbar = origin === "toolbar";
    const chosen = round?.reviewUid === reviewUid;
    const summary = currentReview?.current.reviewUid === reviewUid ? currentReview : of;
    const assigned = chosen ? undefined : of?.assignment?.assignmentUuid;
    const name = toolbar ? undefined : chosen ? implementerName : assigned && reviewRecipientLabel(people, assigned);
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

  /** Asking an agent about one discussion. Like a reply, not about a closed one. */
  function askButton(thread: ReviewThread, of?: ReviewSummary) {
    if (recorded || !of) return null;
    const { threadId } = thread.root.revision;
    // A question is not carried over to another round.
    const key = JSON.stringify([of.current.reviewUid, of.current.number, threadId]);
    return <BranchReviewNotify key={"ask/" + threadKey(of.current.reviewUid, threadId)} round={of.current} current={thread.status === "closed" ? undefined : of} threadId={threadId}
      kept={() => questions.get(key)} keep={text => { if (text) keepRecent(questions, key, text); else questions.delete(key); }}
      notifications={model.notifications} directory={recipientDirectory} knownPeople={people} />;
  }

  /** Where a discussion stands now, to come back to it. One read beside its
   * quotation has no line, and goes back to the list as it was. */
  function leftAt(key: ThreadKey, item: DiscussedThread): Arrival {
    if (list) return { key, item, filter: list.view.filter, ...(quotePoint.current?.key === key ? quotePoint.current.left : quote.leaveFor(key)) };
    const note = threadRow(key);
    const location = placed.threads.get(note)?.location;
    const top = threadTop(key);
    if (!location || top === undefined) return { key, item };
    const left = top < 0 && openThreads.has(key) ? reading.leaveFor(key, false) : undefined;
    // Its replies are read again first, so go to its head and then to the reply.
    return { key, item, ...left, place: { file: location.file, line: location, note, offset: left ? 0 : top, focus: true } };
  }

  /** The way to the round that decides, or why there is none. */
  function otherRound(key: ThreadKey, item: DiscussedThread, open = item.review.provenance && openRound?.(item.review.provenance, item.review.current)) {
    const { current, number, provenance, snapshot } = item.review;
    const round = `Round ${current.number} of review #${number}`;
    if (recorded && sameRound(current, recorded.current) && !review.snapshot) {
      const why = recorded.failure();
      return <span>{why === "missing" ? `${round} can’t be opened: its commits, or the record of what it compared, are gone. The lines are quoted as they were.`
        : why === "conflict" ? `Review #${number} has moved on since. Reload comparison to see its current round.`
        : why || listing.failure ? `${round} couldn’t be opened. Reload comparison to try again.` : `Opening round ${current.number}…`}</span>;
    }
    // This comparison may no longer open for a review, and the round still can.
    if (!review.snapshot && !open && !recorded?.failure()) return <span>Steps are shown once this comparison is open.</span>;
    if (open) return <>
      <span>{!review.snapshot ? "This comparison isn’t open for a review." : snapshot === review.snapshot ? `The branch or its base has moved since round ${current.number}.` : `${round} is on another version of the code.`}</span>
      <Button size="sm" disabled={review.loading || !!review.publication} onClick={() => open({ key, item }, leftAt(key, item))}>Open round {current.number} to decide</Button>
    </>;
    return <span>{provenance?.kind === "branch" && provenance.after
      ? `${round} is on ${provenance.after.slice(0, 8)}. The branch or its base has moved since, so that version can’t be opened to decide.`
      : `${round} is on another version of the code, and can’t be opened from here.`}</span>;
  }

  /** What may be done in a thread, here and beside its quotation. Its round's
   * own comparison decides that, not the one the thread was started on. */
  function threadSteps(key: ThreadKey, item: DiscussedThread) {
    const { thread, review: of, at } = item;
    const { threadId } = thread.root.revision;
    const chosen = sameRound(of.current, round);
    const known = chosen ? model.thread(threadId) : undefined;
    // The focus stays here while a button gives way to what it brought.
    const stay = (button: HTMLElement | null) => button?.closest<HTMLElement>(".kdg-thread-steps")?.focus({ preventScroll: true });
    // The open comparison is that round's, but the checkout has left it.
    const moved = !recorded && of.snapshot === review.snapshot && of.provenance ? openRound?.(of.provenance, of.current) : undefined;
    const elsewhere = of.snapshot !== review.snapshot || (recorded && !sameRound(of.current, recorded.current));
    return <div className="kdg-review-row kdg-thread-steps" tabIndex={-1} role="group" aria-label="Steps in this discussion">
      {elsewhere || moved ? otherRound(key, item, moved)
        : known && known.version >= thread.version ? <ReviewThreadActions key={key}
          thread={recorded ? { ...known, canMarkReady: false, canResolve: false } : known} locked={!model.canDecide()}
          kept={returnReasons.get(key)} keep={reason => keepRecent(returnReasons, key, reason)}
          submit={action => {
            stay(document.activeElement instanceof HTMLElement ? document.activeElement : null);
            void model.submit(known, action)?.then(() => {
              if (!model.thread(threadId)?.canDecide) returnReasons.delete(key);
              published.changed(key, model.thread(threadId));
            });
          }} />
        : chosen && !known && at === undefined && !review.loading ? <span>The steps of this discussion could not be read.</span>
        : <Button size="sm" disabled={!review.ready || review.loading || !!review.publication} onClick={event => {
          stay(event.currentTarget);
          void model.showSteps(of.current, threadId, at);
        }}>{chosen ? "Show steps" : `Choose review #${of.number} to decide`}</Button>}
    </div>;
  }

  /** A thread with no line here is answered beside its quotation. The answer
   * goes to its review's round, so that round must be of this comparison. */
  function quotedAnswer({ key, thread, review: of }: ReadThread) {
    const input = answers.get(key);
    if (input) return <ThreadAnswer key={input.id} input={input} review={of} model={model} copy={copy}
      focusInput={!destination && focusAnswer === input.id} focused={() => setFocusAnswer(undefined)} posted={() => answered(key)} />;
    return !recorded && of.snapshot === review.snapshot && thread.status !== "closed" &&
      <Button size="sm" disabled={!model.canReply()} onClick={() => answerThread(key)}>Reply</Button>;
  }

  function noteContent(row: Extract<StreamRow, { kind: "note" }>, height: number) {
    const { note: { key, location } } = row;
    const placedThread = placed.threads.get(key);
    const item = placedThread && talk.thread(placedThread.key);
    // The place outlives the text. It keeps its height until the text is here,
    // and the focus that came to it.
    if (placedThread && !item) return <div data-thread={placedThread.key} tabIndex={-1} data-note-focus>
      <div className="kdg-stream-placeholder" style={{ height }}>{talk.unread(placedThread.key)
        ? <>Couldn’t read this discussion. <Button size="sm" onClick={() => published.retryThreads?.()}>Retry</Button></>
        : "Reading discussion…"}</div>
    </div>;
    if (placedThread && item) {
      const { key: thread } = placedThread;
      const { revision } = item.thread.root;
      const input = answers.get(thread);
      return <div data-thread={thread} data-review-editor={input && key} tabIndex={-1}>
        <BranchReviewThread item={item} replies={talk.replies(thread)} open={openThreads.has(thread)}
          seen={threadReading.seen.get(thread) ?? lastReplyOf(item)} input={input}
          focusInput={!destination && !!input && focusAnswer === input.id} focused={() => setFocusAnswer(undefined)} canReadEnd={!!published.latestReplies}
          layout={threadLayouts.current.get(thread)} room={reading.settling(thread)} keepLayout={layout => keepRecent(threadLayouts.current, thread, layout)}
          model={model} seats={review.seats} panes={panes} copy={copy} remove={remove}
          toggle={() => toggleThread(thread, location)} load={where => loadReplies(thread, where)}
          go={where => goInThread(thread, location, where)} reply={() => answerThread(thread)} posted={() => answered(thread)}
          steps={threadSteps(thread, item)}>
          {assignButton(revision.message.reviewUid, "inline/" + thread, item.review)}
          {askButton(item.thread, item.review)}
        </BranchReviewThread>
      </div>;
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
  if (listing.failure) {
    const fallback = previousComparison ? "Couldn’t read the previous comparison." : "Couldn’t read this comparison.";
    const text = listing.failure === "stale" ? "This comparison is out of date." : rangeProblem(listing.failure) ?? fallback;
    problems.push({ key: "listing", text, action: <Button size="sm" onClick={restart}>Reload comparison</Button> });
  }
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

  return <section className="kdg-branch-review kdg-review" aria-label="Branch review" onWheelCapture={() => {
    quote.hold();
    quoteReturn.current = undefined;
  }} onKeyDownCapture={() => {
    reading.hold();
    quote.hold();
    quotePoint.current = undefined;
    quoteReturn.current = undefined;
    stepping.current = undefined;
    view.arrive = undefined;
  }} onPointerDownCapture={event => {
    reading.hold();
    quote.hold();
    quotePoint.current = quotedKey === undefined ? undefined : { key: quotedKey,
      left: quote.leaveFor(quotedKey, !!event.currentTarget.ownerDocument.activeElement?.closest("[data-answer]")) };
    quoteReturn.current = undefined;
    stepping.current = undefined;
    view.arrive = undefined;
    const target = event.target;
    const Element = event.currentTarget.ownerDocument.defaultView?.Element;
    if (!Element || !(target instanceof Element)) return;
    if (target.closest("[data-review-mode-switch]")) {
      modePlace.current = readingPlace(true);
      modePoint.current = reading.read();
    }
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
            const point = modePoint.current ?? reading.read();
            modePoint.current = undefined;
            reading.hold(point && { ...point, waiting: true });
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
      }}>Back to reading</Button>}
      {(all || (currentReview && review.snapshot)) && <Button size="sm" ref={discussionsButton} expanded={showDiscussions}
        disabled={!all && !showDiscussions && review.loading}
        onClick={() => showDiscussions ? closeDiscussions() : all ? openList(all) : openDiscussion()}>
        {showDiscussions ? "Back to changes" : all?.view.open === undefined ? "Discussions" : `Discussions · ${all.view.open}`}
      </Button>}
      {all && (!!all.view.items.length || standing !== undefined) && <span className="kdg-discussion-steps" role="group" aria-label="Go through discussions">
        <Button size="sm" label="Previous discussion" title="Previous discussion (⌥↑)"
          disabled={all.view.loading || !listing.complete || !standing || position?.first}
          onClick={() => void stepThread("newer")}><ChevronUpIcon /></Button>
        {position?.number !== undefined && <span>{position.number}{position.total !== undefined && ` / ${position.total}`}</span>}
        <Button size="sm" label="Next discussion" title="Next discussion (⌥↓)"
          disabled={all.view.loading || !listing.complete || position?.last}
          onClick={() => void stepThread("more")}><ChevronDownIcon /></Button>
      </span>}
      {currentReview && assignButton(currentReview.current.reviewUid, "toolbar")}
      {!recorded && <BranchReviewNotify key={round && JSON.stringify([round.reviewUid, round.number])} round={round}
        current={currentReview && sameRound(currentReview.current, round) ? currentReview : undefined}
        notifications={model.notifications} directory={recipientDirectory} knownPeople={people} />}
      <Button size="sm" className="kdg-stream-files-toggle" ref={filesButton} expanded={drawer}
        onClick={() => {
          if (drawer) closeDrawer(true);
          else {
            drawerPlace.current ??= readingPlace(true);
            setDrawer(true);
          }
        }}>{drawer ? "Hide files" : recorded ? "Files" : "Files & drafts"}</Button>
      </>} />
    {assignmentOpen && <BranchReviewImplementer key={assignmentOpen.origin} id={assignId}
      model={assignment} reviewUid={assignmentOpen.reviewUid} summary={assignmentOpen.summary} snapshot={assignmentOpen.snapshot}
      anchor={assignmentOpen.anchor} panes={panes} teams={teams} close={() => setAssigning(undefined)} />}
    {recorded && <div className="kdg-stream-status"><span role="status">
      Round {recorded.current.number} as it was published, whatever the branch is at now. Its discussions can be read and decided here.</span></div>}
    {!recorded && (anotherSnapshot || continueReview || otherInputs > 0) &&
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
    <div className="kdg-stream-layout" onKeyDown={event => {
      if (!event.altKey || event.ctrlKey || event.metaKey || event.shiftKey || event.defaultPrevented || event.nativeEvent.isComposing) return;
      if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
      // In a field these keys move the caret.
      const Element = event.currentTarget.ownerDocument.defaultView?.Element;
      if (!Element || !(event.target instanceof Element) || event.target.closest("input, textarea, select, [contenteditable], .kdg-stream-sidebar")) return;
      event.preventDefault();
      void stepThread(event.key === "ArrowDown" ? "more" : "newer");
    }}>
      <div className="kdg-stream-scroll" ref={scroll} role="region" aria-label="Branch changes" tabIndex={0}
        inert={showDiscussions}
        onScrollCapture={reading.scrolled} onScroll={() => { recordPlace(); tellShown(); }} onWheel={leaveJump}
        onTouchStart={leaveJump}
        onKeyDown={event => { if (scrollKeys.has(event.key)) leaveJump(); }}>
        {!rows.length && <p className="kdg-stream-empty" role="status">{listing.failure ? "Comparison unavailable."
          : !listing.complete ? "Reading branch changes…" : listing.files.length ? "No matching files." : "No file changes."}</p>}
        {/* The mounted slice is contiguous. Position its start, then let each
            row's actual height place the next one while measurements settle. */}
        <div className="kdg-stream-content" style={{ height: window.totalSize, paddingTop: window.items[0]?.start }}>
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
                content = noteContent(row, item.end - item.start);
              } else if (row.kind === "gap") {
                content = <ContextControls row={row} change={action => showContext(row, item.index, action)} />;
              } else {
                const destination = choosing?.destination?.location;
                const changeGutter: ChangeGutter | undefined = recorded ? undefined : {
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
              return <div className="kdg-stream-row" ref={window.measure} key={item.key} data-index={item.index}>{content}</div>;
            })} />;
          })}
        </div>
      </div>
      {list ? <DiscussionList {...list} snapshot={review.snapshot} seats={review.seats} panes={panes} copy={copy} remove={remove}
        actions={item => <>{threadSteps(item.key, item)}{assignButton(item.review.current.reviewUid, "list/" + item.key, item.review)}{askButton(item.thread, item.review)}</>}
        quotation={{ panel: quotePanel, onScroll: () => { quote.scrolled(); quote.note(); tellShown(); }, load: loadReplies, room: quotedKey !== undefined && quote.settling(quotedKey),
          layout: quoted.open === undefined ? undefined : threadLayouts.current.get(quoted.open),
          keepLayout: (key, layout) => keepRecent(threadLayouts.current, key, layout) }}
        answer={quotedAnswer} picked={quoted.open} last={quoted.last} pick={key => setQuoted({ open: key, last: key ?? quoted.open })}
        openThread={key => {
          if (!openThread(key)) return false;
          setQuoted({ last: key });
          return true;
        }} /> : showDiscussions && <BranchReviewDiscussions model={model} inputs={entries} focusInput={focusReply} panes={panes} copy={copy} remove={remove}
        assign={assignButton} ask={thread => askButton(thread, currentReview)} />}
      <aside className="kdg-stream-sidebar" data-drawer={drawer || undefined} aria-label="Review navigation">
        <BranchReviewSidebar discussed={discussed} files={visible} listing={listing} viewed={viewed} active={active} filter={filter}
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
