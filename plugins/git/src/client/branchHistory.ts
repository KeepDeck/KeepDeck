import type {
  GitBranchSummary, GitBranchTarget, GitFailure, GitHistoryBase, GitName, GitOperations, GitReference, GitSnapshot,
} from "@keepdeck/plugin-api";
import { gitName } from "./names";
import { referenceKey, type Entry, type ReferenceGroups } from "./navigationModel";
import type { Session } from "./session";

export type BranchChoice = { kind: "auto" } | { kind: "ref"; name: GitName }
  | { kind: "creation" } | { kind: "commit"; oid: string };

export interface BranchOption {
  key: string;
  choice: BranchChoice;
  label: string;
  detail?: string;
  selected: boolean;
}

export interface BranchHistoryState {
  choice: BranchChoice;
  label?: string;
  target?: GitBranchTarget;
  summary?: GitBranchSummary;
  loading: boolean;
  failure?: GitFailure;
  missing?: "unborn" | "default" | "ref" | "creation" | "commit";
}

type Branch = Entry & { item: GitReference };
interface Index {
  direct: Map<string, Branch>;
  standard?: Branch;
}

// The picker and the counter share the graph's immutable groups. Do not
// re-read the raw names of every branch on a working tree refresh.
const indices = new WeakMap<ReferenceGroups, Index>();
function indexOf(groups: ReferenceGroups) {
  const cached = indices.get(groups);
  if (cached) return cached;
  const direct = new Map<string, Branch>();
  const aliases: Branch[] = [];
  function branch(entry: Entry): entry is Branch {
    return "commit" in entry.item && !!entry.item.commit;
  }
  for (const entries of [groups.branches, groups.remoteBranches]) {
    for (const entry of entries) {
      if (!branch(entry)) continue;
      if (!entry.item.symbolic) direct.set(entry.key, entry);
      else if (entry.group === "remoteBranches" && entry.label.endsWith("/HEAD")) aliases.push(entry);
    }
  }
  let origin: Branch | undefined;
  let fallback: Branch | undefined;
  let count = 0;
  for (const alias of aliases) {
    const target = alias.item.symbolic && direct.get(referenceKey(alias.item.symbolic));
    if (!target || target.group !== "remoteBranches" || alias.item.oid !== target.item.oid ||
        !target.label.startsWith(alias.label.slice(0, alias.label.lastIndexOf("/") + 1))) continue;
    if (alias.key === "refs/remotes/origin/HEAD") {
      origin = target;
      break;
    }
    fallback = target;
    count++;
  }
  const index = { direct, standard: origin ?? (count === 1 ? fallback : undefined) };
  indices.set(groups, index);
  return index;
}

const automatic = { kind: "auto" } as const;
function choiceKey(choice: BranchChoice) {
  if (choice.kind === "ref") return referenceKey(choice.name);
  return choice.kind === "commit" ? "commit/" + choice.oid : choice.kind;
}

export function branchChoices(groups: ReferenceGroups, snapshot: GitSnapshot, choice: BranchChoice): BranchOption[] {
  const { direct, standard } = indexOf(groups);
  const creation = snapshot.repository?.creation;
  const selected = choiceKey(choice);
  const options: BranchOption[] = [];
  function add(key: string, value: BranchChoice, label: string, detail?: string) {
    options.push({ key, choice: value, label, detail, selected: key === selected });
  }
  add("auto", automatic, "Default branch", standard?.title);
  if (creation) add("creation", { kind: "creation" }, "Worktree creation", creation.oid);
  if (choice.kind === "commit") add(selected, choice, "Commit", choice.oid);
  if (choice.kind === "ref" && !direct.has(selected)) add(selected, choice, gitName(choice.name), "Unavailable");
  for (const entry of direct.values()) {
    const group = entry.group === "branches" ? "Local" : "Remote";
    add(entry.key, { kind: "ref", name: entry.item.name }, group + " · " + entry.label);
  }
  return options;
}

function resolve(groups: ReferenceGroups, snapshot: GitSnapshot, choice: BranchChoice): BranchHistoryState {
  const { head, repository } = snapshot;
  const idle = { choice, loading: false };
  if (head.kind === "unborn") return { ...idle, missing: "unborn" };
  let base: GitHistoryBase;
  let label: string;
  if (choice.kind === "auto" || choice.kind === "ref") {
    const { standard, direct } = indexOf(groups);
    const entry = choice.kind === "auto" ? standard : direct.get(referenceKey(choice.name));
    if (!entry) return choice.kind === "auto" ? { ...idle, missing: "default" }
      : { ...idle, missing: "ref", label: gitName(choice.name) };
    base = { kind: "ref", name: entry.item.name, oid: entry.item.oid };
    label = entry.label;
  } else {
    const oid = choice.kind === "creation" ? repository?.creation?.oid : choice.oid;
    if (!oid || oid.length !== head.oid.length || !/^(?:[0-9a-f]{40}|[0-9a-f]{64})$/.test(oid) || /^0+$/.test(oid)) {
      return { ...idle, missing: choice.kind };
    }
    base = { kind: "commit", oid };
    label = choice.kind === "creation" ? "Worktree creation" : oid.slice(0, 10);
  }
  return { choice, label, target: { head: head.oid, base }, loading: true };
}

