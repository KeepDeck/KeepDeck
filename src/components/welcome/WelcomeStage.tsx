import { useLayoutEffect, useRef } from "react";
import type { AgentInfo } from "../../domain/agents";
import type { WorkspaceCreate, WorkspaceSave } from "../../app/useWorkspaceCreation";
import type { WelcomeFlow } from "../../app/useWelcomeFlow";
import { welcomeView } from "../../presentation/welcomeView";
import { isBehindModalLayer } from "../../ui/inertBackground";
import { useWallClock } from "../../ui/useWallClock";
import { WorkspaceForm } from "../workspace/WorkspaceForm";
import { useRecentProjects } from "../../app/useRecentProjects";
import { WelcomeScreen } from "./WelcomeScreen";

/**
 * The stage while there is no workspace: the welcome screen and the
 * project form. Wiring only: the steps
 * are `welcomeFlow`'s, the words `welcomeView`'s, the projects the session
 * index's.
 */
export function WelcomeStage({
  flow,
  agents,
  onCreate,
  save,
  pickFolder,
  inspectDir,
}: {
  flow: WelcomeFlow;
  agents: readonly AgentInfo[];
  onCreate: WorkspaceCreate;
  save: WorkspaceSave;
  pickFolder(title: string): Promise<string | null>;
  inspectDir(path: string): Promise<{ isRepo: boolean; branch: string | null }>;
}) {
  const { home, projects } = useRecentProjects();
  const now = useWallClock(0, true);
  const { step, showAll } = flow.state;
  const newProject = useRef<HTMLButtonElement>(null);
  const returnToNewProject = useRef(false);
  useLayoutEffect(() => {
    const button = newProject.current;
    if (step.kind === "choose" && returnToNewProject.current && button) {
      returnToNewProject.current = false;
      if (!isBehindModalLayer(button)) button.focus({ preventScroll: true });
    }
  }, [step.kind]);

  function cancelNewProject() {
    returnToNewProject.current = true;
    flow.back();
  }

  if (step.kind === "confirm") {
    return (
      <WorkspaceForm
        key={step.dir ?? undefined}
        confirm={step.dir === null ? undefined : { dir: step.dir, onBack: flow.back }}
        onCancel={cancelNewProject}
        focusName
        onCreate={onCreate}
        save={save}
        onCreated={flow.reset}
        pickFolder={pickFolder}
        inspectDir={inspectDir}
      />
    );
  }
  return (
    <WelcomeScreen
      view={welcomeView({ projects, home, showAll, agents, now })}
      newProject={newProject}
      onNewProject={flow.startProject}
      onChoose={flow.choose}
      onShowAll={flow.showAll}
    />
  );
}
