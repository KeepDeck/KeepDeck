import type { SharedClientPlan } from "./agents.ts";
import type { JsonValue } from "../json.ts";
import type { WatchHandle } from "./disposable.ts";
import type { PluginDownloads } from "./downloads.ts";
import type { GitOperations } from "./gitOperations.ts";
import type { PluginSessionStore } from "./sessionRead.ts";
import type { WorkspaceRef } from "./snapshots.ts";
import type { PluginSpeech } from "./speech.ts";

/**
 * Platform services. Every call is checked against the manifest's
 * capabilities before it runs (the CapabilityGate): `sessions.spawn` and
 * `sessions.spawnTerminal` need an `exec` capability covering the command,
 * `ports.allocate` needs `ports`.
 */
export interface PluginServices {
  readonly sessions: PluginSessions;
  /** Run a declared command WITHOUT a terminal, bounded: for its effect, at
   * most once per key at a time, or for what it prints. Gated by the same `exec` capability as
   * `sessions.spawn` and by the same rule (`execCovers`), because it is the
   * same permission asked for a quieter shape: a plugin that may run a
   * command in a pane may run it without one. */
  readonly exec: PluginExec;
  /** Call a method of a JSON-RPC server the plugin declared in `exec.servers`.
   * The host keeps the child, performs its handshake, and carries only the
   * declared methods; the gate checks the server and the method against the
   * manifest on every call. */
  readonly rpc: PluginRpc;
  readonly ports: PluginPorts;
  readonly opener: PluginOpener;
  readonly fs: PluginFs;
  /** Session-store surgery writes, gated by `fsWrite` (see the capability). */
  readonly fsWrite: PluginFsWrite;
  /** Read-only SQL over the plugin's own declared store dbs (capability:
   * `sqliteReadonly`) — for stores that are databases, not files. */
  readonly sqlite: PluginSqlite;
  /** Walk an agent's session store a record at a time, instead of reading it
   * whole. Built over this plugin's own `fs`, so it reaches nothing the
   * plugin could not already read — what it adds is that the store need not
   * be resident to be read. */
  readonly sessionStore: PluginSessionStore;
  readonly git: PluginGit;
  /** Private to the activated built-in Git plugin. */
  readonly gitOperations?: GitOperations;
  /** Generic host-managed network transfers into private plugin storage. */
  readonly downloads: PluginDownloads;
  /** One bounded GET to a `net` domain, optionally signed with a token the
   * host reads from a declared credential source. */
  readonly http: PluginHttp;
  /** The declared environment variables' values (capability: `env`). */
  readonly env: PluginEnv;
  /** Microphone capture + local speech-to-text (capability: `mic`). */
  readonly speech: PluginSpeech;
  /** OS clipboard text, gated by `clipboardWrite` / `clipboardRead`. The host
   * routes both directions through its single native clipboard path — the same
   * one panes and the copy chord use — so a plugin never touches WebKit's
   * sandboxed bridge. Read is the SENSITIVE direction (see `clipboardRead`). */
  readonly clipboard: PluginClipboard;
}

/** Text access to the OS clipboard. Each method is gated INDEPENDENTLY:
 * `writeText` needs `clipboardWrite`, `readText` needs `clipboardRead` — a
 * plugin declares exactly the direction it uses, never both by default. */
export interface PluginClipboard {
  /** Put text on the OS clipboard (a copy). Requires `clipboardWrite`. */
  writeText(text: string): Promise<void>;
  /** Read the OS clipboard's text (a paste). Rejects when the clipboard holds
   * no text; the caller treats the rejection as "nothing to paste". Requires
   * the sensitive `clipboardRead` capability. */
  readText(): Promise<string>;
}

/**
 * Work a plugin hands to the host to perform: a command it already declared,
 * run headlessly and bounded, with no terminal and no session.
 *
 * The plugin decides EVERYTHING about whether the work is needed — the host
 * knows nothing about the CLI it is running. What the host guarantees is the
 * mechanism: the command is resolved on the same augmented PATH a pane would
 * use, the run is killed if it hangs, and concurrent asks for one `key`
 * collapse into a single run whose result they all receive.
 *
 * The host refuses two things whatever the capability allows, because no
 * honest caller needs them: a `command` that is a path rather than a name,
 * and environment names that make a loader run other code inside the program
 * (`DYLD_*`, `LD_*`, `PATH`).
 */
