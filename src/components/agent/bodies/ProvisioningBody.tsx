/**
 * The card a pane wears while the worktree behind it is being created.
 *
 * A status card instead of a terminal, and the reason is not cosmetic:
 * mounting a terminal now would spawn the agent into somebody else's
 * directory.
 */
import type { TeamProvisioning } from "../../../domain/deck";
import { provisioningFailureText } from "../../../presentation/lifecycleWords";
import { LaunchSpinner } from "../../../ui/LaunchSpinner";

export function ProvisioningBody({
  provisioning,
  onRetry,
}: {
  provisioning: TeamProvisioning;
  onRetry?: () => void;
}) {
  if (provisioning.error) {
    const reason = provisioningFailureText(provisioning.error);
    return (
      <div className="pane__card" role="alert">
        <span className="pane__exit-title">Worktree failed</span>
        <span
          className="pane__exit-sub pane__card-path"
          title={reason}
        >
          {reason}
        </span>
        {onRetry && (
          <button type="button" className="pane__card-action" onClick={onRetry}>
            Retry
          </button>
        )}
      </div>
    );
  }
  return (
    <div className="pane__card" role="status">
      <LaunchSpinner />
      <span className="pane__exit-title">Creating worktree…</span>
      <ProvisionLocation provisioning={provisioning} />
    </div>
  );
}

/** The creating card's location line: "branch · path". The path is always
 * known; the branch may not be (auto-named on the Rust side at create time). */
function ProvisionLocation({
  provisioning,
}: {
  provisioning: TeamProvisioning;
}) {
  const location = [provisioning.intent.branch, provisioning.intent.path]
    .filter(Boolean)
    .join(" · ");
  if (!location) return null;
  return (
    <span className="pane__exit-sub pane__card-path" title={location}>
      {location}
    </span>
  );
}
