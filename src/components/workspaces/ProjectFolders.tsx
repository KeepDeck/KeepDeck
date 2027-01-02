import { useEffect, useLayoutEffect, useRef, useState, type ReactNode, type Ref, type RefObject } from "react";
import { ChevronDownIcon, ChevronIcon, GitBranchIcon, PlusIcon } from "@keepdeck/ui-kit/icons";
import type { IntentOutcome } from "../../domain/lifecycle";
import { sameDirectory, type ProjectFolder } from "../../domain/deck";
import type { WorkspaceRef } from "../../domain/workspaceInstance";
import {
  WORKSPACES_WORDS,
  folderAddView,
  folderGitLocation,
  type ChosenFolderView,
  type FolderAddState,
  type FolderGitInfo,
  type FolderTeamView,
  type projectFolderGroups,
} from "../../presentation/workspacesWindowView";
import { WORKTREE_WORDS } from "../../presentation/worktreeTableView";
import { Button } from "../../ui/Button";
import { Tooltip } from "../../ui/Tooltip";
import { isBehindModalLayer } from "../../ui/inertBackground";

type Groups = ReturnType<typeof projectFolderGroups>;
export type ProjectFolderRow = Groups["folders"][number];
type OpenFolderDialog = (folder: ProjectFolderRow, opener: HTMLButtonElement) => void;
/** The "Change working directory…" buttons on the page, by team. */
export type TeamDoors = Map<string, HTMLButtonElement>;
type InspectRepo = (path: string) => Promise<FolderGitInfo>;

/** One addition at a time, from the picker to the answer. The button and the
 * chosen folder's place in the list both show it. */
export function useProjectFolderAdd(
  workspace: WorkspaceRef & { folders: readonly ProjectFolder[] },
  pickFolder: (title: string) => Promise<string | null>,
  onAddFolder: (workspace: WorkspaceRef, path: string) => Promise<IntentOutcome>,
) {
  const [state, setState] = useState<FolderAddState>({ kind: "idle" });
  const button = useRef<HTMLButtonElement>(null);
  const busy = useRef(false);
  // The list can change while the picker or the save is out.
  const folders = useRef(workspace.folders);
  folders.current = workspace.folders;
  const listed = (path: string) => folders.current.some((folder) => sameDirectory(folder.path, path));

  async function add() {
    const opener = button.current;
    if (!opener || busy.current) return;
    const target = { id: workspace.id, instance: workspace.instance };
    busy.current = true;
    setState({ kind: "picking" });
    let sent: string | null = null;
    try {
      const path = await pickFolder(WORKSPACES_WORDS.chooseFolder);
      // Leaving this project unmounts the control, even on a trip back to it.
      if (button.current !== opener) return;
      if (path === null) {
        setState({ kind: "idle" });
        return;
      }

      sent = path;
      setState({ kind: "adding", path });
      const outcome = await onAddFolder(target, path);
      if (button.current === opener) setState({ kind: "answered", path, listed: listed(path), outcome });
    } catch {
      if (button.current === opener) {
        setState(sent === null ? { kind: "pickerFailed" } : { kind: "addFailed", path: sent, listed: listed(sent) });
      }
    } finally {
      busy.current = false;
      if (button.current === opener && document.activeElement === document.body && !isBehindModalLayer(opener)) {
        opener.focus({ preventScroll: true });
      }
    }
  }

  return { button, add: () => void add(), view: folderAddView(state, workspace.folders) };
}

export function ProjectFolderAdd({ buttonRef, view, onAdd }: {
  buttonRef: Ref<HTMLButtonElement>;
  view: ReturnType<typeof folderAddView>;
  onAdd(): void;
}) {
  return (
    <>
      <button
        ref={buttonRef}
        type="button"
        className="workspaces__sec-act workspaces__folder-add kd-btn kd-btn--sm kd-btn--primary"
        aria-disabled={view.pending}
        onClick={onAdd}
      >
        <PlusIcon />
        {WORKSPACES_WORDS.addFolder}
      </button>
      {view.refusal && (
        <span className="settings__hint settings__hint--warn workspaces__folder-feedback" role="alert">
          {view.refusal}
        </span>
      )}
    </>
  );
}