export interface PluginExec {
  /**
   * Run `command` once per `key` at a time.
   *
   * A call that arrives while another run holds the same key waits for it
   * and receives that run's result with `ran: false` — so two panes asking
   * at the same moment produce one child, not two. A call that arrives after
   * a run finished starts a fresh one: by then the caller has re-judged
   * whether the work is needed, and the host does not second-guess it.
   */
  runOnce(request: PluginExecRequest): Promise<PluginExecOutcome>;
  /**
   * API 105. Run a declared command to its end and read its stdout. Every
   * call is a run of its own.
   *
   * Rejects when the command cannot start, does not end within 40 seconds, or
   * prints more than 1 MiB: a part of an answer is none. A run that ends with
   * an error is `ok: false` with its stdout. What it says on stderr is
   * dropped.
   *
   * An external plugin's hook, `models.list` among them, is given up on after
   * 10 seconds: a run it waits for has less time than that.
   */
  read(request: PluginExecReadRequest): Promise<PluginExecReadOutcome>;
}

export interface PluginExecRequest {
  /** What concurrent callers collapse on — typically the resource the run
   * acts upon, never a pane or a session, both of which come and go while
   * the resource stays. */
  key: string;
  /** Program NAME, covered by a declared `exec` capability. */
  command: string;
  args?: string[];
  /** Extra environment for the child, on top of the host's own. */
  env?: [string, string][];
}

export interface PluginExecOutcome {
  /** Whether THIS call performed the run, or joined one already in flight. */
  ran: boolean;
  /** Whether the run — this one or the joined one — exited 0. */
  ok: boolean;
  /** The tail of what a failing run said; empty when it succeeded. */
  said: string;
}

/** API 105. */
export interface PluginExecReadRequest {
  /** Program NAME, covered by a declared `exec` capability. */
  command: string;
  args?: string[];
  /** Extra environment for the child, on top of the host's own. */
  env?: [string, string][];
  cwd?: string;
  /** Its whole stdin; the end of input follows. Absent: no input. */
  input?: string;
}

/** API 105. */
export interface PluginExecReadOutcome {
  /** Whether the run exited 0. */
  ok: boolean;
  /** All it printed there. It may hold keys: never log it whole. */
  stdout: string;
}

/**
 * A host-kept JSON-RPC child (see `RpcServerDeclaration`). One child per
 * declared server, started on first use and reaped when idle or when the
 * plugin goes away; a call that finds it cold waits for the start and the
 * handshake. A server that sends the client a request is refused — the host
 * answers none. Results come back opaque: the plugin parses its own.
 */
export interface PluginRpc {
  request(call: RpcCall): Promise<RpcAnswer>;
}

export interface RpcCall {
  /** Built-in only. Use this plugin's managed service for the declared
   * method, including when a background read is its first consumer. */
  shared?: Omit<SharedClientPlan["service"], "clientFlag" | "clientArgIndex" | "handoff">;
  /** A declared server's `id`. */
  server: string;
  /** One of that server's declared `methods`. */
  method: string;
  params?: JsonValue;
}

export interface RpcAnswer {
  /** The JSON-RPC `result`, serialized. */
  result: string;
  /** Unix ms just before the request was written — after any cold start
   * and handshake, so the earliest the server could have looked. */
  sentAt: number;
}

/**
 * One GET, bounded: 10 s, the body capped at 1 MiB (`truncated` says when it
 * was cut), no redirect followed, no proxy. The URL must sit in a `net`
 * domain. A `credential` names a declared source and a plain file name in
 * its directory: the host reads the token there and sends it as
 * `Authorization: Bearer` — only to the domains of the `net` entry that
 * declares the source, and only over https (or http to a numeric loopback
 * address). The token never reaches the plugin.
 */
export interface PluginHttp {
  get(request: HttpGet): Promise<HttpAnswer>;
}

