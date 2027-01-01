/** Where a new team starts: what [`placeView`] says to show, and the
 * person's choices handed back. */
import { Combobox } from "@keepdeck/ui-kit/Combobox";
import { GitBranchIcon } from "@keepdeck/ui-kit/icons";
import { Segmented } from "@keepdeck/ui-kit/Segmented";
import { PLACE_WORDS, type PlaceKind, type PlaceRow, type TeamPlace } from "../../presentation/newTeamPlace";
import { Dropdown } from "../../ui/Dropdown";
import { SuggestedInput } from "../../ui/SuggestedInput";
import type { NewTeamPlace } from "./useNewTeamPlace";
import "./NewTeamPlaceField.css";

const KINDS: readonly PlaceKind[] = ["main", "existing", "new"];

/** A worktree picked before the form opened may be far down its list. */
const reveal = (row: HTMLButtonElement | null) => row?.scrollIntoView({ block: "nearest" });

export function NewTeamPlaceField({ place }: { place: NewTeamPlace }) {
  const { view } = place;
  const { tree } = view;
  return (
    <div className="team-place">
      {view.folders && (
        <>
          <span className="form__label">{PLACE_WORDS.folder}</span>
          <Dropdown
            className="team-place__folder"
            ariaLabel={PLACE_WORDS.folder}
            options={view.folders.map(({ id, name, path }) => ({
              value: id,
              current: name,
              label: (
                <span className="team-place__option">
                  {name}
                  <span className="team-place__option-path">{path}</span>
                </span>
              ),
            }))}
            // With none picked the control shows its value as it is.
            value={view.folderId ?? PLACE_WORDS.selectFolder}
            onChange={place.selectFolder}
          />
        </>
      )}
      {view.status && (
        <p className={view.status.alert ? "team-place__error" : "team-place__note"} role={view.status.alert ? "alert" : "status"}>
          {view.status.text}
        </p>
      )}
      {(view.kinds || view.main) && <span className="form__label">{PLACE_WORDS.startIn}</span>}
      {view.kinds && (
        <Segmented
          ariaLabel={PLACE_WORDS.startIn}
          options={KINDS.map((kind) => ({ value: kind, label: PLACE_WORDS.kinds[kind] }))}
          value={view.kind}
          onChange={place.setKind}
        />
      )}
      {view.main && <div className="team-place__row"><PlaceSummary row={view.main} /></div>}
      {view.trees && view.trees.rows.length > 0 && (
        <div className="team-place__trees" role="group" aria-label={PLACE_WORDS.kinds.existing}>
          {view.trees.rows.map((row) => (
            <button
              type="button"
              key={row.path}
              ref={row.picked ? reveal : undefined}
              className="team-place__row team-place__row--choice"
              aria-pressed={row.picked}
              disabled={!row.available}
              onClick={() => row.tree && place.pickTree(row.tree)}
            >
              <PlaceSummary row={row} />
            </button>
          ))}
        </div>
      )}
      {view.trees?.note && <p className="team-place__note" role="status">{view.trees.note}</p>}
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

/** Where the team's new sessions start now, above the choice of another. */
export function CurrentPlace({ now }: { now: TeamPlace }) {
  return (
    <div className="team-place__current">
      <span className="form__label">{PLACE_WORDS.current}</span>
      <div className="team-place__row"><PlaceSummary row={{ ...now, holders: null }} /></div>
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

function PlaceSummary({ row }: { row: Pick<PlaceRow, "path" | "branch" | "holders"> }) {
  return (
    <>
      <span className="team-place__where">
        <bdi dir="ltr" className="team-place__where-path">{row.path}</bdi>
        {row.holders && <span className="team-place__holders">{row.holders}</span>}
      </span>
      {row.branch && (
        <span className="team-place__branch">
          <GitBranchIcon />
          {row.branch}
        </span>
      )}
    </>
  );
}
