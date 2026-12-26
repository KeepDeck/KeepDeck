import type { UsageGroupKey } from "../../ipc/generated/usage/UsageGroupKey";
import type { UsageGrouping } from "../../ipc/generated/usage/UsageGrouping";
import type { UsageGroupOf } from "../../ipc/generated/usage/UsageGroupOf";
import { workspaceKey } from "./workspaceNames";

/** By what a group is asked for again; none for a session, which holds
 * nothing further. */
export function groupKey(of: UsageGroupOf): UsageGroupKey | null {
  switch (of.kind) {
    case "workspace":
      return { kind: "workspace", identity: of.identity };
    case "team":
      return { kind: "team", workspace: of.workspace.identity, team: of.team };
    case "agent":
      return { kind: "agent", agent: of.agent };
    case "model":
      return { kind: "model", identity: of.identity };
    case "unknownModel":
      return { kind: "unknownModel" };
    case "session":
      return null;
  }
}

/** The grouping a group is one of. */
export function groupingOf(key: UsageGroupKey): UsageGrouping {
  return key.kind === "unknownModel" ? "model" : key.kind;
}

/** One text per group of a grouping, the same for as long as it is that
 * group: a list's key. */
export function groupKeyId(key: UsageGroupKey): string {
  switch (key.kind) {
    case "workspace":
      return workspaceKey(key.identity);
    case "team":
      return JSON.stringify([workspaceKey(key.workspace), key.team]);
    case "agent":
      return key.agent;
    case "model":
      return JSON.stringify([key.identity.provider, key.identity.id]);
    case "unknownModel":
      return "";
  }
}

/** The same of a group the core tells, a session too. */
export function groupId(of: UsageGroupOf): string {
  if (of.kind === "session") return JSON.stringify([of.agent, of.id]);
  const key = groupKey(of);
  return key === null ? "" : groupKeyId(key);
}
