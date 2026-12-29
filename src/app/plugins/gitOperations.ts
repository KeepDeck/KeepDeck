import type { GitGraphPage, GitTreePage, GitNotice, GitOperations, GitResult, GitScope, GitSnapshot, WorkspaceRef } from "@keepdeck/plugin-api";
import type { GitFailure } from "../../ipc/generated/gitOperations/GitFailure";
import type { GitGraphRequest } from "../../ipc/generated/gitOperations/GitGraphRequest";
import type { GitTarget } from "../../ipc/generated/gitOperations/GitTarget";
import { gitOperations } from "../../ipc/gitOperations";
import type { DeckStore } from "../deckStore";

type Roots = DeckStore["workspaceRoots"];
type Walk = { attempt: number; next?: string };
type Selection = {
  target: GitTarget;
  scope?: string;
  reading?: boolean;
  waiting?: boolean;
  failure?: GitFailure;
  graphVersion?: string | null;
  history?: Walk;
  tree?: Walk;
};

function failure(error: unknown): { ok: false; error: GitFailure } {
  switch (error) {
    case "revoked":
    case "changed":
    case "notCheckout":
    case "busy":
    case "stale":
    case "unavailable":
      return { ok: false, error: error satisfies GitFailure };
    default:
      return { ok: false, error: "unavailable" };
  }
}

/** Copy only the host's assignment stamps. A team must be attached at
 * the time of selection, even if the workspace itself is still open. */
function targetOf(roots: Roots, ref: WorkspaceRef, teamId?: string): GitTarget | null {
  const { id: workspace, instance } = ref;
  const root = roots().get(workspace);
  if (!root || root.instance !== instance) return null;
  let team = null;
  if (teamId !== undefined) {
    if (typeof teamId !== "string" || !Object.prototype.hasOwnProperty.call(root.teams, teamId)) return null;
    team = { id: teamId, assignedAt: root.teams[teamId].assignedAt };
  }
  return { workspace, instance, assignedAt: root.assignedAt, team };
}

/** One queue per host. Only ownership changes are serialized. A slow
 * discovery must never hold up revocation or the next selection. */