export interface HttpGet {
  url: string;
  credential?: { source: string; file: string };
  /** The Accept header; `application/json` when absent. */
  accept?: string;
}

export interface HttpAnswer {
  /** Any status: a 401 is an answer, not a failure. */
  status: number;
  body: string;
  truncated: boolean;
  /** Unix ms just before the request went out. */
  sentAt: number;
}

/** The app's own startup environment, by declared name only. */
export interface PluginEnv {
  /** The raw value, `""` included; null when unset or not declared. */
  get(name: string): Promise<string | null>;
}

export interface PluginSessions {
  /** Spawn a PTY session. Closing signals the whole process group. */
  spawn(
    opts: PluginSpawnOptions,
    onEvent: (event: PluginSessionEvent) => void,
  ): Promise<PluginSessionHandle>;
  /** A process in a terminal the host keeps and draws (`ui.TerminalView`).
   * The plugin never sees its bytes, only its exit; the terminal and its
   * history stay after the exit until the handle's `close`, or until the
   * workspace it was started in closes. Built-in plugins only (absent in an
   * iframe). Admitted as `spawn` is. */
  spawnTerminal?(
    opts: PluginSpawnOptions & {
      /** Refuse a launch prepared for a workspace that is no longer on
       * screen. This can only narrow the host's choice, never redirect it. */
      expectedWorkspace?: WorkspaceRef;
      /** The `ProjectPlace.id` that `cwd` belongs to. With it the process is
       * the project's: it starts only while that very place is attached, and
       * is refused otherwise. Without it the process is the plugin's own. */
      place?: string;
    },
    onExit: (code: number | null) => void,
  ): Promise<PluginTerminalHandle>;
}

export interface PluginSpawnOptions {
  /** Built-in byte-stream utilities may attach to their plugin's service
   * without a pane identity. The host supplies the endpoint at spawn. */
  service?: SharedClientPlan["service"];
  /** Program to run; omit for the user's shell. */
  command?: string | null;
  args?: string[];
  env?: [string, string][];
  cwd?: string;
  cols: number;
  rows: number;
}

export type PluginSessionEvent =
  | { type: "output"; bytes: Uint8Array }
  | { type: "exit"; code: number | null };

export interface PluginSessionHandle {
  readonly id: string;
  write(data: string): Promise<void>;
  resize(cols: number, rows: number): Promise<void>;
  close(): Promise<void>;
}

/** A terminal the host keeps for a plugin (`sessions.spawnTerminal`). */
export interface PluginTerminalHandle {
  /** The terminal's id: what a `TerminalView` is given. */
  readonly id: string;
  /** Signal the program's group. The terminal and its history stay. */
  stop(): Promise<void>;
  /** Stop it if it runs, then release the terminal and its history. Spent
   * after: again is a no-op. */
  close(): Promise<void>;
}

export interface PluginPorts {
  /** Deterministic 10-port block for `key`. */
  allocate(key: string): Promise<number>;
}

/** Open things on the user's machine (capability: `open`) — the default
 * browser for URLs, the default app for file paths. */
export interface PluginOpener {
  openUrl(url: string): Promise<void>;
  openPath(path: string): Promise<void>;
  /** Open a path in a NAMED application — `application` is the app's name as
   * the OS resolves it (macOS: the `open -a` argument, e.g. "Visual Studio
   * Code"), so a plugin can target a specific editor instead of the default
   * handler. Rejects when the path is gone or the app isn't installed. */
  openPathWith(path: string, application: string): Promise<void>;
}

/** A render request always targets the exact document returned at open.
 * Reopen after a change. The host checks the owning live directory again. */
export interface FsPreview {
  file: FsFile;
  kind: "text" | "binary" | "image" | "pdf";
  render(mode: FsPreviewMode, signal?: AbortSignal): Promise<FsPreviewResult>;
}

/** PDF page numbers start at one. Width requests 128–4096 physical pixels.
 * The raster may be smaller to respect the host's pixel budget. */
export type FsPreviewMode = "html" | "image" | { pdf: { page: number; width: number } };

