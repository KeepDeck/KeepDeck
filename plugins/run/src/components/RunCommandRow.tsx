import type { ReactNode } from "react";
import { PlayFillIcon, PlayIcon, StopFillIcon } from "@keepdeck/ui-kit/icons";
import { metaBad, sessionNote, type RunSession } from "../domain";
import { useRunRuntime } from "../runtime";

export const FOLDER_GONE = "The project no longer has this folder. Choose a folder in “Run in” to run it again.";

interface RunCommandRowProps {
  session?: RunSession;
  name: string;
  location?: string;
  title: string;
  shownId?: string;
  pick(id: string): void;
  /** Absent once the project no longer has the folder it ran in. */
  run?(): void;
  children: ReactNode;
}

export function RunCommandRow({ session, name, location, title, shownId, pick, run, children }: RunCommandRowProps) {
  const active = session && session.id === shownId;
  return (
    <div
      className={`run__cmd${location ? " run__cmd--child" : ""}${active ? " run__cmd--active" : ""}`}
      onClick={session ? () => pick(session.id) : undefined}
    >
      <RunControl session={session} name={location ? `${name} (${location})` : name} run={run} />
      <span className="run__cmd-name" title={title}>{location ?? name}</span>
      <span className="run__cmd-acts" onClick={(event) => event.stopPropagation()}>{children}</span>
      <span className={`run__cmd-meta${metaBad(session) ? " run__cmd-meta--bad" : ""}`}>
        {sessionNote(session)}
      </span>
    </div>
  );
}

/** Stop stays visible alongside the running indicator. For an idle or
 * finished command, Run takes the place of its indicator on hover. */
function RunControl({ session, name, run }: Pick<RunCommandRowProps, "session" | "name" | "run">) {
  const { manager } = useRunRuntime();
  if (session?.status.kind === "stopping") {
    return <span className="run__g"><span className="run__dot run__dot--stopping" /></span>;
  }
  const live = session?.status.kind === "running";
  const action = live ? "Stop" : session ? "Run again" : "Run";
  const dot = live ? "running" : session?.status.kind === "exited" && session.status.code === 0 ? "exited" : "failed";
  return (
    <span className={`run__g run__g--${live ? "live" : "actable"}`}>
      {session
        ? <span className={`run__g-rest run__dot run__dot--${dot}`} />
        : <span className="run__g-rest run__g-idle"><PlayIcon /></span>}
      <button
        type="button"
        className="run__g-act"
        title={live || run ? action : FOLDER_GONE}
        disabled={!live && !run}
        aria-label={`${action}: ${name}`}
        onClick={(event) => {
          event.stopPropagation();
          if (live) manager.stopRun(session.id);
          else run?.();
        }}
      >
        {live ? <StopFillIcon /> : <PlayFillIcon />}
      </button>
    </span>
  );
}
