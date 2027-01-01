import { useEffect, useId, useLayoutEffect, useRef, useState } from "react";
import { baseName } from "../../domain/deck";
import { PROJECT_FOLDERS_FIELD_WORDS } from "../../presentation/workspaceForm";
import { CloseIcon, GitBranchIcon, PlusIcon } from "../../ui/icons";
import "./ProjectFoldersField.css";

type FolderInfo = { isRepo: boolean; branch: string | null };

interface ProjectFoldersFieldProps {
  paths: readonly string[];
  onChange(paths: string[]): void;
  pickFolder(title: string): Promise<string | null>;
  inspectDir(path: string): Promise<FolderInfo>;
}

export function ProjectFoldersField({
  paths,
  onChange,
  pickFolder,
  inspectDir,
}: ProjectFoldersFieldProps) {
  const labelId = useId();
  const hintId = useId();
  const addButton = useRef<HTMLButtonElement>(null);
  const latestDraft = useRef({ paths, onChange });
  const [picking, setPicking] = useState(false);
  const [pickerFailed, setPickerFailed] = useState(false);
  const hasFolders = paths.length > 0;

  useLayoutEffect(() => {
    latestDraft.current = { paths, onChange };
  }, [paths, onChange]);

  async function addFolder() {
    if (picking) return;
    const opener = addButton.current;
    setPicking(true);
    setPickerFailed(false);
    let selected: string | null;
    try {
      selected = await pickFolder("Choose a project folder");
    } catch {
      if (addButton.current === opener) setPickerFailed(true);
      return;
    } finally {
      if (addButton.current === opener) setPicking(false);
    }

    // The form can go away or the draft can change while the picker is open.
    if (addButton.current !== opener || selected === null) return;
    const draft = latestDraft.current;
    if (!draft.paths.includes(selected)) {
      draft.onChange([...draft.paths, selected]);
    }
  }

  function removeFolder(path: string) {
    // Keep keyboard focus in the field when the focused row disappears.
    addButton.current?.focus();
    onChange(paths.filter((selected) => selected !== path));
  }

  return (
    <div
      className="project-folders"
      role="group"
      aria-labelledby={labelId}
      aria-describedby={hintId}
    >
      <span className="form__label" id={labelId}>{PROJECT_FOLDERS_FIELD_WORDS.label}</span>
      <button
        ref={addButton}
        type="button"
        className={hasFolders
          ? "project-folders__add kd-btn kd-btn--secondary kd-btn--sm"
          : "project-folders__add project-folders__add--empty form__dir-btn"}
        aria-disabled={picking}
        onClick={addFolder}
      >
        {hasFolders ? <PlusIcon /> : <FolderIcon />}
        Add folder…
      </button>
      {hasFolders && (
        <ul className="project-folders__list" role="list">
          {paths.map((path) => (
            <ProjectFolderRow
              key={path}
              path={path}
              inspectDir={inspectDir}
              onRemove={removeFolder}
            />
          ))}
        </ul>
      )}
      <p className="project-folders__hint" id={hintId}>
        {hasFolders ? PROJECT_FOLDERS_FIELD_WORDS.hint : PROJECT_FOLDERS_FIELD_WORDS.emptyHint}
      </p>
      {pickerFailed && (
        <p className="project-folders__error" role="alert">
          Could not open the folder picker. Try again.
        </p>
      )}
    </div>
  );
}

function ProjectFolderRow({
  path,
  inspectDir,
  onRemove,
}: {
  path: string;
  inspectDir: ProjectFoldersFieldProps["inspectDir"];
  onRemove(path: string): void;
}) {
  const name = baseName(path) || path;
  const [info, setInfo] = useState<FolderInfo | "unavailable" | null>(null);

  useEffect(() => {
    let current = true;
    void inspectDir(path).then(
      (result) => {
        if (current) setInfo(result);
      },
      () => {
        if (current) setInfo("unavailable");
      },
    );
    return () => { current = false; };
  }, [path, inspectDir]);

  return (
    <li className="project-folders__row">
      <FolderIcon />
      <div>
        <div className="project-folders__summary">
          <strong>{name}</strong>
          <span className="project-folders__badge">
            {info && info !== "unavailable" && info.isRepo && <GitBranchIcon />}
            {folderStatus(info)}
          </span>
        </div>
        <div className="project-folders__path">{path}</div>
      </div>
      <button
        type="button"
        className="project-folders__remove ui-close"
        aria-label={`Remove ${path}`}
        title={`Remove ${name}`}
        onClick={() => onRemove(path)}
      >
        <CloseIcon />
      </button>
    </li>
  );
}

function folderStatus(info: FolderInfo | "unavailable" | null): string {
  if (info === null) return "Checking…";
  if (info === "unavailable") return "Git status unavailable";
  if (!info.isRepo) return "Folder";
  return info.branch ?? "Git repository";
}

function FolderIcon() {
  return (
    <svg
      aria-hidden="true"
      viewBox="0 0 24 24"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.5"
      strokeLinecap="round"
      strokeLinejoin="round"
    >
      <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z" />
    </svg>
  );
}
