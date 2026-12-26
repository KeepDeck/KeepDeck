/**
 * What Settings → Storage says of the history on the disk: its directory's
 * state, the total, and one row per session generation, each named by what
 * the page knows of its owner — never by a terminal's title, a command, a
 * path or its text.
 *
 * The sizes are the room taken on the disk when it is known for every file,
 * else the data's length for the whole breakdown, said so. Files that are to
 * go are part of the sum and marked; nothing here promises what a cleanup
 * would free.
 */
import { panePositionalTitle, type Pane, type TitleAgent } from "../domain/deck";
import type { HistoryStorage } from "../ipc/generated/terminal/HistoryStorage";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { WritePause } from "../ipc/generated/terminal/WritePause";
import type { Usage } from "../ipc/generated/terminal/Usage";

/** Who a session's terminal is the page's: an agent's pane by its
 * positional title, or a plugin's terminal started in a workspace — or
 * unknown. */
export type SessionOwner =
  | { kind: "pane"; title: string; workspace: string }
  | { kind: "plugin"; plugin: string; workspace: string | null }
  | null;

/** What the latest ask of the core came to. */
export type StorageRead =
  | { kind: "loading" }
  | { kind: "failed" }
  | { kind: "answered"; storage: HistoryStorage };

export interface StorageRowView {
  key: string;
  label: string;
  size: string;
  /** Some of its files are to go and are still on the disk. */
  leaving: boolean;
}

export type StorageView =
  | { kind: "note"; text: string; warn: boolean }
  | {
      kind: "ready";
      total: string;
      /** What the sizes measure, said once for the whole breakdown. */
      measure: string;
      rows: StorageRowView[];
      warnings: string[];
    };

/** What Storage shows for `read`, each session named through `ownerOf`. */
export function storageView(read: StorageRead, ownerOf: (session: SessionId) => SessionOwner): StorageView {
  if (read.kind === "loading") return { kind: "note", text: "Loading…", warn: false };
  if (read.kind === "failed") return { kind: "note", text: "Could not read the history's size.", warn: true };
  const { storage } = read;
  if (storage.kind === "preparing") return { kind: "note", text: "Preparing the history folder…", warn: false };
  if (storage.kind === "unavailable") {
    return { kind: "note", text: "History on disk is unavailable: older lines are not kept beyond memory.", warn: true };
  }
  const { usage } = storage;
  // The room taken is known for every file exactly when it is for the sum.
  const allocated = usage.total.allocated !== null;
  const sizeOf = (counted: Usage) => formatBytes(allocated ? (counted.allocated ?? 0) : counted.bytes);
  const names = new Map<string, number>();
  const labelFor = (session: SessionId, leaving: boolean) => {
    const label = leaving ? "Closed terminal" : (ownerLabel(ownerOf(session)) ?? "Terminal");
    names.set(label, (names.get(label) ?? 0) + 1);
    return label;
  };
  const rows = usage.sessions.map((row) => {
    const label = labelFor(row.session, row.leaving);
    return {
      key: `${row.session}:${row.generation}`,
      label,
      size: sizeOf(row.usage),
      leaving: row.leaving || row.usage.pending > 0,
    };
  });
  for (const row of rows) {
    if ((names.get(row.label) ?? 0) > 1 || row.label === "Terminal") {
      row.label += ` · ${row.key}`;
    }
  }
  const warnings = usage.pauses.map(([session, reason]) => {
    const owner = ownerLabel(ownerOf(session)) ?? "Terminal";
    return `${owner} (#${session}) paused writing history. ${PAUSE_REASON[reason]}`;
  });
  return {
    kind: "ready",
    warnings,
    total: sizeOf(usage.total),
    measure: allocated ? "Space taken on disk" : "Data size (space on disk not known yet)",
    rows,
  };
}

const PAUSE_REASON: Record<WritePause, string> = {
  quota: "The shared history limit is full.",
  noSpace: "There is too little space on disk.",
  refused: "A history record could not be saved.",
  failed: "The last disk operation failed.",
};

function ownerLabel(owner: SessionOwner): string | null {
  if (owner === null) return null;
  if (owner.kind === "pane") return `${owner.title} · ${owner.workspace}`;
  return owner.workspace === null ? owner.plugin : `${owner.plugin} · ${owner.workspace}`;
}

const UNITS = ["B", "KB", "MB", "GB", "TB"] as const;

/** A byte count as a person reads it: whole bytes, else one decimal under 10
 * of a unit of 1024. */
export function formatBytes(bytes: number): string {
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  if (unit === 0) return `${value} B`;
  return `${value < 10 ? value.toFixed(1) : Math.round(value)} ${UNITS[unit]}`;
}

/** What naming sessions' owners needs of the page: the panes' sessions, the
 * plugins' terminals, and the deck, agents and plugins to name them by. */
export interface OwnerSources {
  /** Each session the panes hold, by pane id. */
  paneSessions: ReadonlyMap<SessionId, string>;
  /** Whose terminal a session is: a keyed lookup. */
  pluginOf(session: SessionId): { pluginId: string; workspace: string } | null;
  workspaces: readonly { id: string; name: string; panes: readonly Pane[] }[];
  agents: readonly TitleAgent[];
  plugins: readonly { id: string; name: string }[];
}

/** The owners of sessions as the page knows them now: a pane by "<Agent> N",
 * a plugin's terminal by the plugin's and its workspace's names — or
 * unknown, which alone says nothing of whether it closed. Each source is
 * read once into an index here; every session after is a keyed lookup. */
export function sessionOwners(sources: OwnerSources): (session: SessionId) => SessionOwner {
  const labels = new Map(sources.agents.map((agent) => [agent.id, agent.label]));
  const pluginNames = new Map(sources.plugins.map((plugin) => [plugin.id, plugin.name]));
  const workspaceNames = new Map<string, string>();
  const panes = new Map<string, SessionOwner>();
  for (const workspace of sources.workspaces) {
    workspaceNames.set(workspace.id, workspace.name);
    workspace.panes.forEach((pane, index) =>
      panes.set(pane.id, {
        kind: "pane",
        title: panePositionalTitle(pane, index, labels.get(pane.agentType)),
        workspace: workspace.name,
      }),
    );
  }
  return (session) => {
    const paneId = sources.paneSessions.get(session);
    if (paneId !== undefined) return panes.get(paneId) ?? null;
    const plugin = sources.pluginOf(session);
    if (plugin === null) return null;
    return {
      kind: "plugin",
      plugin: pluginNames.get(plugin.pluginId) ?? plugin.pluginId,
      workspace: workspaceNames.get(plugin.workspace) ?? null,
    };
  };
}
