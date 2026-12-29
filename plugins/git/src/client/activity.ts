import type { GitFailure, GitIndexAction, GitIndexResult, GitIndexSelection } from "@keepdeck/plugin-api";

export const indexRefusals = {
  indexTooLarge: "Selection or index too large. Try fewer files or use Git in a terminal.",
  indexUnsupported: "Unsupported selection. Check the files and Git attributes.",
};

export interface Entry {
  id: number;
  at: number;
  action: GitIndexAction;
  count: number;
  unit: GitIndexSelection["kind"];
  outcome: GitIndexResult | GitFailure;
}

// One budget across every checkout visited by the view. Never retain a
// snapshot, command line, error text or list of paths in a receipt.
export function createActivity() {
  let serial = 0;
  const recent: { target: string; entry: Entry }[] = [];
  return {
    add(target: string, action: GitIndexAction, count: number, outcome: Entry["outcome"], unit: Entry["unit"] = "files") {
      recent.unshift({ target, entry: { id: ++serial, at: Date.now(), action, count, outcome, unit } });
      if (recent.length > 50) recent.pop();
    },
    forTarget(target: string) {
      return recent.filter(item => item.target === target).map(item => item.entry);
    },
    clear() {
      recent.length = 0;
    },
  };
}
