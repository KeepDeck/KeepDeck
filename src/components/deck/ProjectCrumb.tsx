import { useEffect, useRef } from "react";
import { MenuButton } from "../../ui/MenuButton";
import { RenameInput } from "../../ui/RenameInput";
import { useInlineRename } from "../../ui/useInlineRename";
import {
  PROJECT_WORDS,
  projectMenuView,
  type ProjectCrumbView,
} from "../../presentation/projectCrumbView";
import { projectMenuActions } from "../project/projectMenuActions";


/**
 * The first crumb of the bar: the project on screen — the strip's marks
 * say only its initials — and the one menu that acts on it: rename, move
 * up or down the column (the keyboard's way to do what dragging a mark
 * does), archive, close. Inside a team the name is also the way back up to
 * the project's team cards, as a breadcrumb's parent is.
 */
export function ProjectCrumb({
  view: project,
  onRename,
  onMove,
  onArchive,
  onSettings,
  onClose,
  onUp,
  renameAsked,
  onRenameAsked,
}: ProjectCrumbView) {
  const rename = useInlineRename((_key, name, from) => onRename(name, from));
  const { name } = project;
  // A rename asked for from a mark's menu lands here, where the name is —
  // once per ask: on the ask arriving, never again while it stands (that
  // would reset what is being typed), and the ask is taken back.
  const { start } = rename;
  const askSeen = useRef(false);
  useEffect(() => {
    if (renameAsked && !askSeen.current) {
      start(project.id, name);
      onRenameAsked();
    }
    askSeen.current = renameAsked;
  }, [renameAsked, start, project.id, name, onRenameAsked]);
  const actions = projectMenuActions(projectMenuView(project, "crumb"), {
    rename: () => rename.start(project.id, name),
    move: onMove,
    settings: onSettings,
    archive: onArchive,
    close: onClose,
  });
  return (
    <span className="deck__project-crumb">
      {rename.editing === project.id ? (
        <RenameInput rename={rename} className="deck__crumb-rename" label={PROJECT_WORDS.renameField} />
      ) : onUp ? (
        <button
          type="button"
          className="deck__project-crumb-name deck__project-crumb-name--up"
          onClick={onUp}
          aria-label={PROJECT_WORDS.up(name)}
          title={PROJECT_WORDS.up(name)}
        >
          {name}
        </button>
      ) : (
        // At the cards the name is only a name, so a double-click renames it
        // as it does a team card's; inside a team it is a link, and a
        // double-click would first leave the team.
        <span
          className="deck__project-crumb-name"
          title={name}
          onDoubleClick={() => rename.start(project.id, name)}
        >
          {name}
        </span>
      )}
      <MenuButton
        variant="ghost"
        size="sm"
        className="deck__project-crumb-menu"
        actions={actions}
        ariaLabel={PROJECT_WORDS.menu(name)}
      />
    </span>
  );
}
