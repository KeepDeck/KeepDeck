import { Dropdown } from "../../ui/Dropdown";
import { MODEL_PICK_WORDS, type PickField } from "../../presentation/modelPickView";
import type { ModelPicking } from "./useModelPick";

/** The model of a fresh member, and its effort where the model has levels. */
export function ModelFields({ view, pickModel, pickEffort }: ModelPicking) {
  if (!view) return null;
  return (
    <>
      <Field label={MODEL_PICK_WORDS.model} field={view.model} onPick={pickModel} />
      {view.effort && <Field label={MODEL_PICK_WORDS.effort} field={view.effort} onPick={pickEffort} />}
    </>
  );
}

function Field({ label, field, onPick }: { label: string; field: PickField; onPick(value: string): void }) {
  return (
    <>
      <span className="form__label">{label}</span>
      <Dropdown
        className="form__model-pick"
        ariaLabel={label}
        disabled={field.idle}
        value={field.value}
        onChange={onPick}
        options={field.rows.map(({ value, name, aside, description, disabled }) => {
          const line = (
            <>
              {name}
              {aside !== undefined && <span className="form__model-aside"> {aside}</span>}
            </>
          );
          return {
            value,
            disabled,
            current: line,
            label: (
              <>
                {line}
                {description !== undefined && <span className="form__model-description">{description}</span>}
              </>
            ),
          };
        })}
      />
      {field.hint !== null && (
        <span className="form__model-hint" role="status">
          {field.hint}
        </span>
      )}
    </>
  );
}
