import { useState } from "react";
import { useMeasure } from "../../app/tasks/useMeasure";
import type { LabelMeasure } from "../../ipc/generated/tasks/LabelMeasure";
import type { PaletteView, TypedLabel } from "../../presentation/tasks";
import { PickWindow, type PickWindowProps } from "./PickWindow";

interface LabelPickWindowProps extends Omit<PickWindowProps, "view" | "onText"> {
  viewOf(typed: TypedLabel): PaletteView;
  /** A label as it is typed, as the board would keep it. */
  measure(text: string): Promise<LabelMeasure>;
}

/** The pick of labels: a pick whose rows depend on what the board says of
 * the text, each answer kept with the text it is of. */
export function LabelPickWindow({ viewOf, measure, ...pick }: LabelPickWindowProps) {
  const [text, setText] = useState("");
  const measured = useMeasure(text, async (of) => ({ of, ...(await measure(of)) }));
  return <PickWindow {...pick} view={viewOf({ text, measured })} onText={setText} />;
}
