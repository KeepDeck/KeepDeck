/** Where a team starts: what [`placeView`] says to show, and the person's
 * choices handed back. */
import { Combobox } from "@keepdeck/ui-kit/Combobox";
import { GitBranchIcon } from "@keepdeck/ui-kit/icons";
import { PLACE_WORDS, type PlaceNote, type PlaceRow, type TeamPlace } from "../../presentation/newTeamPlace";
import { Dropdown } from "../../ui/Dropdown";
import { SuggestedInput } from "../../ui/SuggestedInput";
import type { NewTeamPlace } from "./useNewTeamPlace";
import "./NewTeamPlaceField.css";

/** A directory picked before the form opened may be far down the list. */
const reveal = (row: HTMLButtonElement | null) => row?.scrollIntoView({ block: "nearest" });

export function NewTeamPlaceField({ place }: { place: NewTeamPlace }) {
  const { view } = place;
  const { tree } = view;
  const choice = (row: PlaceRow) => (
    <button
      type="button"
      key={row.key}
      ref={row.picked ? reveal : undefined}
      className={`team-place__row team-place__row--choice${row.of === null ? "" : " team-place__row--tree"}`}
      aria-pressed={row.picked}
      disabled={!row.available}
      onClick={() => row.pick && place.pick(row.pick)}
    >
      <PlaceSummary row={row} />
    </button>
  );
  return (
    <div className="team-place">
      <span className="form__label">{PLACE_WORDS.directory}</span>
      {view.groups.length > 0 && (
        <div className="team-place__list" role="group" aria-label={PLACE_WORDS.directory}>
          {view.groups.map(({ folder, trees, note }) => (
            <div className="team-place__group" key={folder.key}>
              {choice(folder)}
              {/* Outside the button, whose content is not a live region. */}
              {folder.worktrees?.reading && (
                <span className="team-place__reading" role="status">{folder.worktrees.reading}</span>
              )}
              {trees.map(choice)}
              {note && <Note note={note} />}
            </div>
          ))}
        </div>
      )}
      {view.note && <Note note={view.note} />}
      <div className="team-place__acts">
        <button type="button" className="form__dir-btn" onClick={() => void place.chooseFolder()}>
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
          <span className="form__label">{PLACE_WORDS.path}</span>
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
          {tree.checking && <p className="team-place__note" role="status">{PLACE_WORDS.checking}</p>}
          {[tree.branchError, tree.baseError, tree.placeError].map((error) => error && (
            <p className="team-place__error" role="alert" key={error}>{error}</p>
          ))}
        </>
      )}
    </div>
  );
}

function Note({ note }: { note: PlaceNote }) {
  return (
    <p className={note.alert ? "team-place__error" : "team-place__note"} role={note.alert ? "alert" : "status"}>
      {note.text}
    </p>
  );
}

/** Where the team's new sessions start now, above the choice of another. */
export function CurrentPlace({ now }: { now: TeamPlace }) {
  return (
    <div className="team-place__current">
      <span className="form__label">{PLACE_WORDS.current}</span>
      <div className="team-place__row"><PlaceSummary row={{ ...now, name: null, of: null, holders: null }} /></div>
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

function PlaceSummary({ row }: { row: Pick<PlaceRow, "path" | "of" | "branch" | "holders" | "worktrees"> & { name: string | null } }) {
  // The spinner takes the branch icon's box, and a repository with no branch
  // name keeps that box, so the row is laid out alike before and after.
  const mark = row.worktrees?.reading
    ? <span className="team-place__spinner" aria-hidden />
    : row.branch && <GitBranchIcon />;
  return (
    <>
      <span className="team-place__where">
        {row.name !== null && (
          <span>
            {row.name}
            {row.of && <span className="team-place__of"> · {row.of}</span>}
          </span>
        )}
        <bdi dir="ltr" className="team-place__where-path">{row.path}</bdi>
        {row.holders && <span className="team-place__holders">{row.holders}</span>}
      </span>
      {(row.branch || row.worktrees) && (
        <span className="team-place__branch">
          {mark || <span className="team-place__mark" />}
          {row.branch}
        </span>
      )}
    </>
  );
}
