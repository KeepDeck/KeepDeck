import { useState } from "react";
import { ButtonLabel } from "@keepdeck/ui-kit/Button";
import { Dropdown } from "../../ui/Dropdown";
import { MODEL_PICK_WORDS, rowsFound, type PickField, type PickRow } from "../../presentation/modelPickView";
import type { ModelPicking } from "./useModelPick";
import "./ModelFields.css";

/** The model of a fresh member, and its effort where the model has levels. */
export function ModelFields({ view, pickModel, pickEffort }: ModelPicking) {
  if (!view) return null;
  return (
    <>
      <Field label={MODEL_PICK_WORDS.model} field={view.model} onPick={pickModel} searched />
      {view.effort && <Field label={MODEL_PICK_WORDS.effort} field={view.effort} onPick={pickEffort} />}
    </>
  );
}

function Field({ label, field, onPick, searched = false }: { label: string; field: PickField; onPick(value: string): void; searched?: boolean }) {
  const [text, setText] = useState("");
  return (
    <>
      <span className="model-fields__head">
        <span className="form__label">{label}</span>
        <span className="model-fields__status" role="status">
          <ButtonLabel text={field.status ?? ""} alternatives={field.statuses} />
        </span>
      </span>
      <Dropdown
        className="form__model-pick"
        ariaLabel={label}
        disabled={field.idle}
        value={field.value}
        onChange={onPick}
        options={field.rows.map(optionOf)}
        search={
          searched
            ? { text, onText: setText, left: rowsFound(field.rows, text).map(optionOf), label: MODEL_PICK_WORDS.search, none: MODEL_PICK_WORDS.noneFound }
            : undefined
        }
      />
      {field.hint !== null && (
        <span className="form__model-hint" role="status">
          {field.hint}
        </span>
      )}
    </>
  );
}

function optionOf({ value, name, aside, description, disabled }: PickRow) {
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
}
