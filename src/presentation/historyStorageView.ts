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
import { paneNamedTitle, type Pane, type TitleAgent } from "../domain/deck";
import type { HistoryStorage } from "../ipc/generated/terminal/HistoryStorage";
import type { SessionId } from "../ipc/generated/lifecycle/SessionId";
import type { Usage } from "../ipc/generated/terminal/Usage";

/** Who a session's terminal is the page's: an agent's pane by the title it
 * may be named under, or a plugin's terminal started in a workspace — or
 * unknown. */
export type SessionOwner =
  | { kind: "pane"; title: string }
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
  let unknown = 0;
  const rows = usage.sessions.map((row) => {
    const owner = row.leaving ? null : ownerOf(row.session);
    const label = row.leaving ? "Closed terminal" : (ownerLabel(owner) ?? `Terminal ${++unknown}`);
    return {
      key: `${row.session}:${row.generation}`,
      label,
      size: sizeOf(row.usage),
      leaving: row.leaving || row.usage.pending > 0,
    };
  });
  return {
    kind: "ready",
    total: sizeOf(usage.total),
    measure: allocated ? "Space taken on disk" : "Data size (space on disk not known yet)",
    rows,
  };
}

function ownerLabel(owner: SessionOwner): string | null {
  if (owner === null) return null;
  if (owner.kind === "pane") return owner.title;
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

/** What naming a session's owner needs of the page: which pane's session it
 * is, which plugin's terminal, and the deck, agents and plugins to name them
 * by. */
export interface OwnerSources {
  paneOf(session: SessionId): string | null;
  pluginOf(session: SessionId): { pluginId: string; workspace: string } | null;
  workspaces: readonly { id: string; name: string; panes: readonly Pane[] }[];
  agents: readonly TitleAgent[];
  pluginName(pluginId: string): string;
}

/** `session`'s owner as the page knows it now: a pane by its manual name or
 * "<Agent> N", a plugin's terminal by the plugin's and its workspace's
 * names — or unknown, which alone says nothing of whether it closed. */
export function sessionOwnerIn(session: SessionId, sources: OwnerSources): SessionOwner {
  const paneId = sources.paneOf(session);
  if (paneId !== null) {
    for (const workspace of sources.workspaces) {
      const index = workspace.panes.findIndex((pane) => pane.id === paneId);
      if (index >= 0) return { kind: "pane", title: paneNamedTitle(workspace.panes[index], index, sources.agents) };
    }
    return null;
  }
  const plugin = sources.pluginOf(session);
  if (plugin === null) return null;
  const workspace = sources.workspaces.find((candidate) => candidate.id === plugin.workspace);
  return { kind: "plugin", plugin: sources.pluginName(plugin.pluginId), workspace: workspace?.name ?? null };
}
