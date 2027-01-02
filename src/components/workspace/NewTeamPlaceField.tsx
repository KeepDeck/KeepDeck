/** Where a team starts: what [`placeView`] says to show, and the person's
 * choices handed back. */
import type { Ref } from "react";
import { ButtonLabel } from "@keepdeck/ui-kit/Button";
import { Combobox } from "@keepdeck/ui-kit/Combobox";
import { GitBranchIcon } from "@keepdeck/ui-kit/icons";
import type { ProjectFolder } from "../../domain/deck";
import { PLACE_WORDS, type PlaceNote, type PlaceRow, type PlaceVerdict, type TeamPlace } from "../../presentation/newTeamPlace";
import { WORKSPACES_WORDS } from "../../presentation/workspacesWindowView";
import { Dropdown } from "../../ui/Dropdown";
import { RemoveButton } from "../../ui/RemoveButton";
import { SuggestedInput } from "../../ui/SuggestedInput";
import { Tooltip } from "../../ui/Tooltip";
import type { NewTeamPlace } from "./useNewTeamPlace";
import "./NewTeamPlaceField.css";

/** A directory picked before the form opened may be far down the list. */
const reveal = (row: HTMLButtonElement | null) => row?.scrollIntoView({ block: "nearest" });

/** Takes a folder out of the project from its row. `worktrees` are the ones
 * listed for it, which stay on disk. */
export type RemoveFolder = (folder: ProjectFolder, worktrees: readonly string[], opener: HTMLButtonElement) => void;

export function NewTeamPlaceField({ place, onRemoveFolder, chooseRef }: {
  place: NewTeamPlace;
  onRemoveFolder?: RemoveFolder | null;
  /** "Choose folder…", there whatever rows are. */
  chooseRef?: Ref<HTMLButtonElement>;
}) {
  const { view } = place;
  const { tree } = view;
  const choice = (row: PlaceRow) => (
    <>
      <button
        type="button"
        ref={row.picked ? reveal : undefined}
        className={`team-place__row team-place__row--choice${row.of === null ? "" : " team-place__row--tree"}${row.verdict ? ` team-place__row--${row.verdict.kind}` : ""}`}
        aria-pressed={row.picked}
        disabled={!row.available}
        onClick={() => row.pick && place.pick(row.pick)}
      >
        <PlaceSummary row={row} sizes={view.verdictSizes} />
      </button>
      {/* Beside the button, which can hold nothing of its own to focus. */}
      {row.verdict?.brief && (
        // A line of a tip wraps; a bare tip would cut the sentence.
        <Tooltip className="team-place__why" tip={<span className="kd-tip__line">{row.verdict.text}</span>} focusable>
          <Why brief={row.verdict.brief} />
        </Tooltip>
      )}
    </>
  );
  return (
    <div className="team-place">
      <span className="form__label">{PLACE_WORDS.directory}</span>
      {view.groups.length > 0 && (
        <div className="team-place__list" role="group" aria-label={PLACE_WORDS.directory}>
          {view.groups.map(({ folder, trees, note }) => {
            const verdict = [folder, ...trees].find((row) => row.verdict)?.verdict;
            return (
              <div className="team-place__group" key={folder.key}>
                {/* The cross stands beside the row, not in it: a press on it
                    picks nothing. */}
                <div className="team-place__entry">
                  {choice(folder)}
                  {onRemoveFolder && folder.removes && (
                    <RemoveButton
                      label={WORKSPACES_WORDS.removeFolderLabel(folder.path)}
                      onClick={(event) =>
                        folder.removes && onRemoveFolder(folder.removes, trees.map(({ path }) => path), event.currentTarget)
                      }
                    />
                  )}
                </div>
                {/* Outside the button, whose content is not a live region. */}
                {folder.reading && <Said words={folder.reading} />}
                {verdict && <Said words={verdict.text} />}
                {trees.map((row) => <div className="team-place__entry" key={row.key}>{choice(row)}</div>)}
                {note && <Note note={note} />}
              </div>
            );
          })}
        </div>
      )}
      {view.note && (view.groups.length > 0
        ? <Note note={view.note} />
        : <NoPlace note={view.note} sizes={view.verdictSizes} />)}
      <div className="team-place__acts">
        <button type="button" ref={chooseRef} className="form__dir-btn" onClick={() => void place.chooseFolder()}>
          {PLACE_WORDS.chooseFolder}
        </button>
        {view.repositories.length > 0 && (
          <button type="button" className="form__dir-btn" aria-pressed={view.making} onClick={place.createTree}>
            {PLACE_WORDS.createWorktree}
          </button>
        )}
      </div>
      {view.making && (
        <>
          <span className="form__label">{PLACE_WORDS.repository}</span>
          <Dropdown
            className="team-place__folder"
            ariaLabel={PLACE_WORDS.repository}
            options={view.repositories.map(({ id, name, path, current }) => ({
              value: id,
              current,
              label: (
                <span className="team-place__option">
                  {name}
                  <span className="team-place__option-path">{path}</span>
                </span>
              ),
            }))}
            // With none picked the control shows its value as it is.
            value={view.repositoryId ?? PLACE_WORDS.selectRepository}
            onChange={place.selectRepository}
          />
        </>
      )}
      {tree && (
        <>
          <div className="team-place__pair">
            <div>
              <span className="form__label">{PLACE_WORDS.branch}</span>
              <SuggestedInput
                value={tree.branch}
                suggestion={tree.suggestedBranch}
                onChange={place.setBranch}
                ariaLabel={PLACE_WORDS.branch}
                resetTitle={PLACE_WORDS.resetBranch}
              />
            </div>
            <div>
              <span className="form__label">{PLACE_WORDS.base}</span>
              <Combobox options={[...tree.branches]} value={tree.base} onChange={place.setBase} ariaLabel={PLACE_WORDS.base} />
            </div>
          </div>
          <span className="form__label team-place__labelled">
            {PLACE_WORDS.path}
            {tree.checking && <span className="team-place__spinner" aria-hidden />}
          </span>
          {tree.checking && <Said words={PLACE_WORDS.checking} />}
          <div className="form__path team-place__path">
            <SuggestedInput
              value={tree.path}
              suggestion={tree.suggestedPath}
              onChange={place.setPath}
              className="form__path-field"
              ariaLabel={PLACE_WORDS.path}
              resetTitle={PLACE_WORDS.resetPath}
            />
            <button type="button" className="form__dir-btn" onClick={() => void place.choosePath()}>
              {PLACE_WORDS.choose}
            </button>
          </div>
          {[tree.branchError, tree.baseError, tree.placeError].map((error) => error && (
            <p className="team-place__error" role="alert" key={error}>{error}</p>
          ))}
        </>
      )}
    </div>
  );
}

