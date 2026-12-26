import type { ChordFields } from "../chords";

/** A section contributes only the actions available on its current step.
 * Codes are physical, so a change of keyboard layout changes no shortcut. */
export interface Shortcut {
  id: string;
  chord: string;
  label: string;
  run(): void;
}

export interface PaletteKeys {
  previous(): void;
  next(): void;
  pick(): void;
  close(): void;
  back?: () => void;
  more?: { label: string; run(): void };
  cycle?: (direction: 1 | -1) => void;
  local?: readonly Shortcut[];
}

export function chordOf(event: ChordFields & { key: string }): string {
  const code = event.code === "NumpadEnter" ? "Enter" : event.code || event.key;
  return (event.ctrlKey ? "Control+" : "") + (event.altKey ? "Alt+" : "") + (event.shiftKey ? "Shift+" : "") + (event.metaKey ? "Meta+" : "") + code;
}

const symbols: Record<string, string> = {
  Control: "⌃", Shift: "⇧", Meta: "⌘", Alt: "⌥", ArrowUp: "↑", ArrowDown: "↓", Enter: "↵", Escape: "esc", Tab: "tab", Backspace: "⌫",
};

function legend(chord: string): string {
  return chord.split("+").map((key) => symbols[key] ?? key.replace(/^Key/, "")).join("");
}

const reserved = new Set(["ArrowUp", "ArrowDown", "Enter", "Escape", "Tab", "Shift+Tab", "Meta+KeyK", "Backspace", "Meta+Enter", "Shift+Meta+Enter"]);

/** Hints and keyboard dispatch are projections of the same active bindings.
 * Ambiguous local shortcuts have no winner, regardless of registration order. */
export function paletteBindings(keys: PaletteKeys, count: number, several: boolean, empty: boolean) {
  const bindings = new Map<string, { run(): void; repeat: boolean }>();
  const hints: { keys: string[]; does: string; run(): void }[] = [];
  const bind = (chord: string, run: () => void, label?: string, repeat = false) => {
    bindings.set(chord, { run, repeat });
    if (label) hints.push({ keys: [legend(chord)], does: label, run });
  };
  if (count) {
    bind("ArrowUp", keys.previous, undefined, true);
    bind("ArrowDown", keys.next, undefined, true);
    hints.push({ keys: [legend("ArrowUp"), legend("ArrowDown")], does: "choose", run: keys.next });
    bind("Enter", keys.pick, several ? "add or remove" : "pick");
  }
  const { back, cycle, more, local = [] } = keys;
  if (back && empty) bind("Backspace", back);
  if (cycle) {
    if (back) bind("Meta+Enter", back, "back");
    if (more) bind(back ? "Shift+Meta+Enter" : "Meta+Enter", more.run, more.label);
    bind("Tab", () => cycle(1), "switch");
    bind("Shift+Tab", () => cycle(-1));
    bind("Meta+KeyK", () => cycle(1));
  } else if (back) {
    // Standalone pickers have no sections to cycle through.
    bind("Tab", back);
    bind("Meta+Enter", back);
    hints.push({ keys: ["tab", "⌫"], does: "back", run: back });
  } else if (more) bind("Tab", more.run, more.label);

  const conflicts = local.filter((a) => reserved.has(a.chord) || local.some((b) => b !== a && (b.id === a.id || b.chord === a.chord)));
  for (const action of local) {
    if (!conflicts.includes(action)) bind(action.chord, action.run, action.label);
  }
  // Escape uses the modal stack's listener, after any open menu.
  if (!cycle || !back) hints.push({ keys: ["esc"], does: several && count ? "done" : "close", run: keys.close });
  return { bindings, hints, conflicts };
}