export type FsPreviewResult =
  | { kind: "pdf"; src: string; width: number; height: number; page: number; pages: number }
  | { kind: "html"; html: string }
  | { kind: "image"; src: string; width: number; height: number };

/** Read-only access to the user's PROJECT files, gated by the `fs` capability —
 * its scope (`workspace` / `everywhere`) decides which folders are reachable,
 * enforced host-side by path containment the plugin cannot see or bypass.
 *
 * Lazy by design: `readDir` returns ONE directory's immediate children, so a
 * file-tree UI expands a node on demand instead of walking the whole tree (a
 * giant `node_modules` never loads until someone opens it). Read-only: there is
 * no create/write/delete surface here — that would be its own capability. */
export interface PluginFs {
  /** One directory's immediate children (not recursive). Order is unspecified;
   * callers sort for display. Rejects a path outside the capability's scope. */
  readDir(path: string): Promise<FsEntry[]>;
  /** One file's contents, decoded as UTF-8 text. A binary file comes back with
   * `text: null` / `isBinary: true`; a file past the read cap with
   * `truncated: true` — the plugin decides how to present either. */
  readFile(path: string, opts?: FsReadFileOptions): Promise<FsFile>;
  /** Built-ins with fs only. Resolve a relative image URL against a document
   * in the same workspace directory or worktree. Returns a raster data URL
   * (PNG, JPEG, GIF, WebP), rejecting links and files above 8 MiB. */
  readImage?(documentPath: string, source: string): Promise<string>;
  /** Built-ins declaring fs only. Restricted to live workspace directories,
   * even with an everywhere grant. Abort on viewer close or replacement. */
  preview?(path: string, signal?: AbortSignal): Promise<FsPreview>;
  /** Built-in previews capture their owner before asynchronous work. A null
   * result means the file has no eligible owner in the active workspace. */
  previewScope?(path: string, source?: WorkspaceRef): {
    current(): boolean;
    subscribe(listener: () => void): () => void;
  } | null;
  /** Watch a directory for changes to its LISTING — a child added, removed, or
   * renamed, NOT a content edit. `onChange` fires (coalesced) when the entries
   * change; re-`readDir` to get the new listing. Passive OS notification, so
   * the tree stays live without polling. The handle stops the watch on
   * dispose; its `ready` says whether the host armed it or refused it (a
   * path outside the scope, a watcher limit) — a refused watch never fires.
   * Scoped by the `fs` capability like reads. */
  watch(path: string, onChange: () => void): WatchHandle;
}

/** Narrow WRITE surface over the manifest's declared `fsWrite` path
 * prefixes and the plugin's own workspace directories (`ctx.workspaces`) —
 * the surgery side of session portability (fork/relocate), and the layouts a
 * plugin builds for its CLI. Every call is containment-checked host-side
 * against those roots, on both ends of a copy or a move. */
/** How a copy may differ from its source. */
export interface FsCopyOptions {
  /** `[from, to]` pairs replaced everywhere in the copy, in order — the
   * source read as UTF-8 text, refused when it is not. What a moved store
   * file needs when its text names the place it moved from. */
  replace?: readonly (readonly [string, string])[];
}

export interface PluginFsWrite {
  /** Create a directory (and missing parents). */
  mkdir(path: string): Promise<void>;
  /** Copy one file; `dst` parents are created. BOTH ends must sit inside the
   * declared prefixes. An existing `dst` is overwritten (surgery may retry). */
  copyFile(src: string, dst: string, options?: FsCopyOptions): Promise<void>;
  /** Remove a file, or a directory with everything under it, then
   * every parent folder that left EMPTY, up to the declared prefix. A
   * symlink goes as a link, never followed; a path already gone is not an
   * error; a declared prefix itself is never removed. */
  remove(path: string): Promise<void>;
  /** Write a whole UTF-8 file atomically (tmp + rename). */
  writeFile(path: string, text: string): Promise<void>;
  /** Append one newline-terminated line — a single O_APPEND write. The line
   * itself must not contain a newline. */
  appendLine(path: string, line: string): Promise<void>;
  /** Move a file or a directory — how a layout built aside is
   * published whole. An existing `dst` is replaced: renamed aside, then
   * removed once the move landed, and put back if it did not. Missing `dst`
   * parents are created; a symlink moves as a link. Both ends must sit
   * inside the plugin's write roots, neither may be one. */
  move(src: string, dst: string): Promise<void>;
  /** Copy a directory tree to `dst`, which must not exist yet — how
   * a plugin builds its CLI's layout from the staged skills
   * (`SpawnSkillsInput.dir`) with every file beside each SKILL.md, binary or
   * not. `src` is a staged skills view — read while the host neither
   * restages nor prunes it — or lies inside the plugin's write roots; `dst`
   * lies inside them and is not one. The copy is owner-only, a
   * runnable file stays runnable. A source holding a symlink, or
   * more than 10 000 entries or 256 MiB, is refused with nothing written;
   * one that changes while it is copied can fail the copy, which is then
   * taken back, but never widen it. */
  copyDir(src: string, dst: string): Promise<void>;
}