/** A status a spinner shows to the eye. */
function Said({ words }: { words: string }) {
  return <span className="team-place__reading" role="status">{words}</span>;
}

function Note({ note }: { note: PlaceNote }) {
  return (
    <p
      className={note.alert ? "team-place__error" : "team-place__note"}
      role={note.alert ? "alert" : "status"}
    >
      {note.text}
    </p>
  );
}

/** There is no row yet: its place is held at the height of a chosen folder's,
 * so the first choice moves nothing. */
function NoPlace({ note, sizes }: { note: PlaceNote; sizes: readonly string[] }) {
  return (
    <div className="team-place__row team-place__row--bare">
      <span className="team-place__where" aria-hidden>
        <span className="team-place__head">{"\u00a0"}</span>
        <span className="team-place__where-path">{"\u00a0"}</span>
        <Verdict sizes={sizes} />
      </span>
      <Note note={note} />
    </div>
  );
}

/** Where the team's new sessions start now, above the choice of another. */
export function CurrentPlace({ now }: { now: TeamPlace }) {
  return (
    <div className="team-place__current">
      <span className="form__label">{PLACE_WORDS.current}</span>
      <div className="team-place__row">
        <span className="team-place__where">
          <bdi dir="ltr" className="team-place__where-path">{now.path}</bdi>
        </span>
        {now.branch && <Branch name={now.branch} />}
      </div>
      {now.unconfirmed && <p className="team-place__note">{now.unconfirmed}</p>}
    </div>
  );
}

/** What the change does, and where the team's agents started. */
export function PlaceEffect({ now }: { now: TeamPlace }) {
  return (
    <div className="team-place__effect">
      <p className="team-place__note">{now.effect}</p>
      {now.starts.map((start) => <bdi dir="ltr" key={start} className="team-place__start">{start}</bdi>)}
    </div>
  );
}

/** The branch and the holders share the name's line, which is there from the
 * start, so what arrives later changes neither the row's height nor how its
 * path wraps. What is cut there is whole on hover and to a screen reader. */
function PlaceSummary({ row, sizes }: { row: PlaceRow; sizes: readonly string[] }) {
  const title = row.of ? `${row.name} · ${row.of}` : row.name;
  const { verdict } = row;
  // A listed row shows its check in the branch's box, and keeps its shape.
  const checking = verdict !== null && !verdict.card && verdict.kind === "checking";
  return (
    <span className="team-place__where">
      <span className="team-place__head">
        <span className="team-place__title" title={title}>
          {row.name}
          {row.of && <span className="team-place__of"> · {row.of}</span>}
        </span>
        {/* A listed row's refusal takes the line from who is there and on what:
            the name stays, and the row its height. */}
        {verdict?.brief ? (
          <span className="team-place__why-room" aria-hidden><Why brief={verdict.brief} /></span>
        ) : (
          <>
            {row.holders && <span className="team-place__holders" title={row.holders}>{row.holders}</span>}
            {(row.reading || row.branch || checking) && <Branch name={row.branch} reading={row.reading !== null || checking} />}
          </>
        )}
      </span>
      {/* A row made for the chooser is one height whatever its path's length. */}
      <bdi
        dir="ltr"
        className={`team-place__where-path${verdict?.card ? " team-place__where-path--line" : ""}`}
        title={row.path}
      >
        {row.path}
      </bdi>
      {verdict?.card && <Verdict verdict={verdict} sizes={sizes} />}
    </span>
  );
}

/** A listed row's refusal, and the room held for it. */
function Why({ brief }: { brief: string }) {
  return (
    <span className="team-place__why-text">
      <span aria-hidden>! </span>
      {brief}
    </span>
  );
}

/** The check's words, with room for every text it can say, so the row is as
 * tall as the tallest at any width. */
function Verdict({ verdict, sizes }: { verdict?: PlaceVerdict; sizes: readonly string[] }) {
  const kind = verdict?.kind;
  const text = verdict?.text ?? "";
  return (
    <span className={`team-place__verdict${kind === "refused" ? " team-place__verdict--refused" : ""}`}>
      {kind === "checking" && <span className="team-place__spinner" aria-hidden />}
      {text && kind !== "checking" && <span className="team-place__mark" aria-hidden>{kind === "ready" ? "✓" : "!"}</span>}
      <ButtonLabel text={text} alternatives={sizes} />
    </span>
  );
}

/** While the row is read a spinner stands in the branch icon's box. */
function Branch({ name, reading = false }: { name: string | null; reading?: boolean }) {
  return (
    <span className="team-place__branch">
      {reading ? <span className="team-place__spinner" aria-hidden /> : <GitBranchIcon />}
      <span className="team-place__name" title={name ?? undefined}>{name}</span>
    </span>
  );
}
