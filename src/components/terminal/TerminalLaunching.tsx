import { useEffect, useState } from "react";
import { formatElapsed } from "../../domain/usage/format";
import { launchingView } from "../../presentation/terminal/paneTerminalView";
import { LaunchSpinner } from "../../ui/LaunchSpinner";

/**
 * The launch overlay over a terminal whose program has not printed yet:
 * opaque in the terminal's own background, so the empty grid never shows,
 * until the program paints its first frame. A continuation that is waiting
 * counts its wait from `startupSince`, says so once it is `startupSlow`, and
 * offers to fork the session it would resume.
 */
export function TerminalLaunching({
  startupSince,
  startupSlow = false,
  onForkStalled,
}: {
  startupSince?: number;
  startupSlow?: boolean;
  onForkStalled?: () => void;
}) {
  const view = launchingView(startupSlow);
  return (
    <div className="terminal-pane__launching" role="status" aria-label={view.status}>
      <LaunchSpinner />
      <span className="terminal-pane__launching-label">
        {view.label}
        {startupSince !== undefined && <ElapsedSeconds className="terminal-pane__launching-elapsed" since={startupSince} />}
      </span>
      {view.slow && (
        <>
          <span className="terminal-pane__launching-slow">{view.slow.notice}</span>
          <button type="button" className="terminal-pane__launching-fork" onClick={onForkStalled}>
            {view.slow.fork}
          </button>
        </>
      )}
    </div>
  );
}

/**
 * A wait, counted in place: "18s", then "1:04".
 *
 * The interval is mount-scoped and dies with the overlay, and the overlay is
 * already taken down by the launch signal — so there is no second listener for
 * the first byte and nothing to unsubscribe. It counts off a moment handed to
 * it, never one it picked itself: a terminal that remounts mid-wait would
 * otherwise start again from zero and say something untrue.
 */
function ElapsedSeconds({ since, className }: { since: number; className?: string }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const handle = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(handle);
  }, []);
  return <span className={className}>{formatElapsed(now - since)}</span>;
}
