import type { GitOperations, GitResult, WorkspaceRef } from "@keepdeck/plugin-api";
import type { GitFailure } from "../../ipc/generated/gitOperations/GitFailure";
import type { GitTarget } from "../../ipc/generated/gitOperations/GitTarget";
import { gitOperations } from "../../ipc/gitOperations";
import type { DeckStore } from "../deckStore";

type Roots = DeckStore["workspaceRoots"];
type Selection = {
  target: GitTarget;
  scope?: string;
  reading?: boolean;
  waiting?: boolean;
  failure?: GitFailure;
};

function failure(error: unknown): { ok: false; error: GitFailure } {
  switch (error) {
    case "revoked":
    case "changed":
    case "notCheckout":
    case "busy":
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

    async function query<T extends string | { scope: string }>(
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
        if (typeof value !== "string") selection.scope = value.scope;
        return { ok: true, value };
      } catch (error) {
        // The native service cancels a concurrent wait with the same cause
        // as a failed snapshot. IPC can deliver either reply first.
        if (!current(selection)) return failure(selection.failure ?? "revoked");
        const result = failure(error);
        if (result.error !== "busy") {
          selection.failure = result.error;
          selected = undefined;
          retireOwner();
        }
        return result;
      }
    }

    // Keep each request single-flight through IPC delivery as well as native execution.
    async function read<T extends string | { scope: string }>(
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
