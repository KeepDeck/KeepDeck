import { useEffect, useRef, useState } from "react";
import { ChevronDownIcon, ChevronIcon, GitBranchIcon, PlusIcon } from "@keepdeck/ui-kit/icons";
import type { IntentOutcome } from "../../domain/lifecycle";
import type { WorkspaceRef } from "../../domain/workspaceInstance";
import {
  WORKSPACES_WORDS,
  folderAddView,
  folderGitLocation,
  type FolderAddState,
  type FolderGitInfo,
  type FolderTeamView,
  type projectFolderGroups,
} from "../../presentation/workspacesWindowView";
import { WORKTREE_WORDS } from "../../presentation/worktreeTableView";
import { Button } from "../../ui/Button";
import { isBehindModalLayer } from "../../ui/inertBackground";

type Groups = ReturnType<typeof projectFolderGroups>;
export type ProjectFolderRow = Groups["folders"][number];
type OpenFolderDialog = (folder: ProjectFolderRow, opener: HTMLButtonElement) => void;
type InspectRepo = (path: string) => Promise<FolderGitInfo>;

export function ProjectFolderAdd({
  workspace,
  pickFolder,
  onAddFolder,
}: {
  workspace: WorkspaceRef;
  pickFolder(title: string): Promise<string | null>;
  onAddFolder(workspace: WorkspaceRef, path: string): Promise<IntentOutcome>;
}) {
  const [state, setState] = useState<FolderAddState>({ kind: "idle" });
  const addButton = useRef<HTMLButtonElement>(null);
  const busy = useRef(false);
  const view = folderAddView(state);

  async function add() {
    const opener = addButton.current;
    if (!opener || busy.current) return;
    const target = { id: workspace.id, instance: workspace.instance };
    busy.current = true;
    setState({ kind: "picking" });
    let submitted = false;
    try {
      const path = await pickFolder(WORKSPACES_WORDS.chooseFolder);
      // Leaving this project unmounts the control, even on a trip back to it.
      if (addButton.current !== opener) return;
      if (path === null) {
        setState({ kind: "idle" });
        return;
      }

      submitted = true;
      setState({ kind: "adding" });
      const outcome = await onAddFolder(target, path);
      if (addButton.current === opener) setState({ kind: "answered", outcome });
    } catch {
      if (addButton.current === opener) setState({ kind: submitted ? "addFailed" : "pickerFailed" });
    } finally {
      busy.current = false;
      if (addButton.current === opener && document.activeElement === document.body && !isBehindModalLayer(opener)) {
        opener.focus({ preventScroll: true });
      }
    }
  }

  return (
    <>
      <button
        ref={addButton}
        type="button"
        className="workspaces__sec-act workspaces__folder-add kd-btn kd-btn--sm kd-btn--primary"
        aria-disabled={view.pending}
        onClick={() => void add()}
      >
        <PlusIcon />
        {WORKSPACES_WORDS.addFolder}
      </button>
      {view.status && <span className="settings__hint workspaces__folder-feedback" role="status">{view.status}</span>}
      {view.refusal && (
        <span className="settings__hint settings__hint--warn workspaces__folder-feedback" role="alert">
          {view.refusal}
        </span>
      )}
    </>
  );
}

export function ProjectFolderGroups({
  groups,
  inspectRepo,
  onOpenTeam,
  onSavedSessions,
  onNewTeam,
  onChange,
  onRemove,
}: {
  groups: Groups;
  inspectRepo: InspectRepo;
  onOpenTeam: ((teamId: string) => void) | null;
  onSavedSessions: OpenFolderDialog;
  onNewTeam: OpenFolderDialog | null;
  onChange: OpenFolderDialog | null;
  onRemove: OpenFolderDialog | null;
}) {
  return (
    <div className="workspaces__folder-groups">
      {groups.folders.map((folder) => (
        <FolderGroup
          key={JSON.stringify([folder.id, folder.path])}
          folder={folder}
          inspectRepo={inspectRepo}
          onOpenTeam={onOpenTeam}
          onSavedSessions={onSavedSessions}
          onNewTeam={onNewTeam}
          onChange={onChange}
          onRemove={onRemove}
        />
      ))}
      {groups.other.length > 0 && (
        <details className="workspaces__folder-group" open>
          <summary className="workspaces__folder-summary">{WORKSPACES_WORDS.otherTeams}</summary>
          <FolderTeams teams={groups.other} onOpenTeam={onOpenTeam} />
        </details>
      )}
    </div>
  );
}

