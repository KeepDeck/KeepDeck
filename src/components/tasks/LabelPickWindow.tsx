import { useState } from "react";
import { useMeasure } from "../../app/tasks/useMeasure";
import type { LabelMeasure } from "../../ipc/generated/tasks/LabelMeasure";
import { NO_LABEL_TYPED, type PaletteView, type TypedLabel } from "../../presentation/tasks";
import { PickWindow, type PickWindowProps } from "./PickWindow";

interface LabelPickWindowProps extends Omit<PickWindowProps, "view" | "onText"> {
  viewOf(typed: TypedLabel): PaletteView;
  /** A label as it is typed, as the board would keep it. */
  measure(text: string): Promise<LabelMeasure>;
}

/** The pick of labels: a pick whose rows are made of what the board says of
 * the text. They stay the last answer's until the next one comes, so they
 * change once for each text, whole. */
export function LabelPickWindow({ viewOf, measure, ...pick }: LabelPickWindowProps) {
  const [text, setText] = useState("");
  const measured = useMeasure(text, async (of) => ({ of, ...(await measure(of)) }));
  return <PickWindow {...pick} view={viewOf(measured ?? NO_LABEL_TYPED)} onText={setText} />;
}
