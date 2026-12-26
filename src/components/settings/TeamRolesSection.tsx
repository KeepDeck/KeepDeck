import { useEffect, useState } from "react";
import { useRoleCatalog, useRoleCatalogWrite, useRolePreview } from "../../app/useRoleCatalog";
import type { Role } from "../../ipc/generated/roles/Role";
import { NEW_ROLE_LABEL_HINT, roleAskedWords } from "../../presentation/roleCatalogWords";
import { grantsView } from "../../presentation/roleGrantsView";
import { offersSeveral, PLACE_FIXED_HINT, pickPlace, placeOptions, placeValue, previewWords, withSeveral } from "../../presentation/rolePlaceView";
import { draftOf, FRESH_DRAFT, ROLE_FORM_WORDS, roleChangeOf, roleEditorView, teamRolesView, type RoleDraft, type RoleSelection } from "../../presentation/teamRolesView";

import { noAutoCorrect } from "../../ui/inputProps";
import { HintList } from "./HintList";
import { RoleInstructionsPreview } from "./RoleInstructionsPreview";
import { Dropdown } from "@keepdeck/ui-kit/Dropdown";
import { errorMessage } from "@keepdeck/plugin-api";

/**
 * Team roles — the catalog behind the team dialog's picker and every
 * briefing, editable. A built-in role opens on its CURRENT texts (edits
 * included) and saves only texts; a role of the user's own carries where
 * its holders sit too, set at its creation and never moved. Every rule is the
 * catalog's, in Rust: this form sends what the person typed and says the
 * answer in the catalog's words — nothing here judges a role.
 */
