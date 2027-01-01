import type { ProjectPlace, WorkspaceSnapshot } from "@keepdeck/plugin-api";
import { Button, Dropdown, noAutoCorrect } from "@keepdeck/ui-kit";
import { useState } from "react";
import type { Session, SessionState } from "./session";
import { gitName } from "./names";
import { remoteRefusals } from "./activity";
import "./repositorySetup.css";

function feedback(status: SessionState["setupStatus"]) {
  switch (status) {
    case "init": return "Creating the repository…";
    case "clone": return "Cloning into private storage before installing files…";
    case "cancelling": return "Cancellation requested. Waiting for Git to finish…";
    case "remoteCancelled": return "Cancelled before installation. The folder was left unchanged.";
    case "busy": return "The folder is busy. No files were installed. Reopen it when the other operation finishes.";
    case "branchReserved": return "A workspace or team has reserved this location. No files were installed.";
    case "worktreeDestination": return "Existing files were kept. Clone requires an empty folder. Check for an existing .git entry.";
    case "remoteUrl": return "Use a public HTTPS URL without credentials, query parameters or fragments.";
    case "cloneEntryLimit": case "clonePathLimit": case "cloneListingLimit": return remoteRefusals[status];
    case "remoteTooLarge": return "Clone exceeds the size limit or available disk space. No files were installed.";
    case "remoteTimeout": return "Git timed out. Check the connection and reopen the folder.";
    case "remoteFailed": return "Git could not prepare the repository. Check the source and available disk space.";
    case "changed": case "revoked": return "Folder access changed. Check the folder before opening it again.";
    case "partial": return "Installation was interrupted. Some files may already be present. Inspect the folder before reopening it.";
    default: return "Could not confirm the result. Inspect the folder before reopening it.";
  }
}

export function RepositorySetup({ workspace, folders = [], selectedPath, teamId, cwd, status, session }: {
  workspace: WorkspaceSnapshot;
  folders?: readonly ProjectPlace[];
  selectedPath?: string;
  teamId?: string;
  cwd: string;
  status: SessionState["setupStatus"];
  session: Pick<Session, "setup" | "select" | "openFolder" | "cancelSetup">;
}) {
  // A project's only folder is the project itself.
  const places = folders.filter(folder => folder.cwd !== workspace.cwd);
  const opened = places.find(folder => folder.cwd === selectedPath)?.id ?? teamId ?? "";
  const [picked, setPicked] = useState(opened);
  const [url, setUrl] = useState("");
  const [intent, choose] = useState<"init" | "clone">();
  const selected = picked === opened;
  const folder = places.find(({ id }) => id === picked);
  const path = folder ? folder.cwd : picked ? workspace.teams.find(t => t.id === picked)?.cwd : workspace.cwd;
  const busy = status === "init" || status === "clone" || status === "cancelling";
  return <section className="kdg-setup" aria-label="Repository setup">
    <strong>Open a repository</strong>
    <div className="kdg-setup-row">
      <Dropdown ariaLabel="Assigned folder" className="kdg-setup-folder" size="sm" disabled={busy}
        value={path ? picked : "Folder unavailable"}
        options={[
          ...(workspace.cwd ? [{ value: "", label: workspace.name }] : []),
          ...workspace.teams.filter(team => team.cwd).map(team => ({ value: team.id, label: team.name })),
          ...places.map(({ id, cwd }) => ({ value: id, label: cwd })),
        ]}
        onChange={id => {
          if (id === picked) return;
          setPicked(id);
          choose(undefined);
          setUrl("");
        }} />
      <Button size="sm" disabled={busy || !path} onClick={() => folder ? session.openFolder(folder.id) : session.select(picked || undefined)}>Open</Button>
    </div>
    <bdi className="kd-selectable">{path ? gitName(path) : "This folder is no longer available."}</bdi>
    <p>Opening a nested folder only shows changes inside it. Add other folders through Workspaces.</p>
    {status && <p role="status">
      <bdi dir="ltr" className="kd-selectable">{gitName(cwd)}</bdi> · {feedback(status)}
    </p>}
    {busy && status !== "cancelling" && <Button size="sm" onClick={session.cancelSetup}>Cancel</Button>}
    {!status && selected && path && <>
      <strong>No Git repository here</strong>
      <div className="kdg-setup-row">
        <Button size="sm" onClick={() => choose("init")}>Init</Button>
        <Button size="sm" onClick={() => choose("clone")}>Clone</Button>
      </div>
      {intent === "init" && <p>Create an empty repository here. Existing files stay untracked.</p>}
      {intent === "clone" && <>
        <label>Public HTTPS repository
          <input {...noAutoCorrect} type="url" value={url} placeholder="https://example.org/team/project.git"
            onChange={event => setUrl(event.currentTarget.value)} />
        </label>
        <p>Clone requires an empty folder. Git will connect without credentials or redirects.</p>
      </>}
      {intent && <button className="kd-btn kd-btn--sm kd-btn--primary" type="button" data-git-setup={intent}
        disabled={intent === "clone" && !url.trim()} onClick={event => {
          void session.setup(intent === "init" ? { kind: "init" } : { kind: "clone", url: url.trim() }, event.nativeEvent);
        }}>{intent === "init" ? "Initialize here" : "Clone here"}</button>}
    </>}
  </section>;
}