/** A single parameterized SELECT against a declared store database, opened
 * READ-ONLY host-side (the store cannot be mutated or locked). Rows come
 * back as positional string cells (`null` for SQL NULL) — the plugin owns
 * the schema knowledge and the typing. */
export interface PluginSqlite {
  query(dbPath: string, sql: string, params?: string[]): Promise<SqlAnswer>;
}

/** One query's answer, and whether it is all of it.
 *
 * The rows do not travel alone, because the host may stop a read that would
 * cost too much — and a caller that cannot tell a complete answer from a cut
 * one will show the cut one as complete. That is the failure this shape
 * exists to prevent; a cap without it would only trade a crash for a wrong
 * answer.
 *
 * The stop vocabulary is the file reader's on purpose: a plugin that already
 * knows what `budget` means from walking a store should not learn a second
 * word for it here. */
export interface SqlAnswer {
  rows: (string | null)[][];
  /** `exhausted` — the query had nothing more to give. `budget` — the host
   * stopped it, and the answer is INCOMPLETE: whatever the caller shows from
   * it owes its own reader that news. */
  stopped: "exhausted" | "budget";
  /** What this answer cost, in the measure the budget is kept in: the cells'
   * bytes plus what a row and a cell cost to carry. Reported because a
   * caller cannot derive it — the additions are the host's. */
  payloadBytes: number;
}

export interface FsReadFileOptions {
  /** Preferred read cap in bytes; the host clamps it to its own ceiling.
   * Reading stops there and `truncated` is set. */
  maxBytes?: number;
  /** Start the read HERE instead of at byte zero, which turns `maxBytes` from
   * a ceiling on the whole read into the size of one window: a caller that
   * wants a large file entire walks it window by window, holding one window
   * at a time. `offset + readBytes` is where the next window starts, and
   * `truncated` says whether one remains.
   *
   * A window must begin on a character boundary — an offset landing inside a
   * multi-byte character comes back `isBinary`, because the alternative is
   * for the host to silently move the position the caller asked for and let
   * the two sides' arithmetic drift apart. Resume from a boundary you framed
   * yourself (the end of a line, of a record) and this never arises. */
  offset?: number;
  /** Read a zstd-compressed file as the text it holds: `size`,
   * `offset` and the window then count its decompressed bytes, so it walks
   * like a plain file. A file that is not zstd reads as it is. The session
   * reader asks for it, since an agent may compress the store it keeps
   * (codex's `.jsonl.zst`). A code viewer should not: a `.zst` it opens is
   * what is on disk. */
  inflate?: boolean;
}

/** One directory child. `path` is absolute — pass it straight back into
 * `readDir` / `readFile` to descend (containment is re-checked every call). */
export interface FsEntry {
  name: string;
  path: string;
  kind: FsEntryKind;
  /** Byte size of a regular file; absent for a directory or symlink. */
  size?: number;
  /** Modification time (epoch ms) — what incremental store scans key change
   * detection on. Absent when stat failed. */
  mtime?: number;
}

/** What a child is, WITHOUT following symlinks — a symlink is reported as such,
 * never silently resolved to its target. */
export type FsEntryKind = "file" | "dir" | "symlink";