/** What a listed folder's row says of the addition, at the end of its path's
 * line. Beside the heading button, which can hold nothing of its own to focus. */
function RowVerdict({ folder }: { folder: ChosenFolderView }) {
  return folder.refusal ? (
    // A line of a tip wraps; a bare tip would cut the sentence.
    <Tooltip
      key="refusal"
      className="workspaces__row-verdict workspaces__row-verdict--refused"
      tip={<span className="kd-tip__line">{folder.refusal}</span>}
      focusable
    >
      <RowWords folder={folder} />
      <span className="kd-sr" role="alert">{folder.refusal}</span>
    </Tooltip>
  ) : (
    <span key="status" className="workspaces__row-verdict">
      <RowWords folder={folder} />
      <span className="kd-sr" role="status">{folder.status}</span>
    </span>
  );
}

function RowWords({ folder }: { folder: ChosenFolderView }) {
  return (
    <span aria-hidden>
      {folder.refusal && "! "}
      {folder.brief}
    </span>
  );
}

function ChosenFolder({ folder }: { folder: ChosenFolderView }) {
  return (
    <div className="workspaces__folder-group workspaces__folder-group--chosen">
      <div className="workspaces__folder-header">
        <span className="workspaces__folder-heading">
          <span className="workspaces__folder-info">
            <span className="workspaces__folder-name">
              <strong>{folder.name}</strong>
            </span>
            <span className="workspaces__path" title={folder.path}>{folder.path}</span>
          </span>
        </span>
      </div>
      {/* Where a listed folder's last row stands, so it is as tall. */}
      <div className="workspaces__folder-sessions">
        <AddVerdict folder={folder} />
      </div>
    </div>
  );
}

/** Dressed as the button it shares a row with, and no button. */
function AddVerdict({ folder }: { folder: ChosenFolderView }) {
  return folder.refusal ? (
    <span key="refusal" className="workspaces__folder-verdict workspaces__folder-verdict--refused kd-btn kd-btn--ghost kd-btn--sm" role="alert">
      {folder.refusal}
    </span>
  ) : (
    <span key="status" className="workspaces__folder-verdict kd-btn kd-btn--ghost kd-btn--sm" role="status">
      {folder.status}
    </span>
  );
}

export function ProjectFolderGroups({
  groups,
  chosen,
  inspectRepo,
  collapsed,
  onToggle,
  teamDoors,
  onChangeDirectory,
  onOpenTeam,
  onSavedSessions,
  onNewTeam,
  onChange,
  onRemove,
}: {
  groups: Groups;
  /** A folder being added, or refused. */
  chosen: ChosenFolderView | null;
  inspectRepo: InspectRepo;
  /** The folders whose teams are folded away, by id. */
  collapsed: ReadonlySet<string>;
  onToggle(folderId: string): void;
  teamDoors: TeamDoors;
  onChangeDirectory: ((teamId: string) => void) | null;
  onOpenTeam: ((teamId: string) => void) | null;
  onSavedSessions: OpenFolderDialog;
  onNewTeam: OpenFolderDialog | null;
  onChange: OpenFolderDialog | null;
  onRemove: OpenFolderDialog | null;
}) {
  // A team can move to another folder's list while its button has the keyboard.
  const moved = useRef<string | null>(null);
  useLayoutEffect(() => {
    const door = moved.current === null ? undefined : teamDoors.get(moved.current);
    moved.current = null;
    if (door && !isBehindModalLayer(door)) door.focus();
  });
  const renderTeams = (teams: readonly FolderTeamView[]) => (
    <FolderTeams
      teams={teams}
      doors={teamDoors}
      moved={moved}
      onChangeDirectory={onChangeDirectory}
      onOpenTeam={onOpenTeam}
    />
  );
  return (
    <div className="workspaces__folder-groups">
      {groups.folders.map((folder) => (
        <FolderGroup
          key={JSON.stringify([folder.id, folder.path])}
          folder={folder}
          inspectRepo={inspectRepo}
          expanded={!collapsed.has(folder.id)}
          onToggle={() => onToggle(folder.id)}
          renderTeams={renderTeams}
          chosen={chosen?.folderId === folder.id ? chosen : null}
          onSavedSessions={onSavedSessions}
          onNewTeam={onNewTeam}
          onChange={onChange}
          onRemove={onRemove}
        />
      ))}
      {chosen && chosen.folderId === null && <ChosenFolder folder={chosen} />}
      {groups.other.length > 0 && (
        <details className="workspaces__folder-group" open>
          <summary className="workspaces__folder-summary">{WORKSPACES_WORDS.otherTeams}</summary>
          {renderTeams(groups.other)}
        </details>
      )}
    </div>
  );
}

