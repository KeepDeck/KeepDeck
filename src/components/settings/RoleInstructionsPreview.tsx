import { useDraftInstructions } from "../../app/useRoleCatalog";
import type { Capability } from "../../ipc/generated/roles/Capability";
import { roleForms } from "../../presentation/roleInstructions";
import { ROLE_FORM_WORDS } from "../../presentation/teamRolesView";

/**
 * What the holder of the role being typed would be told: the full
 * instructions and the reminder, letter for letter as a launch and a repeat
 * take them. Folded until asked for — together they outgrow the form.
 */
export function RoleInstructionsPreview({ core, details, grants }: { core: string; details: string; grants: readonly Capability[] }) {
  const told = useDraftInstructions(core, details, grants);
  if (!told) return null;
  const { full, reminder } = roleForms(told.sections, told);
  return (
    <details className="roles__told">
      <summary>{ROLE_FORM_WORDS.told}</summary>
      <span className="form__label">{ROLE_FORM_WORDS.full}</span>
      <span className="settings__hint">{ROLE_FORM_WORDS.fullWhen}</span>
      <pre className="roles__told-text kd-selectable">{full}</pre>
      <span className="form__label">{ROLE_FORM_WORDS.reminder}</span>
      <span className="settings__hint">{ROLE_FORM_WORDS.reminderWhen}</span>
      <pre className="roles__told-text kd-selectable">{reminder}</pre>
    </details>
  );
}