/** One file's contents. `text` is null when the file is binary (a NUL byte or
 * invalid UTF-8); `truncated` says the text stops at the read cap; `size` is
 * the file's full byte length regardless of the cap; `readBytes` is where the
 * read actually stopped.
 *
 * `readBytes` is given rather than inferred: your `maxBytes` is a REQUEST, and
 * the host clamps it to its own ceiling, so deriving the length from what you
 * asked for overstates it for exactly the callers who asked too much. Both
 * numbers are BYTES — `text.length` counts UTF-16 units and is a different
 * measure entirely. */
export interface FsFile {
  path: string;
  text: string | null;
  isBinary: boolean;
  size: number;
  truncated: boolean;
  readBytes: number;
}

/** Read-only git state of the user's PROJECT repositories, gated by the `git`
 * capability — path-scoped exactly like `fs` (`workspace` / `everywhere`),
 * enforced host-side. Reads never take git's optional locks, so they can run
 * beside an agent's own git commands without ever stalling them. Read-only:
 * stage/commit/discard would be a separate write capability. */
export interface PluginGit {
  /** The working tree's status at `repo` (a worktree path works — each
   * worktree has its own status). Rejects paths outside the scope and
   * incomplete results, including unchecked submodule contents. */
  status(repo: string): Promise<GitStatus>;
  /** Unified diff text for ONE tracked path, relative to `repo` — worktree vs
   * index by default, index vs HEAD with `staged`, or across a revision range
   * with `from`/`to` (`from` alone diffs against the working tree). A renamed
   * file diffs as a rename only when `origPath` names its old path — git
   * pairs the two names and shows the edit; without it the new path reads
   * as a whole new file. Untracked files have no diff; render their plain
   * content (via `fs.readFile`) instead. The text is capped host-side — a
   * generated file's diff can run to hundreds of megabytes — and
   * `truncated` says when it was cut. */
  diffFile(repo: string, file: string, opts?: GitDiffOptions): Promise<GitDiff>;
  /** One file as git stores it — at revision `rev`, or in the index when
   * `rev` is omitted: the whole side of a diff, for a reader that needs the
   * lines between its hunks (the working tree's side is `fs.readFile`).
   * `null` when the file is not there — added after `rev`, deleted, an unborn
   * HEAD, a root commit's parent. The stored blob, unfiltered (no textconv,
   * no end-of-line conversion: the text a diff of that side shows), capped
   * host-side like a diff. Rejects a path outside the scope. */
  fileAt(repo: string, file: string, rev?: string): Promise<GitBlob | null>;
  /** The repo's history for a changes view: the full recent log (newest
   * first, capped by the host), annotated with the branch's fork point off
   * `base` (defaulting to the repo's default branch — exact for worktrees
   * created off it) and how many commits sit on the branch's side of it. */
  history(repo: string, opts?: GitHistoryOptions): Promise<GitHistory>;
  /** The repo's local branches and which one is checked out — for a plugin
   * that offers a choice of branch (a base to fork from, a ref to browse
   * with `history`'s `rev`). Capped host-side at a thousand names. */
  branches(repo: string): Promise<GitBranches>;
  /** The paths changed across `from..to` — or everything since `from`
   * (committed or not, untracked files included as `?` entries) when `to` is
   * omitted. The file list behind one commit or a "since the fork" summary. */
  changedFiles(repo: string, from: string, to?: string): Promise<GitChangedFile[]>;
  /** Watch the repo for status-relevant changes — working-tree edits AND
   * index/HEAD/ref moves (stage, commit, checkout). `onChange` fires
   * throttled; re-`status` to get the fresh state (debounce it — bursts are
   * normal). Passive OS notification: nothing is polled, nothing is locked.
   * The handle's `ready` rejects when the host refused the watch (a repo
   * outside the scope, a watcher limit): such a handle never fires, and a
   * fresh `watch` is the retry. */
  watch(repo: string, onChange: () => void): WatchHandle;
}

/** One file's unified diff as text. `truncated` means the host stopped at
 * its cap (whole lines only, so the last line is intact) — say so in the
 * view rather than presenting the head of a diff as all of it. */
