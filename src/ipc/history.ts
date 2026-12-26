import { invoke } from "@tauri-apps/api/core";
import type { SqlAnswer } from "@keepdeck/plugin-api";
import type { RecentProjects } from "../domain/recentProject";

/**
 * The session-search index ([F8] global browser) — a disposable SQLite+FTS5
 * projection at `<keepdeck_home>/index.sqlite`. Discovery and parsing happen
 * in the agent plugins; these commands move normalized rows in and hits out,
 * so search-as-you-type never touches a plugin.
 */

/** A stored ref + change stamp — the incremental scan's diff base. */
export interface IndexedRef {
  reference: string;
  mtime: number;
  size: number;
}

/** One row a scan upserts (plugin-normalized). */
export interface IndexRowInput {
  sessionId: string;
  reference: string;
  cwd: string;
  title?: string | null;
  transcriptPath?: string | null;
  mtime: number;
  size: number;
  content: string;
}

/** One search hit, newest first. */
export interface SearchHit {
  agent: string;
  sessionId: string;
  reference: string;
  cwd: string;
  title: string | null;
  transcriptPath: string | null;
  mtime: number;
  /** The text around the match, when content matched; each match in it is
   * marked, and `snippetParts` reads the marks. */
  snippet: string | null;
}

export function indexRefs(agent: string): Promise<IndexedRef[]> {
  return invoke("index_refs", { agent });
}

export function indexUpsert(agent: string, rows: IndexRowInput[]): Promise<void> {
  return invoke("index_upsert", { agent, rows });
}

export type StoreMerge =
  | { status: "unchanged" }
  | { status: "conflicts"; ids: string[] }
  | { status: "merged"; backup: string };

export function indexMergeStore(
  store: string,
  alias: string,
  fresh: IndexRowInput[],
): Promise<StoreMerge> {
  return invoke("index_merge_store", { store, alias, fresh });
}

/** A session's new ref, carried over without a re-read. */
export interface CarriedRefInput {
  sessionId: string;
  reference: string;
  transcriptPath: string | null;
  mtime: number;
  size: number;
}

/** Move indexed sessions to new refs, keeping what was read of them (a
 * session its plugin can no longer read, task-417). Per row: whether the
 * session was indexed — a miss changed nothing. */
export function indexCarry(agent: string, rows: CarriedRefInput[]): Promise<boolean[]> {
  return invoke("index_carry", { agent, rows });
}

/** A session the prune DROPPED — the key whose cached answers are stale
 * from this moment. */
export interface PrunedKey {
  agent: string;
  sessionId: string;
}

export function indexPrune(agent: string, live: string[]): Promise<PrunedKey[]> {
  return invoke("index_prune", { agent, live });
}

/** One page of hits plus the full match count ("shown X of N"). */
export interface SearchPage {
  hits: SearchHit[];
  total: number;
}

/** Directory membership carried IN a search: the workspace block asks
 * `only`, the global block `except`. Exact cwd paths both ways — the
 * workspace-directory rule lives in the webview's domain. */
export type IndexFolderScope =
  | { mode: "only"; dirs: string[] }
  | { mode: "except"; dirs: string[] };

export function indexSearch(
  query: string,
  limit: number,
  offset: number,
  agent?: string,
  folders?: IndexFolderScope,
): Promise<SearchPage> {
  return invoke("index_search", {
    query,
    limit,
    offset,
    agent: agent ?? null,
    folders: folders ?? null,
  });
}

/** One (agent, session_id) join key — the journal row's targeted ask. */
export interface IndexLookupKey {
  agent: string;
  sessionId: string;
}

/** One keyed lookup answer: the question it answers rides WITH it, so
 * belonging never depends on order or count. The key is the ASKED pair
 * (in `foreign`, deliberately not the agent that was found — that is the
 * branch's whole point). `absent` is absence BY KEY. Narrows on `status`:
 * `reference`/`mtime` exist ONLY on a hit — reading them outside the
 * branch does not compile. `title` on a hit is present-and-nullable
 * (an honest "no title"), a different thing from absent. */
export type IndexLookupAnswer = IndexLookupKey & (
  | {
      status: "hit";
      reference: string;
      title: string | null;
      mtime: number;
      /** The transcript file the plugin declared for this session —
       * separate from the opaque `reference`; null when it declared none. */
      transcriptPath: string | null;
    }
  | { status: "foreign"; agents: string[] }
  | { status: "absent" }
);

/** Answer (agent, session_id) keys exactly — hits by key, never by
 * enumerating the table; every answer carries its own key, duplicates
 * are a contract violation and refuse loudly. */
export function indexLookup(keys: IndexLookupKey[]): Promise<IndexLookupAnswer[]> {
  return invoke("index_lookup", { keys });
}

/** A session whose text names what was asked about: where it is read, its
 * title and when it last moved, and the text around the match, marked as a
 * [`SearchHit`]'s is. */
export interface SessionMention extends IndexLookupKey {
  reference: string;
  title: string | null;
  mtime: number;
  piece: string;
}

/** Which of the sessions `keys` name `token`, whole, in their text; in no
 * order. */
export function indexMentions(token: string, keys: IndexLookupKey[]): Promise<SessionMention[]> {
  return invoke("index_mentions", { token, keys });
}

/** The `sqliteReadonly` capability's backend: one plugin's query,
 * containment-checked in Rust against that plugin's declared prefixes. */
export function pluginsSqliteQuery(
  pluginId: string,
  dbPath: string,
  sql: string,
  params: string[],
): Promise<SqlAnswer> {
  return invoke("plugins_sqlite_query", { pluginId, dbPath, sql, params });
}

/** Every project agents have worked in, newest first — the welcome
 * screen's list. As fresh as the index: declare a need through the
 * session index's owner, and ask again on its next revision. */
export function recentProjects(): Promise<RecentProjects> {
  return invoke<RecentProjects>("recent_projects");
}
