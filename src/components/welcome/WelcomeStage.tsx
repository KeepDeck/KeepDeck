import { useLayoutEffect, useRef } from "react";
import type { AgentInfo } from "../../domain/agents";
import type { ProjectCreate, ProjectSave } from "../../app/useProjectCreation";
import type { WelcomeFlow } from "../../app/useWelcomeFlow";
import { welcomeView } from "../../presentation/welcomeView";
import { isBehindModalLayer } from "../../ui/inertBackground";
import { useWallClock } from "../../ui/useWallClock";
import { ProjectForm } from "../project/ProjectForm";
import { useRecentFolders } from "../../app/useRecentFolders";
import { WelcomeScreen } from "./WelcomeScreen";

/**
 * The stage while there is no project: the welcome screen and the
 * project form. Wiring only: the steps
 * are `welcomeFlow`'s, the words `welcomeView`'s, the folders the session
 * index's.
 */
export function WelcomeStage({
  flow,
  agents,
  onCreate,
  save,
}: {
  flow: WelcomeFlow;
  agents: readonly AgentInfo[];
  onCreate: ProjectCreate;
  save: ProjectSave;
}) {
  const { home, folders } = useRecentFolders();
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
      <ProjectForm
        key={step.dir ?? undefined}
        confirm={step.dir === null ? undefined : { dir: step.dir, onBack: flow.back }}
        onCancel={cancelNewProject}
        focusName
        onCreate={onCreate}
        save={save}
        onCreated={flow.reset}
      />
    );
  }
  return (
    <WelcomeScreen
      view={welcomeView({ folders, home, showAll, agents, now })}
      newProject={newProject}
      onNewProject={flow.startProject}
      onChoose={flow.choose}
      onShowAll={flow.showAll}
    />
  );
}
