import type { ToneText } from "../../presentation/usage/limitWords";

/** A window's percentage ([`windowValue`]) — shared by the chips and the
 * panel rows. */
export function WindowValue({ value }: { value: ToneText }) {
  return <span className={["usage-window__value", value.className].filter(Boolean).join(" ")}>{value.text}</span>;
}
