import { beforeEach, describe, expect, it, vi } from "vitest";
import type { MarkerFormat } from "./generated/terminal/MarkerFormat";
import type { TerminalTheme } from "./generated/terminal/TerminalTheme";

const tauri = vi.hoisted(() => ({
  invoke: vi.fn(async (_command: string, _args?: Record<string, unknown>): Promise<unknown> => undefined),
}));
vi.mock("@tauri-apps/api/core", () => ({
  invoke: tauri.invoke,
  Channel: class {
    onmessage: (message: unknown) => void = () => {};
  },
}));

const { claimTerminals, inputTerminal } = await import("./terminal");

const black = { r: 0, g: 0, b: 0, a: 255 };
const ansi: TerminalTheme["ansi"] = [black, black, black, black, black, black, black, black, black, black, black, black, black, black, black, black];
const theme: TerminalTheme = { foreground: black, background: black, cursor: black, cursorText: black, selection: black, found: black, foundCurrent: black, scrollbar: black, ansi };
const text = { size: 13, lineHeight: 16 };
const marker: MarkerFormat = { width: 3, height: 5, period: 128 };

beforeEach(() => tauri.invoke.mockReset());

describe("a page life's claim of the window's terminals", () => {
  it("answers the marker's format once claimed, the theme and the text sent with the facts channel", async () => {
    tauri.invoke.mockResolvedValueOnce(marker);
    expect(await claimTerminals(theme, text, () => {})).toEqual({ kind: "claimed", marker });
    expect(tauri.invoke).toHaveBeenCalledWith("term_claim", { theme, text, facts: expect.anything() });
  });

  it("answers the core's code when it refuses, and throws what is no code of its", async () => {
    tauri.invoke.mockRejectedValueOnce("noThread");
    expect(await claimTerminals(theme, text, () => {})).toEqual({ kind: "refused", code: "noThread" });
    tauri.invoke.mockRejectedValueOnce("the IPC broke");
    await expect(claimTerminals(theme, text, () => {})).rejects.toBe("the IPC broke");
  });
});

describe("the input to a terminal", () => {
  it("sends the session and the input, and answers whether a terminal took it", async () => {
    const input = { kind: "text", text: "ls", submit: true, by: "deck" } as const;
    tauri.invoke.mockResolvedValueOnce("noTerminal");
    expect(await inputTerminal(7, input)).toBe("noTerminal");
    expect(tauri.invoke).toHaveBeenCalledWith("term_input", { session: 7, input });
  });
});
