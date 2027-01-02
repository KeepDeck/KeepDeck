import type { GitBranchTarget, GitSearch } from "@keepdeck/plugin-api";

type Search = Extract<GitSearch, { kind: "text" | "tip" | "sha" | "path" | "tagRange" | "branchRange" | "branchSolo" }>;

export interface HistoryQuery {
  text: string;
  query: Search;
  fallback?: boolean;
}

// A branch filter must never fall back to a walk over the entire repository.
export function branchQuery(target: GitBranchTarget, text = ""): HistoryQuery | undefined {
  if (text.length > 4096 || /[\0\r\n]/.test(text) || new TextEncoder().encode(text).length > 4096) return;
  return { text, query: { kind: "branchRange", target, filter: text || null } };
}

// A leading ./ makes even extensionless paths unambiguous. For a filename
// that could also be prose, try a literal path first, then the combined
// text walk only after a definitive miss. Never run two cursors at once.
export function historyQuery(text: string): HistoryQuery | undefined {
  if (!text || text.length > 16384 || /[\0\r\n]/.test(text)) return;
  const bytes = new TextEncoder().encode(text).length;
  const explicit = text.startsWith("./");
  const pathLike = explicit || text.includes("/") || (!text.includes("@") && (
    /^\S*\.[\p{Letter}\p{Number}_-]+$/u.test(text) || /^(Makefile|Dockerfile|LICENSE|README|CHANGELOG)$/.test(text)
  ));
  if (pathLike) {
    const path = (explicit ? text.slice(2) : text).replace(/\/$/, "");
    if (bytes > 16384 || path.split("/").some(part => !part || part === "." || part === "..")) return;
    return { text, query: { kind: "path", path }, fallback: !explicit && bytes <= 4096 };
  }
  if (bytes <= 4096) return { text, query: { kind: "text", text } };
}
