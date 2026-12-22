/** The closed control of the Dropdown a person knows as `label`, whatever
 * is picked in it, inside `root` — or null. */
export function pickerNamed(label: string, root: ParentNode = document): HTMLButtonElement | null {
  const controls = Array.from(root.querySelectorAll<HTMLButtonElement>(".dropdown__button"));
  return controls.find((control) => pickerName(control).startsWith(`${label}: `)) ?? null;
}

/** What assistive tech calls a Dropdown's closed control: the words of the
 * nodes that name it, in their order. */
export function pickerName(control: Element): string {
  const ids = control.getAttribute("aria-labelledby")?.split(" ") ?? [];
  return ids.map((id) => document.getElementById(id)?.textContent ?? "").join(" ");
}