function FolderGroup({
  folder,
  inspectRepo,
  onOpenTeam,
  onSavedSessions,
  onNewTeam,
  onChange,
  onRemove,
}: {
  folder: ProjectFolderRow;
  inspectRepo: InspectRepo;
  onOpenTeam: ((teamId: string) => void) | null;
  onSavedSessions: OpenFolderDialog;
  onNewTeam: OpenFolderDialog | null;
  onChange: OpenFolderDialog | null;
  onRemove: OpenFolderDialog | null;
}) {
  const [repo, setRepo] = useState<FolderGitInfo | null>(null);
  const [expanded, setExpanded] = useState(true);
  useEffect(() => {
    let current = true;
    void inspectRepo(folder.path).then(
      (info) => { if (current) setRepo(info); },
      () => { if (current) setRepo(null); },
    );
    return () => { current = false; };
  }, [folder.path, inspectRepo]);
  const branch = folderGitLocation(repo);
  const heading = (
    <span className="workspaces__folder-info">
      <span className="workspaces__folder-name">
        <strong>{folder.name}</strong>
        {branch && <Branch name={branch} />}
        <span className="workspaces__count">{folder.count}</span>
      </span>
      <span className="workspaces__path" title={folder.path}>{folder.path}</span>
    </span>
  );
  const hasTeams = folder.teams.length > 0;
  return (
    <div className="workspaces__folder-group">
      <div className="workspaces__folder-header">
        <button
          type="button"
          className="workspaces__folder-heading"
          aria-expanded={expanded}
          onClick={() => setExpanded(!expanded)}
        >
          <ChevronDownIcon />
          {heading}
        </button>
        {(onNewTeam || onChange || onRemove) && (
          <div className="workspaces__folder-actions">
            {onNewTeam && (
              <Button
                variant="ghost"
                size="sm"
                label={WORKTREE_WORDS.newTeamLabel(folder.path)}
                onClick={(event) => onNewTeam(folder, event.currentTarget)}
              >
                {WORKTREE_WORDS.newTeam}
              </Button>
            )}
            {onChange && (
              <Button
                variant="ghost"
                size="sm"
                label={WORKSPACES_WORDS.changeFolderLabel(folder.path)}
                onClick={(event) => onChange(folder, event.currentTarget)}
              >
                {WORKSPACES_WORDS.changeFolder}
              </Button>
            )}
            {onRemove && (
              <Button
                variant="ghost"
                size="sm"
                label={WORKSPACES_WORDS.removeFolderLabel(folder.path)}
                onClick={(event) => onRemove(folder, event.currentTarget)}
              >
                {WORKSPACES_WORDS.removeFolder}
              </Button>
            )}
          </div>
        )}
      </div>
      {hasTeams && expanded && <FolderTeams teams={folder.teams} onOpenTeam={onOpenTeam} />}
      {expanded && (
        <div className="workspaces__folder-sessions">
          <Button
            variant="ghost"
            size="sm"
            label={WORKSPACES_WORDS.savedSessionsLabel(folder.path)}
            onClick={(event) => onSavedSessions(folder, event.currentTarget)}
          >
            {WORKSPACES_WORDS.savedSessions}
            <ChevronIcon />
          </Button>
        </div>
      )}
    </div>
  );
}

function FolderTeams({ teams, onOpenTeam }: {
  teams: readonly FolderTeamView[];
  onOpenTeam: ((teamId: string) => void) | null;
}) {
  return (
    <ul className="workspaces__folder-teams">
      {teams.map((team) => (
        <li key={team.id} className="workspaces__folder-team">
          <span className="workspaces__folder-info">
            <span className="workspaces__folder-name">
              {onOpenTeam ? (
                <Button
                  variant="ghost"
                  size="sm"
                  label={WORKSPACES_WORDS.openTeam(team.name)}
                  onClick={() => onOpenTeam(team.id)}
                >
                  {team.name}
                </Button>
              ) : <strong>{team.name}</strong>}
              {team.branch && <Branch name={team.branch} />}
            </span>
            <span className="workspaces__path" title={team.path}>{team.path}</span>
          </span>
          <span className="workspaces__count">{team.agents}</span>
        </li>
      ))}
    </ul>
  );
}

function Branch({ name }: { name: string }) {
  return (
    <span className="worktrees__branch" title={name}>
      <GitBranchIcon />
      <span className="worktrees__branch-name">{name}</span>
    </span>
  );
}
