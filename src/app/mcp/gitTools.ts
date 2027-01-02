import type { CommandArgSpec } from "@keepdeck/plugin-api";
import type { BuiltinTool } from "./builtinToolCatalog";

// A scalar argument can name a selection, never an author, checkout or grant.
function text(name: string, description: string, required = true): CommandArgSpec {
  return { name, description, required, type: "string" };
}
function number(name: string, description: string, required = true): CommandArgSpec {
  return { name, description, required, type: "number" };
}

const file = text("file", "Opaque file key from keepdeck_git_diff for this session.");
const subject = text("file", "File key from keepdeck_git_diff, or a comparison key when no line is needed.");
const snapshot = text("snapshot", "Exact snapshot returned with the diff.");
const key = text("key", "Unique operation key. Reuse the same key and arguments after a lost response.");
const review = text("review", "Review UID.");
const round = number("round", "Current review round number.");
const thread = text("thread", "Thread ID.");
const body = text("body", "Comment text.");
const version = number("version", "Expected current version.");
const change = [subject, snapshot];
const opened = [
  text("file", "Optional key of the open code, to also check that it is what this round shows.", false),
  text("snapshot", "Required with file.", false),
];
const current = [...change, review, round];
const epoch = "Use assignmentEpoch from the latest keepdeck_git_open, keepdeck_git_thread or keepdeck_git_updates response for this review.";

// Said by every tool that answers in parts. A long line can be divided too.
const parts = " Pass next to keepdeck_git_more until it is null. cut: the last line goes on in the next part, at byte offset.";

// Said by every tool that reads a discussion by its IDs.
const talk = " Pass next to keepdeck_git_more until it is null. path, side, lines [first, end), zero based, and quote are from the code of placeRound, not of round."
  + " outdated: that is an earlier round than the current one, so the code there may differ now. version is for keepdeck_git_transition."
  + " cut: the last text goes on in the next part, where offset is its byte."
  + " If assignmentEpoch is present, you are assigned and can use it with keepdeck_git_present."
  + " If absent, ask the user to assign you from the published review. Notices and replies do not grant this permission.";

function tool(name: string, title: string, ...args: CommandArgSpec[]): BuiltinTool {
  return {
    id: "keepdeck.git." + name, owner: "keepdeck.git", title, args,
    visible: caller => !!caller.assignmentUuid,
    authorize: caller => !!caller.assignmentUuid,
    run: () => nativeGit,
  };
}

