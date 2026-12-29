import type { Budget, DiscussionStorage } from "../domain/settings/discussionStorage";
import { formatBytes } from "./historyStorageView";

export const storageWords = {
  title: "Review discussions",
  loading: "Loading discussion storage…",
  unavailable: "Could not read discussion storage. Try again.",
  retry: "Reload storage",
  reload: "Discard edits and reload",
  save: "Save limits",
  saving: "Saving limits…",
  saved: "Limits saved.",
  failed: "Could not confirm the change. Reload to check the saved limits.",
  conflict: "Limits changed elsewhere. Reload the current values before saving.",
  invalid: "Enter a positive whole number of MiB for each limit.",
  workspace: "Per workspace (MiB)",
  profile: "Entire profile (MiB)",
  usage: "Discussion storage by workspace",
  unknown: "Other workspace",
  retention: "Discussions, drafts and original quotes do not expire. Lowering a limit keeps existing history. Removing a workspace deletes its discussions and breaks their links.",
  cleanup: "Clearing terminal history leaves reviews intact. There is no disposable review cache.",
};

function budgetText(budget: Budget, limit: number) {
  const size = (budget.used / (1024 * 1024)).toLocaleString("en-US", { maximumFractionDigits: 2 });
  const used = budget.used > 0 && size === "0" ? "<0.01" : size;
  return `${used} of ${limit} MiB`;
}

function warning(budget: Budget, name: string) {
  switch (budget.level) {
    case "normal": return null;
    case "warning": return `${name} is near its limit. Increase the limit to leave room for drafts.`;
    case "reserved": return `${name} has reached the reserve. Increase the limit to write drafts.`;
    case "full": return `${name} has reached its limit. Increase it to write drafts or publish.`;
  }
}

export function discussionStorageView(report: DiscussionStorage, names: ReadonlyMap<string, string>) {
  const rows = report.workspaces.map(({ workspace, budget }) => {
    const name = names.get(workspace) || storageWords.unknown;
    return {
      key: workspace, name, size: budgetText(budget, report.limits.workspaceMib),
      warning: warning(budget, name),
    };
  });
  const profile = warning(report.profile, "The profile");
  return {
    rows,
    warnings: [profile, ...rows.map(row => row.warning)].filter((text): text is string => text !== null),
    usage: `Profile usage · ${budgetText(report.profile, report.limits.profileMib)}`,
    disk: `Database file · ${formatBytes(report.databaseBytes)}. SQLite can reuse ${report.freePages} free pages (${formatBytes(report.freePages * report.pageBytes)}) without shrinking the file.`,
    policy: `Limits count stored text and record overhead. Warnings begin at ${report.warningPercent}%. The last ${report.reservePercent}% is reserved for publishing and delivery records. Both limits apply.`,
  };
}