function FolderGroup({
  folder,
  inspectRepo,
  expanded,
  onToggle,
  renderTeams,
  chosen,
  onSavedSessions,
  onNewTeam,
  onChange,
  onRemove,
}: {
  /** This folder's own path, chosen again or just added. */
  chosen: ChosenFolderView | null;
  folder: ProjectFolderRow;
  inspectRepo: InspectRepo;
  expanded: boolean;
  onToggle(): void;
  renderTeams(teams: readonly FolderTeamView[]): ReactNode;
  onSavedSessions: OpenFolderDialog;
  onNewTeam: OpenFolderDialog | null;
  onChange: OpenFolderDialog | null;
  onRemove: OpenFolderDialog | null;
}) {
  const [repo, setRepo] = useState<FolderGitInfo | null>(null);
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
      <span className="workspaces__path-line">
        <span className="workspaces__path" title={folder.path}>{folder.path}</span>
        {/* Holds the verdict's room, so that the path ends before it. */}
        {chosen && (
          <span className="workspaces__row-room" aria-hidden><RowWords folder={chosen} /></span>
        )}
      </span>
    </span>
  );
  const hasTeams = folder.teams.length > 0;
  return (
    <div className="workspaces__folder-group">
      <div className="workspaces__folder-header">
        <div className="workspaces__folder-lead">
          <button
            type="button"
            className="workspaces__folder-heading"
            aria-expanded={expanded}
            onClick={onToggle}
          >
            <ChevronDownIcon />
            {heading}
          </button>
          {chosen && <RowVerdict folder={chosen} />}
        </div>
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
      {hasTeams && expanded && renderTeams(folder.teams)}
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

function FolderTeams({ teams, doors, moved, onChangeDirectory, onOpenTeam }: {
  teams: readonly FolderTeamView[];
  doors: TeamDoors;
  moved: RefObject<string | null>;
  onChangeDirectory: ((teamId: string) => void) | null;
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
          {onChangeDirectory && (
            <TeamDirectoryButton team={team} doors={doors} moved={moved} onPress={onChangeDirectory} />
          )}
        </li>
      ))}
    </ul>
  );
}

function TeamDirectoryButton({ team, doors, moved, onPress }: {
  team: FolderTeamView;
  doors: TeamDoors;
  moved: RefObject<string | null>;
  onPress(teamId: string): void;
}) {
  const button = useRef<HTMLButtonElement>(null);
  const { id } = team;
  useLayoutEffect(() => {
    const node = button.current;
    if (!node) return;
    doors.set(id, node);
    return () => {
      // Still in the document here, so the keyboard is still on it.
      if (document.activeElement === node) moved.current = id;
      if (doors.get(id) === node) doors.delete(id);
    };
  }, [doors, moved, id]);
  return (
    <Button
      ref={button}
      className="workspaces__team-directory"
      variant="ghost"
      size="sm"
      label={WORKSPACES_WORDS.changeTeamDirectoryLabel(team.name)}
      onClick={() => onPress(id)}
    >
      {WORKSPACES_WORDS.changeTeamDirectory}
    </Button>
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
