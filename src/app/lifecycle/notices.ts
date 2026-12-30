/**
 * The notices' owner for the lifecycle machine's commands: what a cleanup
 * could not do, said once in the notification center. A notice asked again
 * after a restart replaces the one it left rather than stacking a second.
 */
import type { Outcome } from "../../ipc/generated/lifecycle/Outcome";
import { worktreeNotDeletedNotice, worktreeRecoveryNotice } from "../../presentation/closeWords";
import { ownerRefused, type CommandOwner } from "../lifecycleSnapshot";
import type { NotificationCenter } from "../notificationCenter";

const DONE: Outcome = { kind: "applied", revision: null };

export function createNoticesOwner(center: Pick<NotificationCenter, "notify">): CommandOwner {
  return {
    carry({ cmd, id }) {
      if (cmd.kind !== "worktreeNotDeleted" && cmd.kind !== "worktreeRecovery") {
        return Promise.resolve(ownerRefused({ kind: "wrongOwner", command: cmd.kind }));
      }
      const notice = cmd.kind === "worktreeRecovery"
        ? { ...worktreeRecoveryNotice(cmd.path, cmd.partial), tag: `worktree-recovery:${id.op}:${cmd.path}` }
        : { ...worktreeNotDeletedNotice(cmd.path, cmd.reason), tag: `worktree-not-deleted:${cmd.path}` };
      center.notify({
        ...notice,
        severity: "warning",
        source: { type: "app" },
      });
      return Promise.resolve(DONE);
    },
  };
}
