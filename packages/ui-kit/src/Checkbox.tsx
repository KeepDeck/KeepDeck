import type { ChangeEventHandler } from "react";

/** Place inside a label so its text is part of the native click target. */
export interface CheckboxProps {
  checked: boolean;
  disabled?: boolean;
  onChange: ChangeEventHandler<HTMLInputElement>;
}

export function Checkbox({ checked, disabled, onChange }: CheckboxProps) {
  return <input type="checkbox" className="kd-checkbox" checked={checked} disabled={disabled} onChange={onChange} />;
}
