import type { ProjectRef } from "@keepdeck/plugin-api";
import { Button } from "@keepdeck/ui-kit/Button";
import { Dropdown } from "@keepdeck/ui-kit/Dropdown";
import { openInTitle, resolveOpenApp } from "../domain";
import { useOpenApp } from "./useOpenApp";
import { useOpenApps } from "./useOpenApps";

export function RunOpenIn({ project, target }: { project: ProjectRef; target: string }) {
  const apps = useOpenApps();
  const { pick, setPick, open } = useOpenApp(project);
  const app = resolveOpenApp(pick, apps);
  if (!app) return null;
  return (
    <>
      <span className="form__label">Open in</span>
      <div className="run__open">
        <Dropdown
          className="run__open-app"
          options={apps.map((value) => ({ value, label: value }))}
          value={app}
          onChange={setPick}
          ariaLabel="Open in"
        />
        <Button size="sm" className="run__open-go" onClick={() => open(target, app)} title={openInTitle(target, app)}>
          Open
        </Button>
      </div>
    </>
  );
}