export interface GitDiff {
  text: string;
  truncated: boolean;
}

/** One stored file. `text` is null for a binary file (`isBinary`);
 * `truncated` means the host stopped at its cap, at a line boundary. */
export interface GitBlob {
  text: string | null;
  isBinary: boolean;
  truncated: boolean;
}

export interface GitDiffOptions {
  /** Diff the index against HEAD (what's staged) instead of the worktree
   * against the index. Ignored when `from` is present. */
  staged?: boolean;
  /** Diff from this revision — a commit's parent, a fork point. A root
   * commit's absent parent is handled host-side (empty tree). */
  from?: string;
  /** Diff up to this revision; omitted = the working tree. */
  to?: string;
  /** The file's path BEFORE a rename — `GitStatusEntry.origPath` or
   * `GitChangedFile.origPath` when set. Both paths then go into the
   * pathspec with rename detection on, so the diff is the rename plus its
   * edits rather than every line added under the new name. */
  origPath?: string;
}

export interface GitHistoryOptions {
  /** The base the fork point is measured against; omitted = the repo's
   * default branch. */
  base?: string;
  /** How many commits to list (the host clamps it). Lazy scrolling grows
   * this window; `ahead` stays honest regardless of it. */
  limit?: number;
  /** Walk history from this ref instead of the working tree's HEAD — a
   * branch can be browsed without being checked out anywhere. The built-in
   * Git tab follows HEAD only; this is here for a plugin that offers the
   * choice. */
  rev?: string;
}

/** A repo's local branches and which one is checked out (`branches`). */
export interface GitBranches {
  /** The branch the working tree is on; null when detached. */
  current: string | null;
  /** Local branch names, alphabetical; remote-tracking refs excluded. */
  branches: string[];
}

/** One commit in a history listing. */
export interface GitCommit {
  sha: string;
  author: string;
  /** Author time, unix seconds. */
  timestamp: number;
  /** The one-line commit subject. */
  subject: string;
}

/** A branch's history: the full recent log (capped), annotated with its
 * fork point so a UI can draw the boundary between the branch's own commits
 * and the base history beneath them. */
export interface GitHistory {
  /** The fork point commit; null = no meaningful fork (the repo IS the
   * base). It appears in `commits` too, where the boundary sits. */
  forkSha: string | null;
  /** Commits on the branch's own side of the fork — honest even when the
   * fork lies beyond the listing cap. Null without a fork. */
  ahead: number | null;
  /** Recent commits from HEAD, newest first, capped: the branch's own
   * commits, then the fork commit and the base history below it. */
  commits: GitCommit[];
}

/** One changed path across a revision range. `code` is git's status letter
 * (`M`/`A`/`D`/`R`/`C`/`T`), or `?` for an untracked file — those appear
 * only in an open-ended range, where the working tree counts, and have no
 * diff: render their plain content (via `fs.readFile`) like a status
 * entry's untracked path. Renames fold into one entry carrying both names. */
export interface GitChangedFile {
  /** Path relative to the directory passed to `changedFiles`. */
  path: string;
  origPath: string | null;
  code: string;
}

/** A working tree's git status: the branch header plus every changed path. */
export interface GitStatus {
  /** Current branch; absent when HEAD is detached. */
  branch: string | null;
  detached: boolean;
  /** HEAD commit sha; absent on an unborn branch. */
  oid: string | null;
  /** Upstream branch, when configured (agent worktrees usually have none). */
  upstream: string | null;
  ahead: number | null;
  behind: number | null;
  /** Changed paths, in git's own output order. */
  entries: GitStatusEntry[];
}

/** One changed path. `staged`/`unstaged` carry git's porcelain v2 codes
 * verbatim (`M`odified, `A`dded, `D`eleted, `R`enamed, …; `"."` = unchanged
 * on that side) — how to word them is the plugin's presentation concern. */
export interface GitStatusEntry {
  /** Path relative to the directory passed to `status`. */
  path: string;
  /** The pre-rename path, when the index stages a rename. */
  origPath: string | null;
  staged: string;
  unstaged: string;
  untracked: boolean;
  conflicted: boolean;
}