function sameTarget(a: GitBranchTarget, b: GitBranchTarget) {
  return a.head === b.head && a.base.oid === b.base.oid && choiceKey(a.base) === choiceKey(b.base);
}

export type BranchHistory = ReturnType<typeof createBranchHistory>;

export function createBranchHistory(git: GitOperations, session: Session) {
  const listeners = new Set<() => void>();
  const empty: BranchHistoryState = { choice: automatic, loading: false };
  let state = empty;
  let disposed = false;
  let active: { groups: ReferenceGroups; key: string; scope: string; version: string; head?: string; identified: boolean } | undefined;
  // Keep a one-off starting commit across dock hides only for the same
  // checkout and branch. Never persist it or retain the old result.
  let picked: { key: string; choice: BranchChoice } | undefined;

  function publish(value: BranchHistoryState) {
    state = value;
    for (const listener of listeners) listener();
  }

  async function read(scope: string, version: string, target: GitBranchTarget) {
    const result = await git.branchSummary(scope, version, target).catch(() => ({ ok: false, error: "unavailable" } as const));
    if (disposed || state.target !== target) return;
    if (!result.ok && (result.error === "revoked" || result.error === "changed")) {
      session.invalidate(scope, result.error);
      return;
    }
    if (result.ok && result.value.scope === scope && result.value.version === version && sameTarget(result.value.target, target)) {
      publish({ ...state, loading: false, summary: result.value });
    } else publish({ ...state, loading: false, failure: result.ok ? "stale" : result.error });
  }

  function sync(groups: ReferenceGroups) {
    if (disposed) return;
    const { scope, snapshot, facts, loading, branchBases } = session.getSnapshot();
    if (facts.place === "hidden" || scope?.extent !== "checkout" || !snapshot?.repository || snapshot.scope !== scope.scope) {
      if ((active && !active.identified) || (facts.place !== "hidden" && !loading)) picked = undefined;
      active = undefined;
      if (state !== empty) publish(empty);
      return;
    }
    const { head, repository: { graphVersion: version } } = snapshot;
    const identified = !!scope.checkoutId;
    const key = JSON.stringify([facts.workspace.id, facts.workspace.instance, scope.checkoutId || scope.scope,
      head.kind, head.kind === "detached" ? head.oid : head.branch]);
    if (picked?.key !== key) picked = undefined;
    const name = identified && head.kind === "branch" ? branchBases?.get(key) : undefined;
    const choice = picked?.choice ?? (name ? { kind: "ref" as const, name } : automatic);
    const oid = head.kind === "unborn" ? undefined : head.oid;
    const same = active?.key === key && active.scope === scope.scope && active.version === version && active.head === oid;
    active = { groups, scope: scope.scope, key, version, head: oid, identified };
    if (same && choiceKey(state.choice) === choiceKey(choice)) return;
    const next = resolve(groups, snapshot, choice);
    if (same && next.target && state.target && sameTarget(next.target, state.target)) {
      publish({ ...state, choice, label: next.label });
      return;
    }
    publish(next);
    if (next.target && state.target === next.target && !disposed) void read(scope.scope, version, next.target);
  }

  return {
    getSnapshot: () => state,
    subscribe(listener: () => void) {
      if (!disposed) listeners.add(listener);
      return () => { listeners.delete(listener); };
    },
    sync,
    choose(choice: BranchChoice) {
      if (!active) return;
      const { groups, key, identified } = active;
      picked = { key, choice };
      if (identified && session.getSnapshot().snapshot?.head.kind === "branch" && (choice.kind === "ref" || choice.kind === "auto")) {
        session.setBranchBase(key, choice.kind === "ref" ? choice.name : null);
      }
      sync(groups);
    },
    retry() {
      if (!active || !state.failure || !state.target) return;
      // The visible range owns this target too. Retrying only the count
      // must not replace the search cursor on the next session notification.
      const { scope, version } = active;
      const { target } = state;
      publish({ ...state, loading: true, failure: undefined });
      if (state.target === target) void read(scope, version, target);
    },
    dispose() {
      disposed = true;
      active = undefined;
      picked = undefined;
      state = empty;
      listeners.clear();
    },
  };
}