export function createGitOperations(roots: Roots, ipc = gitOperations) {
  let tail = Promise.resolve();
  let retiring: string | undefined;
  function enqueue<T>(job: () => Promise<T>): Promise<T> {
    const result = tail.then(job);
    tail = result.then(() => {}, () => {});
    return result;
  }

  // Retain a failed release for retry before allowing another bind.
  async function release() {
    if (retiring === undefined) return;
    await ipc.revoke(retiring);
    retiring = undefined;
  }

  return (active: () => boolean) => {
    let owner: string | undefined;
    let selected: Selection | undefined;
    // Rust can receive concurrent invocations out of order.
    let sequence = 0;
    const attempts = { history: 0, tree: 0 };
    let revoked = false;

    function current(selection: Selection) {
      if (revoked || !active() || selected !== selection) return false;
      const { target } = selection;
      const now = targetOf(roots, { id: target.workspace, instance: target.instance }, target.team?.id);
      return now?.assignedAt === target.assignedAt && now.team?.assignedAt === target.team?.assignedAt;
    }

    function retireOwner() {
      // Read the key inside the queue so this also retires a pending bind.
      void enqueue(async () => {
        if (owner === undefined) return;
        retiring = owner;
        owner = undefined;
        sequence = 0;
        await release();
      });
    }

    function invalidate(selection: Selection, cause: GitFailure) {
      selection.failure = cause;
      selected = undefined;
      retireOwner();
    }

    async function query<T extends GitNotice | GitScope | GitSnapshot>(
      selection: Selection, execute: (key: string) => Promise<T>,
    ): Promise<GitResult<T>> {
      if (!current(selection)) return failure("revoked");
      try {
        // Even a bound owner may already be queued for retirement.
        const key = await enqueue(async () => {
          await release();
          if (!current(selection)) return undefined;
          owner ??= await ipc.bind();
          return owner;
        });
        if (!key || !current(selection)) return failure("revoked");
        const value = await execute(key);
        if (!current(selection)) return failure("revoked");
        if (typeof value === "object") {
          selection.scope = value.scope;
          if ("repository" in value) {
            const version = value.repository?.graphVersion ?? null;
            if (version !== selection.graphVersion) {
              selection.history = undefined;
              selection.tree = undefined;
            }
            selection.graphVersion = version;
          } else if (value.extent === "folder") selection.graphVersion = null;
        }
        return { ok: true, value };
      } catch (error) {
        // A failed snapshot can revoke a graph request before the snapshot
        // or wait arrives. Preserve the native cause for both pending reads.
        if (!current(selection)) {
          if (selection.failure === "revoked" && error === "unavailable") return failure(error);
          return failure(selection.failure ?? "revoked");
        }
        const result = failure(error);
        if (result.error !== "busy") invalidate(selection, result.error);
        return result;
      }
    }

    // Keep each request single-flight through IPC delivery as well as native execution.
    async function read<T extends GitNotice | GitSnapshot>(
      scope: string,
      flag: "reading" | "waiting",
      action: (key: string, scope: string) => Promise<T>,
    ): Promise<GitResult<T>> {
      const selection = selected;
      if (!selection || typeof scope !== "string" || selection.scope !== scope) return failure("revoked");
      if (selection[flag]) return failure("busy");
      selection[flag] = true;
      try {
        return await query(selection, (key) => action(key, scope));
      } finally {
        selection[flag] = false;
      }
    }

    async function page<T extends GitGraphPage | GitTreePage>(
      stream: "history" | "tree",
      scope: string,
      version: string,
      next: string | undefined,
      execute: (key: string, scope: string, request: GitGraphRequest) => Promise<T>,
    ): Promise<GitResult<T>> {
      const selection = selected;
      if (!owner || !selection || !current(selection) || typeof scope !== "string" || selection.scope !== scope) {
        return failure("revoked");
      }
      if (selection.graphVersion === null) return failure("notCheckout");
      if (typeof version !== "string" || selection.graphVersion !== version) return failure("stale");
      // A restart can overtake a page in either direction across IPC, even
      // with the same HEAD and refs. Consume the continuation before sending.
      const walk: Walk | undefined = next === undefined ? { attempt: ++attempts[stream] } : selection[stream];
      if (!walk || walk.next !== next) return failure("stale");
      walk.next = undefined;
      selection[stream] = walk;
      try {
        const value = await execute(owner, scope, { attempt: walk.attempt, version, next: next ?? null });
        if (!current(selection)) return failure("revoked");
        if (selection[stream] !== walk || value.scope !== scope || value.version !== version) return failure("stale");
        walk.next = value.next ?? undefined;
        return { ok: true, value };
      } catch (error) {
        // A page-only "unavailable" permits retrying on the same scope.
        // A failed snapshot has already retired that scope.
        if (!current(selection)) return failure(selection.failure === "changed" ? "changed" : "revoked");
        if (selection[stream] !== walk) return failure("stale");
        selection[stream] = undefined;
        const result = failure(error);
        if (result.error === "revoked" || result.error === "changed") invalidate(selection, result.error);
        return result;
      }
    }

    const service: GitOperations = {
      async discover(workspace, teamId) {
        if (revoked || !active()) return failure("revoked");
        selected = undefined;
        const target = targetOf(roots, workspace, teamId);
        if (!target) {
          retireOwner();
          return failure("revoked");
        }
        selected = { target };
        return query(selected, (key) => ipc.discover(key, target, ++sequence));
      },
      snapshot: (scope) => read(scope, "reading", ipc.snapshot),
      graph: (scope, version, next) => page("history", scope, version, next, ipc.graph),
      tree: (scope, version, directory, next) => page("tree", scope, version, next,
        (key, selectedScope, request) => ipc.tree(key, selectedScope, request, directory)),
      waitForChange: (scope) => read(scope, "waiting", ipc.wait),
      close(scope) {
        if (!selected || typeof scope !== "string" || selected.scope !== scope) return;
        selected = undefined;
        retireOwner();
      },
    };

    return {
      service,
      revoke() {
        if (revoked) return;
        revoked = true;
        selected = undefined;
        retireOwner();
      },
    };
  };
}