// A host-only marker. The pump sends a decision over the private admission
// channel. It never projects this value or runs a plugin command.
export const nativeGit = Symbol("native Git review");
export const gitTools = [
  tool("changes", "List local changes in the assigned team checkout. Pass next to keepdeck_git_more until it is null. pathCut: path is only the start of a name of that many bytes. Open it by index."),
  tool("compare", "Open two exact commits and list their changed files. Local edits and later commits never change them."
    + " Pass base to compare this branch from where it left that base, review and round for what that round compared,"
    + " or comparison to list an open one again. comparison null: reason says why the code cannot be opened."
    + " Quotes stay readable with keepdeck_git_review and any open key. Pass next to keepdeck_git_more until it is null.",
    text("base", "Full name, such as refs/remotes/origin/main or refs/remotes/origin/HEAD, or a full commit ID.", false),
    text("review", "Published review UID.", false), number("round", "Required with review.", false),
    text("comparison", "Comparison key from this session.", false)),
  tool("diff", "Read the changed blocks of one file, with up to three lines around, and get a file key and snapshot."
    + " A block gives its lines on both sides as [first, end), zero based, and patch text."
    + " diff is blocks, coarse (lines not matched, one block spans them all), same (equal text) or notText (see kind of each side)." + parts,
    number("index", "Index of the file in its list."),
    text("comparison", "Comparison key, for a file from keepdeck_git_compare.", false),
    text("version", "Version, for a file from keepdeck_git_changes.", false),
    text("view", "working or staged. Required with version.", false)),
  tool("lines", "Read more lines on one side of an open diff, without patch signs." + parts, file,
    text("side", "before or after."), number("first", "First line, zero based."), number("end", "Exclusive end line.")),
  tool("more", "Read the next part of a list, diff or lines, as the code was when the first part was read."
    + " After conflict the local code has changed and that text is gone: start from keepdeck_git_changes."
    + " After denied the key has expired: open the diff or comparison again.", text("cursor", "next from the previous part.")),
  tool("drafts", "List your private drafts, newest first. Pass file for those on that snapshot, and for the next page before and snapshot from this result."
    + " Pass review alone for those left from its earlier rounds, without opening any code, and next to keepdeck_git_more until it is null.",
    text("file", "File key from keepdeck_git_diff, or a comparison key.", false),
    number("before", "With file: cursor from the previous page. Stop when null.", false),
    text("snapshot", "With file: required with before.", false), text("review", "Published review UID, without file.", false)),
  tool("discard", "Delete your own unpublished draft for good. conflict: it has another version, is published or is being edited.",
    review, text("message", "Message ID."), version),
  tool("reviews", "List published reviews in this checkout.", subject, number("before", "Earlier than this review number.", false)),
  tool("review", "Read threads, replies, decisions or rounds of a review.", ...change, review,
    text("page", "threads, replies, decisions or rounds."), text("thread", "Required for replies or decisions.", false),
    number("after", "Page cursor, initially zero.", false)),
  tool("create", "Draft an anchored comment. Omit review and round to start a new review.", file, snapshot,
    text("side", "before or after."), number("first", "First line, zero based."), number("end", "Exclusive end line."),
    body, key, text("review", "Existing review UID.", false), number("round", "Current round.", false)),
  tool("edit", "Edit your unpublished draft.", ...change, review, text("message", "Message ID."), version, body, key),
  tool("reply", "Draft a reply to a published thread by its ID. No code has to be open. Returns messageId and version to publish."
    + " conflict: the review has a newer round, see keepdeck_git_updates.",
    review, round, thread, body, key, ...opened),
  tool("publish", "Publish exact drafts. Comments on lines require file and snapshot. The receipt includes separate notice statuses."
    + " After a lost answer use keepdeck_git_deliveries with review and key.",
    review, round,
    text("selected", 'JSON array of {"messageId":"…","version":1}.'),
    text("recipients", 'JSON array of {"kind":"user"} or {"kind":"agent","role":"impl-1"}. denied if the role has zero or multiple eligible holders. If the selected agent stops and keeps its assignment, the notice can have status stopped.', false),
    text("key", "Unique publication key."), ...opened),
  tool("present", "Present this snapshot as a new round if assigned to implement this review."
    + " After a commit, open keepdeck_git_compare with the base of the previous round and present that."
    + " conflict: the round or the branch has moved on, or the user has to confirm a changed base or history.", ...current, text("assignmentEpoch", epoch), key),
  tool("transition", "Change a thread status within your permissions. ready is for the implementer, the rest for the author of the first comment."
    + " accept and return judge a fix marked ready. resolve closes an open thread without judging any fix. reopen opens a closed one."
    + " resolve and reopen need no open code. conflict: the thread or the round has changed, read the thread again.",
    review, round, thread, version,
    text("action", "ready, accept, return, resolve or reopen."), text("explanation", "Required for return.", false),
    text("assignmentEpoch", "Required only for ready. " + epoch, false), key,
    text("file", "Required for ready, accept and return: key of the open code.", false), text("snapshot", "Required with file.", false)),
  tool("deliveries", "Check notices with review and publication, or recover a lost receipt with review and key."
    + " Last recorded status: pending is queued, stopped is an inactive agent, refused is a failed attempt, and delivered is acknowledged receipt."
    + " The legacy form takes file, snapshot and publication.",
    text("review", "Review UID for a lookup without open code.", false),
    text("publication", "Publication ID.", false),
    text("key", "Original publication key. Use with review alone.", false),
    text("after", "notices.next from the previous page. Use with review and publication.", false),
    text("file", "File or comparison key for the legacy form.", false),
    text("snapshot", "Required with file.", false)),
  tool("open", "Read the comments linked in your review mail, each with its thread ID, place, status and quote. That is enough to answer with keepdeck_git_reply. For a review link, linkedRound identifies the round it opens. linkedThread: you are asked about that discussion alone, so answer there. There is no since then."
    + talk + " since is null until the last part: read on with keepdeck_git_more, then keep since for keepdeck_git_updates. If you already had one for this review, keep the older.",
    review, text("publication", "Publication ID.")),
  tool("thread", "Read one published thread: its first comment with the quote, then replies and decisions." + talk, review, thread),
  tool("updates", "Read what others have added to a review since you last read it: comments, replies and decisions. Yours are left out."
    + " newRound: round is newer than the one you knew, and threads that were ready are open again." + talk,
    review, text("since", "since from the last part, where next is null, of keepdeck_git_open or of the previous updates.")),
];
