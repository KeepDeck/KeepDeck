import { useEffect, useState } from "react";
import { useRoleCatalog, useRoleCatalogWrite } from "../../app/useRoleCatalog";
import { leadRole, peerRole } from "../../domain/mail";
import type { ChangeForm } from "../../ipc/generated/roles/ChangeForm";
import type { Grants } from "../../ipc/generated/roles/Grants";
import type { Role } from "../../ipc/generated/roles/Role";
import { ROLE_ID_HINT, roleAskedWords } from "../../presentation/roleCatalogWords";
import { roleEditorView, teamRolesView } from "../../presentation/teamRolesView";

import { noAutoCorrect } from "../../ui/inputProps";
import { HintList } from "./HintList";
import { Segmented } from "@keepdeck/ui-kit/Segmented";
import { errorMessage } from "@keepdeck/plugin-api";

/** What the form holds while the person types. The charter travels as ONE
 * text, a paragraph per line, as a textarea holds it; the catalog splits it. */
interface RoleDraft {
  id: string;
  label: string;
  summary: string;
  charter: string;
  repeatable: boolean;
  standing: "reports" | "peer";
  grants: Grants;
}

type Selection = { kind: "edit"; id: string } | { kind: "create" };

const draftOf = (role: Role): RoleDraft => ({
  id: role.id,
  label: role.label,
  summary: role.summary,
  charter: role.charter.join("\n"),
  repeatable: role.repeatable,
  standing: role.standing === "peer" ? "peer" : "reports",
  grants: role.grants,
});

const FRESH: RoleDraft = {
  id: "",
  label: "",
  summary: "",
  charter: "",
  repeatable: true,
  standing: "reports",
  grants: [],
};

/** The change the draft asks: a new role, or new texts for the open one —
 * whose standing and repeatability stay what they are. */
function changeOf(selection: Selection, draft: RoleDraft): ChangeForm {
  const texts = { label: draft.label, summary: draft.summary, charter: draft.charter };
  return selection.kind === "create"
    ? { kind: "create", id: draft.id, ...texts, shape: { repeatable: draft.repeatable, standing: draft.standing, grants: draft.grants } }
    : { kind: "edit", id: selection.id, ...texts, shape: null };
}

/**
 * Team roles — the catalog behind the team dialog's picker and every
 * briefing, editable. A built-in role opens on its CURRENT texts (edits
 * included) and saves only texts; a role of the user's own carries its
 * standing and repeatability too, set at its creation. Every rule is the
 * catalog's, in Rust: this form sends what the person typed and says the
 * answer in the catalog's words — nothing here judges a role.
 */
export function TeamRolesSection() {
  const catalog = useRoleCatalog();
  const roleWrite = useRoleCatalogWrite();
  const [selected, setSelected] = useState<Selection | null>(null);
  const [draft, setDraft] = useState<RoleDraft | null>(null);
  /** Whether the person has TYPED into the draft — the line between a seed
   * that follows a catalog that moved and words that are theirs. */
  const [dirty, setDirty] = useState(false);
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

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

  /** Ask `change` of the catalog; the answer's words, if it was not done. */
  const ask = async (change: ChangeForm): Promise<string | null> => {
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
    const refused = await ask(changeOf(selected, draft));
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
      <span className="settings__hint">
        A role is a team member's address AND the words the deck briefs it
        with. Edit a built-in role's texts, or add roles of your own — each
        is a file under KeepDeck's home, and deleting the file restores the
        default.
      </span>
      {/* Where to actually build a team. The gesture is in the workspace
          bar and nothing else announces it, so the page about roles is the
          one place guaranteed to be read by someone looking for it. */}
      <span className="settings__hint">
        To build a team: use the team button in the workspace bar. Name the
        team, put agents on it, and give each a role —{" "}
        {view.rows.map((row) => row.role.label).join(", ")}. The role says what a
        member is for AND is the address teammates write to. A led team
        needs exactly one {leadRole().label.toLowerCase()}, the member that
        hands out the work — or make everyone a{" "}
        {peerRole().label.toLowerCase()} for a flat team, where agents work
        as equals and nobody assigns.
      </span>

      {/* The person reading this is the one who can fix the file. */}
      <HintList title="Problems with the stored role files:" lines={view.problems} />

      <ul className="roles__list">
        {view.rows.map(({ role, note }) => (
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
              <span className="roles__row-id">{role.id}</span>
              <span className="roles__row-standing">{role.standing}</span>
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
          {creating && (
            <>
              <span className="form__label">Id</span>
              <input
                {...noAutoCorrect}
                className="form__input"
                value={draft.id}
                onChange={(e) => edit({ id: e.target.value })}
                placeholder="e.g. docs"
                aria-label="Role id"
              />
              <span className="settings__hint">{ROLE_ID_HINT}</span>
            </>
          )}
          <span className="form__label">Label</span>
          <input
            {...noAutoCorrect}
            className="form__input"
            value={draft.label}
            onChange={(e) => edit({ label: e.target.value })}
            aria-label="Role label"
          />
          <span className="form__label">Summary</span>
          <input
            {...noAutoCorrect}
            className="form__input"
            value={draft.summary}
            onChange={(e) => edit({ summary: e.target.value })}
            aria-label="Role summary"
          />
          <span className="settings__hint">
            One line the OTHER members see in their roster, beside this
            role's address.
          </span>
          <span className="form__label">Charter</span>
          <textarea
            className="form__input roles__charter"
            value={draft.charter}
            onChange={(e) => edit({ charter: e.target.value })}
            rows={6}
            aria-label="Role charter"
          />
          <span className="settings__hint">
            Told to the role's HOLDER, a paragraph per line. Say what it
            does not do as well — that is the half an agent invents when it
            is not said.
          </span>
          {editor.ownShape && (
            <>
              <span className="form__label">Standing</span>
              <Segmented
                ariaLabel="Standing"
                options={[
                  { value: "reports" as const, label: "Works under the lead" },
                  { value: "peer" as const, label: "A peer — flat teams only" },
                ]}
                value={draft.standing}
                disabled={!creating}
                onChange={(standing) => edit({ standing })}
              />
              <label className="roles__repeatable">
                <input
                  type="checkbox"
                  checked={draft.repeatable}
                  disabled={!creating}
                  onChange={(e) => edit({ repeatable: e.target.checked })}
                />
                a team may hold several ({draft.id.trim() || "role"}-1,{" "}
                {draft.id.trim() || "role"}-2, …)
              </label>
              {!creating && (
                // The rules run on these, and live teams were planned
                // against them: flipped underneath, a led team's member
                // would be refused as "flat" while its briefing still
                // names the lead. Text stays editable; shape does not.
                <span className="settings__hint">
                  Standing and repeatability are set at creation — the team
                  rules run on them. Delete the role and recreate it to
                  change them.
                </span>
              )}
            </>
          )}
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
              setDraft(FRESH);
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
