import { TerminalAction, TerminalCaption } from "@keepdeck/ui-kit/TerminalCaption";
import { CloseIcon, RefreshIcon, StopFillIcon } from "@keepdeck/ui-kit/icons";
import { shortPath } from "@keepdeck/ui-kit/paths";
import { FOLDER_GONE } from "./RunCommandRow";
import { logOf, sessionNote, type RunSession } from "../domain";
import { useRunRuntime } from "../runtime";

interface RunLogHeaderProps {
  session: RunSession;
  expanded: boolean;
  ready: boolean;
  /** The project still has the folder it ran in. */
  attached: boolean;
  toggle(): void;
  restart(): void;
  hide(): void;
}

export function RunLogHeader({ session, expanded, toggle, ready, attached, restart, hide }: RunLogHeaderProps) {
  const { manager } = useRunRuntime();
  const note = sessionNote(session) || "running";
  return (
    <TerminalCaption
      name={session.name}
      detail={session.branch ?? shortPath(session.worktree)}
      status={note}
      title={`${session.name} · ${session.command} · ${session.worktree} · ${note}`}
      expanded={expanded}
      expandLabel="Expand log"
      toggle={toggle}
    >
      {ready && (
        <TerminalAction
          title={attached ? "Restart" : FOLDER_GONE}
          label={`Restart ${session.name}`}
          disabled={!attached}
          onClick={restart}
        >
          <RefreshIcon />
        </TerminalAction>
      )}
      {session.status.kind === "running" && (
        <TerminalAction title="Stop" label={`Stop ${session.name}`} onClick={() => manager.stopRun(session.id)}>
          <StopFillIcon />
        </TerminalAction>
      )}
      <TerminalAction title="Hide the log" onClick={hide}><CloseIcon /></TerminalAction>
    </TerminalCaption>
  );
}

/** The terminal stays readable after exit. Showing a live log must leave
 * the keyboard with the person editing a command or using another pane. */
export function RunLog({ session, interactive }: { session: RunSession; interactive: boolean }) {
  const { TerminalView } = useRunRuntime().ctx.ui;
  const log = logOf(session);
  return (
    <div className="run__log">
      {log.kind === "terminal" && (
        <TerminalView
          terminal={log.terminal}
          input={interactive && session.status.kind === "running"}
          autoFocus={false}
          cwd={session.worktree}
        />
      )}
      {log.kind === "failed" && <div className="run__logfail kd-selectable">{log.text}</div>}
    </div>
  );
}
