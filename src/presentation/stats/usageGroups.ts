import { workspaceKey } from "./workspaceNames";
import type { UsageGroupOf } from "../../ipc/generated/usage/UsageGroupOf";

/** One text per group, the same for as long as it is that group: a list's
 * key. */
export function groupId(of: UsageGroupOf): string {
  switch (of.kind) {
    case "workspace":
      return workspaceKey(of.identity);
    case "team":
      return JSON.stringify([workspaceKey(of.workspace), of.team]);
    case "agent":
      return of.agent;
    case "model":
      return JSON.stringify([of.identity.provider, of.identity.id]);
    case "unknownModel":
      return "";
    case "session":
      return JSON.stringify([of.agent, of.id]);
  }
}
