import { useState } from "react";
import type { DockTabProps } from "@keepdeck/plugin-api";
import { Dropdown } from "@keepdeck/ui-kit/Dropdown";
import { useTerminalTarget } from "@keepdeck/ui-kit/useRootSelection";
import { sameWorkspace } from "../domain";
import { useRunRuntime } from "../runtime";
import { RunCommands } from "./RunCommands";
import { RunLog, RunLogHeader } from "./RunLog";
import { RunOpenIn } from "./RunOpenIn";
import { usePresets } from "./usePresets";
import { useRunSessions } from "./useRunSessions";

export function RunTab(props: DockTabProps) {
  return <WorkspaceRuns key={props.workspace.instance} {...props} />;
}

function WorkspaceRuns({ workspace, selectedPaneId }: DockTabProps) {
  const { manager } = useRunRuntime();
  const { targets, target, setTarget } = useTerminalTarget(workspace, selectedPaneId);
  const [presets, savePresets] = usePresets(workspace);
  const sessions = useRunSessions().filter((session) => sameWorkspace(session.workspace, workspace));
  const [picked, setPicked] = useState<string | null>(null);
  const [layout, setLayout] = useState<"split" | "expanded" | "hidden">("split");
  const shown = layout === "hidden" ? undefined
    : sessions.find((session) => session.id === picked) ?? sessions[sessions.length - 1];
  const expanded = !!shown && layout === "expanded";

  function pick(id: string) {
    setPicked(id);
    setLayout("split");
  }

  return (
    <div className="run">
      {/* Keep the draft, list position and terminal view across expansion. */}
      <div className="run__config" hidden={expanded}>
        <span className="form__label">Run in</span>
        <Dropdown className="run__target" options={targets} value={target} onChange={setTarget} ariaLabel="Run in" />
        <RunOpenIn workspace={workspace} target={target} />
        <RunCommands
          workspace={workspace}
          target={target}
          presets={presets}
          savePresets={savePresets}
          sessions={sessions}
          shownId={shown?.id}
          pick={pick}
        />
      </div>
      {shown && (
        <div className="run__logbox">
          <RunLogHeader
            session={shown}
            expanded={expanded}
            toggle={() => setLayout(expanded ? "split" : "expanded")}
            restart={() => void manager.restartRun(shown.id, presets.find((p) => p.id === shown.presetId))}
            hide={() => setLayout("hidden")}
          />
          <RunLog key={shown.id} session={shown} />
        </div>
      )}
    </div>
  );
}
