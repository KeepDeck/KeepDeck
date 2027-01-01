import { useSyncExternalStore } from "react";
import type { ViewInstance, VisibleView } from "@keepdeck/plugin-api";
import { Dropdown } from "@keepdeck/ui-kit/Dropdown";
import { createRunModel, type RunModel, type RunSnapshot } from "../runView";
import { sameWorkspace, type RunSession } from "../domain";
import { RunRuntimeContext, useRunRuntime, type RunRuntime } from "../runtime";
import { RunCommands } from "./RunCommands";
import { RunLog, RunLogHeader } from "./RunLog";
import { RunOpenIn } from "./RunOpenIn";
import { usePresets } from "./usePresets";
import { useRunSessions } from "./useRunSessions";

export function createRunView(initial: VisibleView, runtime: RunRuntime): ViewInstance {
  const model = createRunModel(initial);
  return {
    Component() {
      const snapshot = useSyncExternalStore(model.subscribe, model.getSnapshot, model.getSnapshot);
      // A batched hide and return needs a fresh terminal attachment too.
      return snapshot && (
        <RunRuntimeContext.Provider value={runtime}>
          <RunTab key={snapshot.visit} model={model} snapshot={snapshot} />
        </RunRuntimeContext.Provider>
      );
    },
    update: model.update,
    dispose: model.dispose,
  };
}

function RunTab({ model, snapshot }: { model: RunModel; snapshot: RunSnapshot }) {
  const { workspace, targets, target, draft, picked, logOpen, interactive } = snapshot;
  const { manager } = useRunRuntime();
  const [presets, savePresets, ready] = usePresets(workspace);
  const sessions = useRunSessions().filter((session) => sameWorkspace(session.workspace, workspace));
  const shown = !logOpen ? undefined
    : sessions.find((session) => session.id === picked) ?? sessions[sessions.length - 1];
  const attached = (session: RunSession) => targets.some(({ value }) => value === session.place);
  const expanded = !!shown && snapshot.expanded;

  return (
    <div className="run" inert={!interactive}>
      {/* Keep the draft, list position and terminal view across expansion. */}
      <div className="run__config" hidden={expanded}>
        <span className="form__label">Run in</span>
        <Dropdown className="run__target" options={targets} value={target?.value ?? ""} onChange={model.setTarget} ariaLabel="Run in" />
        {target === undefined ? (
          <div className="run__empty">
            <span className="run__empty-title">{targets.length ? "Choose a folder to run commands in" : "Start a team to run commands in its folder"}</span>
          </div>
        ) : (
          <>
            <RunOpenIn workspace={workspace} target={target.cwd} />
            <RunCommands
              workspace={workspace}
              target={target}
              attached={attached}
              presets={presets}
              savePresets={savePresets}
              sessions={sessions}
              shownId={shown?.id}
              model={model}
              draft={draft}
              ready={ready}
            />
          </>
        )}
      </div>
      {shown && (
        <div className="run__logbox">
          <RunLogHeader
            session={shown}
            expanded={expanded}
            toggle={model.toggleExpanded}
            ready={ready}
            attached={attached(shown)}
            restart={() => void manager.restartRun(shown.id, presets.find((p) => p.id === shown.presetId))}
            hide={model.hideLog}
          />
          <RunLog key={shown.id} session={shown} interactive={interactive} />
        </div>
      )}
    </div>
  );
}