export function TeamRolesSection() {
  const catalog = useRoleCatalog();
  const roleWrite = useRoleCatalogWrite();
  const [selected, setSelected] = useState<RoleSelection | null>(null);
  const [draft, setDraft] = useState<RoleDraft | null>(null);
  /** Whether the person has TYPED into the draft — the line between a seed
   * that follows a catalog that moved and words that are theirs. */
  const [dirty, setDirty] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  // Asked of the catalog while a new role is typed: what it would be.
  const preview = useRolePreview(selected?.kind === "create" && draft ? { label: draft.label, place: draft.place } : null);

  const open = (role: Role) => {
    setSelected({ kind: "edit", id: role.id });
    setDraft(draftOf(role));
    setDirty(false);
    setProblem(null);
  };
  const close = () => {
    setSelected(null);
    setDraft(null);
    setDirty(false);
    setProblem(null);
  };
  const edit = (patch: Partial<RoleDraft>) => {
    setDirty(true);
    setDraft((current) => (current ? { ...current, ...patch } : current));
  };

  // The catalog can change UNDER an open editor — another surface saving, a
  // file edited by hand. An UNTOUCHED draft follows it: saved, it would
  // overwrite texts the user never saw. A draft they typed into is theirs and
  // stays; a role gone underneath closes the editor.
  useEffect(() => {
    if (dirty || selected?.kind !== "edit" || !catalog) return;
    const role = catalog.roles.find((candidate) => candidate.id === selected.id);
    if (role) setDraft(draftOf(role));
    else close();
  }, [catalog, dirty, selected]);

  if (!catalog) return null;
  const view = teamRolesView(catalog);
  const selectedRole = selected?.kind === "edit" ? (catalog.roles.find((role) => role.id === selected.id) ?? null) : null;
  const editor = roleEditorView(selectedRole);
  const creating = selected?.kind === "create";
  const places = placeOptions(catalog);
  const previewLine = creating ? previewWords(preview) : null;
  const grants = draft === null ? null : grantsView(draft, selectedRole);

  /** Ask `change` of the catalog; the answer's words, if it was not done. */
  const ask = async (change: Parameters<typeof roleWrite.change>[0]): Promise<string | null> => {
    setBusy(true);
    try {
      return roleAskedWords(await roleWrite.change(change));
    } catch (e) {
      return errorMessage(e);
    } finally {
      setBusy(false);
    }
  };

  const submit = async () => {
    if (!draft || !selected || busy) return;
    const refused = await ask(roleChangeOf(selected, draft));
    if (refused) setProblem(refused);
    else close();
  };

  /** One verb for every gesture a file's removal means: a built-in's reset
   * to its shipped texts, a role of one's own removed, a file that briefs
   * nobody cleared away. */
  const removeFile = async (id: string) => {
    if (busy) return;
    const refused = await ask({ kind: "remove", id });
    if (refused) setProblem(refused);
    // Close only the editor this removal is ABOUT: an orphan's Delete beside
    // an open, unrelated draft must not discard that draft.
    else if (selected?.kind === "edit" && selected.id === id) close();
    else setProblem(null);
  };

  return (
    <>
      <span className="form__label">Team roles</span>
      <span className="settings__hint">{ROLE_FORM_WORDS.intro}</span>
      {/* Where to actually build a team. The gesture is in the workspace
          bar and nothing else announces it, so the page about roles is the
          one place guaranteed to be read by someone looking for it. */}
      <span className="settings__hint">{view.teamHint}</span>

      {/* The person reading this is the one who can fix the file. */}
      <HintList title="Problems with the stored role files:" lines={view.problems} />

      <ul className="roles__list">
        {view.rows.map(({ role, address, id, standing, note }) => (
          <li key={role.id}>
            <button
              type="button"
              className={`roles__row${
                selected?.kind === "edit" && selected.id === role.id
                  ? " roles__row--active"
                  : ""
              }`}
              onClick={() => open(role)}
            >
              <span className="roles__row-label">{role.label}</span>
              <span className="roles__row-address">{address}</span>
              {id && <span className="roles__row-id">{id}</span>}
              <span className="roles__row-standing">{standing}</span>
              {note && <span className="roles__row-note">{note}</span>}
            </button>
          </li>
        ))}
        {view.orphans.map((id) => (
          <li key={id} className="roles__orphan">
            <span className="roles__row-id">{id}</span>
            <span className="roles__row-note">unreadable — see above</span>
            <button
              type="button"
              className="form__cancel"
              disabled={busy || !view.writable}
              onClick={() => void removeFile(id)}
            >
              Delete
            </button>
          </li>
        ))}
      </ul>

      {problem && (
        // Rendered OUTSIDE the editor: an orphan's failed deletion has no
        // editor open, and an error set into hidden state is a button that
        // just did nothing.
        <p className="form__error roles__error" role="alert">
          ⚠ {problem}
        </p>
      )}

      {draft && selected ? (
        <div className="roles__editor">
          <span className="form__label">Label</span>
          <input
            {...noAutoCorrect}
            className="form__input"
            value={draft.label}
            onChange={(e) => edit({ label: e.target.value })}
            placeholder={creating ? ROLE_FORM_WORDS.labelExample : undefined}
            aria-label="Role label"
          />
          {creating && <span className="settings__hint">{NEW_ROLE_LABEL_HINT}</span>}
          {editor.addressStays && <span className="settings__hint roles__address-stays">{editor.addressStays}</span>}
          {previewLine && <span className="settings__hint roles__preview">{previewLine}</span>}
          <span className="form__label">Summary</span>
          <input
            {...noAutoCorrect}
            className="form__input"
            value={draft.summary}
            onChange={(e) => edit({ summary: e.target.value })}
            aria-label="Role summary"
          />
          <span className="settings__hint">{ROLE_FORM_WORDS.summary}</span>
          <span className="form__label">Charter core</span>
          <textarea
            className="form__input roles__charter"
            value={draft.core}
            onChange={(e) => edit({ core: e.target.value })}
            rows={3}
            aria-label="Role charter core"
          />
          <span className="settings__hint">{ROLE_FORM_WORDS.core}</span>
          <span className="form__label">Charter details</span>
          <textarea
            className="form__input roles__charter"
            value={draft.details}
            onChange={(e) => edit({ details: e.target.value })}
            rows={6}
            aria-label="Role charter details"
          />
          <span className="settings__hint">{ROLE_FORM_WORDS.details}</span>
          {editor.ownShape && (
            <>
              <span className="form__label">{ROLE_FORM_WORDS.place}</span>
              <Dropdown
                ariaLabel={ROLE_FORM_WORDS.place}
                options={places}
                value={placeValue(draft.place)}
                disabled={!creating}
                onChange={(value) => edit({ place: pickPlace(places, value, draft.place) })}
              />
              {offersSeveral(draft.place) && (
                <label className="roles__repeatable">
                  <input
                    type="checkbox"
                    checked={draft.place.kind === "declares" && draft.place.repeatable}
                    disabled={!creating}
                    onChange={(e) => edit({ place: withSeveral(draft.place, e.target.checked) })}
                  />
                  {editor.several}
                </label>
              )}
              {/* The rules run on it, and live teams were planned against
                  it: moved underneath, a member's address would change
                  while its tasks and mail keep the old one. */}
              {!creating && <span className="settings__hint">{PLACE_FIXED_HINT}</span>}
            </>
          )}
          {grants && (
            <>
              <span className="form__label">{ROLE_FORM_WORDS.grants}</span>
              <div className="roles__grants">
                {grants.rows.map((row) => (
                  <label key={row.power} className="roles__grant">
                    <input type="checkbox" checked={row.ticked} disabled={row.flipped === null} onChange={() => edit({ grants: row.flipped })} />
                    {row.label}
                  </label>
                ))}
              </div>
              <span className="settings__hint">{grants.hint}</span>
            </>
          )}
          {/* A mount per role: the text of one is never shown as another's
              while its own is on the way. */}
          <RoleInstructionsPreview
            key={selected.kind === "edit" ? `edit:${selected.id}` : "create"}
            core={draft.core}
            details={draft.details}
            grants={draft.grants ?? selectedRole?.grants ?? []}
          />
          <div className="form__actions roles__actions">
            {selected.kind === "edit" && editor.removal && (
              <button
                type="button"
                className="form__cancel"
                disabled={busy || !view.writable}
                onClick={() => void removeFile(selected.id)}
              >
                {editor.removal}
              </button>
            )}
            <button type="button" className="form__cancel" onClick={close}>
              Close
            </button>
            <button
              type="button"
              className="form__create"
              disabled={busy || !view.writable}
              onClick={() => void submit()}
            >
              Save
            </button>
          </div>
        </div>
      ) : (
        <div className="form__types">
          {/* Declined up front when this session cannot save (the boot
              read failed): a form that can only fail on submit invites the
              gesture it will refuse — the problems banner says why. */}
          <button
            type="button"
            className="form__type"
            disabled={!view.writable}
            onClick={() => {
              setSelected({ kind: "create" });
              setDraft(FRESH_DRAFT);
              setProblem(null);
            }}
          >
            + Add role
          </button>
        </div>
      )}
    </>
  );
}
