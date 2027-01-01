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
const snapshot = text("snapshot", "Exact snapshot returned with the diff.");
const key = text("key", "Unique operation key. Reuse the same key and arguments after a lost response.");
const review = text("review", "Review UID.");
const round = number("round", "Current review round number.");
const thread = text("thread", "Thread ID.");
const body = text("body", "Comment text.");
const version = number("version", "Expected current version.");
const change = [file, snapshot];
const current = [...change, review, round];
const epoch = "Current assignment.epoch from the published review.";

// Said by every tool that answers in parts. A long line can be divided too.
const parts = " Pass next to keepdeck_git_more until it is null. cut: the last line goes on in the next part, at byte offset.";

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
  tool("diff", "Read the changed blocks of one local diff, with up to three lines around, and get a file key and snapshot."
    + " A block gives its lines on both sides as [first, end), zero based, and patch text."
    + " diff is blocks, coarse (lines not matched, one block spans them all), same (equal text) or notText (see kind of each side)." + parts,
    text("version", "Version from keepdeck_git_changes."), number("index", "Change index."),
    text("view", "working or staged.")),
  tool("lines", "Read more lines on one side of an open diff, without patch signs." + parts, file,
    text("side", "before or after."), number("first", "First line, zero based."), number("end", "Exclusive end line.")),
  tool("more", "Read the next part of a list, diff or lines, as the code was when the first part was read."
    + " After conflict the code has changed and that text is gone: start from keepdeck_git_changes."
    + " After denied the key has expired: open the diff again.", text("cursor", "next from the previous part.")),
  tool("drafts", "List your private drafts across the selected snapshot, newest first. For the next page send before and snapshot from this result.", file,
    number("before", "Cursor from the previous page. Stop when null.", false),
    text("snapshot", "Required with before.", false)),
  tool("reviews", "List published reviews in this checkout.", file, number("before", "Earlier than this review number.", false)),
  tool("review", "Read threads, replies, decisions or rounds of a review.", ...change, review,
    text("page", "threads, replies, decisions or rounds."), text("thread", "Required for replies or decisions.", false),
    number("after", "Page cursor, initially zero.", false)),
  tool("create", "Draft an anchored comment. Omit review and round to start a new review.", ...change,
    text("side", "before or after."), number("first", "First line, zero based."), number("end", "Exclusive end line."),
    body, key, text("review", "Existing review UID.", false), number("round", "Current round.", false)),
  tool("edit", "Edit your unpublished draft.", ...change, review, text("message", "Message ID."), version, body, key),
  tool("reply", "Draft a reply to a published thread.", ...current, thread, body, key),
  tool("publish", "Publish exact revisions of your drafts together.", ...current,
    text("selected", 'JSON array of {"messageId":"…","version":1}.'),
    text("recipients", 'Optional JSON array of {"kind":"user"} or {"kind":"agent","assignmentUuid":"…"}.', false), key),
  tool("present", "Present this snapshot as a new round if assigned to implement this review.", ...current, text("assignmentEpoch", epoch), key),
  tool("transition", "Change a thread status within your permissions.", ...current, thread, version,
    text("action", "ready, accept, return or reopen."), text("explanation", "Required for return.", false),
    text("assignmentEpoch", "Required only for ready. " + epoch, false), key),
  tool("deliveries", "Check delivery of your publication.", ...change, text("publication", "Publication ID.")),
  tool("open", "Read a published batch linked in your review mail in this checkout.", review, text("publication", "Publication ID.")),
];
