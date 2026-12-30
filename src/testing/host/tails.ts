// What the page asked the app's native tailer for, read off the tape: the
// files it followed for a pane, the ones it let go of, narrowed and linked.
import { callsOf, pageLogged, settledCalls, type Host } from "./host";
import type { Deck } from "./deck";
import { STUB_AGENT } from "./stubPlugin";

/** A field of a value read off the tape. */
export const field = (value: unknown, key: string): unknown => (typeof value === "object" && value !== null ? Reflect.get(value, key) : undefined);

/** The calls of `cmd` the page made for the pane, from `mark` on. */
const forPane = (host: Host, cmd: string, paneId: string, mark: number) => callsOf(host, cmd, mark).filter((args) => field(args, "paneId") === paneId);

/** The tails the page asked the app to follow for the pane, each as asked. */
export const tailsOf = (host: Host, paneId: string, mark = 0): unknown[] => forPane(host, "usage_watch_session_file", paneId, mark).map((args) => field(args, "tail"));

/** The lanes each of a tail's watches feeds, in their order. */
export const lanesOf = (tail: unknown): unknown[] => {
  const watches = field(tail, "watches");
  return Array.isArray(watches) ? watches.map((watch) => field(watch, "lane")) : [];
};

/** How many times the page let go of the pane's file, from `mark` on. */
export const unwatches = (host: Host, paneId: string, mark = 0): number => forPane(host, "usage_unwatch_session_file", paneId, mark).length;

/** The narrowings the page asked of the pane's tail, from `mark` on: the
 * watches each kept. */
export const narrowings = (host: Host, paneId: string, mark = 0): unknown[] => forPane(host, "usage_retarget_session_file", paneId, mark).map((args) => field(args, "watches"));

/** The stores the page linked into the pane's tail, from `mark` on. */
export const linked = (host: Host, paneId: string, mark = 0): unknown[] => forPane(host, "usage_link_session_file", paneId, mark).map((args) => field(args, "path"));

/** Whether the app has followed the pane's file, the one at `path` where it
 * is named, from `mark` on. A rejected watch leaves no tail. */
export const followed = (host: Pick<Host, "tape">, paneId: string, mark = 0, path?: string): boolean =>
  settledCalls(host, "usage_watch_session_file", mark).some(reply => "ok" in reply &&
    field(reply.args, "paneId") === paneId && (path === undefined || field(field(reply.args, "tail"), "path") === path));

/** How many searches for the pane's file, from `mark` on, the page has been
 * answered with none — said in its log as it ends each, following nothing
 * for it. */
export const foundNothing = (host: Host, paneId: string, mark = 0): number => pageLogged(host, `${paneId}: ${STUB_AGENT} has no store for `, mark).length;

/** Whether every search of the stub's store so far was for the pane's file
 * and is over, none having found it, and nothing the deck still owes moves
 * it: the machine has decided on it as it stands, and its journal is
 * written — a binding's line, once on disk, leaves the deck, and a deck that
 * moves is searched for again. So is one that stands, on the page's slow
 * timer. */
export const searchedInVain = (host: Host, d: Deck, paneId: string): boolean =>
  d.stub.lookups > 0 && d.decided() && d.runtime.deckStore.getSnapshot().journal.tail.length === 0 && foundNothing(host, paneId) === d.stub.lookups;
