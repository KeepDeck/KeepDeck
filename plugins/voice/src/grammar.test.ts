import { describe, expect, it } from "vitest";
import { commandVocabulary, DEFAULT_PACKS, normalize, parseCommand } from "./grammar";
import { present } from "@keepdeck/plugin-api/testing";

describe("normalize", () => {
  it("strips STT dressing — case, punctuation, extra spaces", () => {
    expect(normalize("  Create an agent in KeepDeck.  ")).toBe(
      "create an agent in keepdeck",
    );
    expect(normalize("Закрой агента!")).toBe("закрой агента");
    expect(normalize("«Switch to Website»…")).toBe("switch to website");
  });
});

describe("parseCommand — english", () => {
  it("spawn with and without a task, naming the role the agent takes", () => {
    expect(parseCommand("Create a lead using My-Agent in KeepDeck.")).toEqual({
      locale: "en",
      intent: { kind: "spawn", role: "lead", agentType: "my-agent", workspace: "keepdeck" },
    });
    expect(
      parseCommand("spawn peer agent in website with task fix the header"),
    ).toEqual({
      locale: "en",
      intent: { kind: "spawn", role: "peer", workspace: "website", task: "fix the header" },
    });
    expect(
      parseCommand("start a new lead in KeepDeck and tell it to run the tests"),
    ).toEqual({
      locale: "en",
      intent: { kind: "spawn", role: "lead", workspace: "keepdeck", task: "run the tests" },
    });
    // No workspace spoken = the active one decides later.
    expect(parseCommand("create a new peer")).toEqual({
      locale: "en",
      intent: { kind: "spawn", role: "peer" },
    });
  });

  it("hears the folder apart from the workspace and the task", () => {
    expect(
      parseCommand("create a lead using codex in keep deck from folder k0-debug with task copy from folder a")?.intent,
    ).toMatchObject({ workspace: "keep deck", folder: "k0-debug", task: "copy from folder a" });
    const here = parseCommand("create a peer in the folder app")?.intent;
    expect(here).toEqual({ kind: "spawn", role: "peer", folder: "app" });
    const ru = parseCommand("создай лида в кипдек из папки app с задачей прогнать тесты")?.intent;
    expect(ru).toMatchObject({ workspace: "кипдек", folder: "app", task: "прогнать тесты" });
    expect(parseCommand("запусти пира в папке app")?.intent).toEqual({ kind: "spawn", role: "peer", folder: "app" });
  });

  it("hears a spawn that names no role — for the controller to refuse", () => {
    expect(parseCommand("Create an agent in KeepDeck.")).toEqual({
      locale: "en",
      intent: { kind: "spawn", workspace: "keepdeck" },
    });
    expect(parseCommand("spawn agent with task fix the header")).toEqual({
      locale: "en",
      intent: { kind: "spawn", task: "fix the header" },
    });
  });

  it("switch", () => {
    expect(parseCommand("Switch to Website")).toEqual({
      locale: "en",
      intent: { kind: "switch", workspace: "website" },
    });
    expect(parseCommand("go to workspace keepdeck")).toEqual({
      locale: "en",
      intent: { kind: "switch", workspace: "keepdeck" },
    });
    expect(parseCommand("open workspace mnemo")).toEqual({
      locale: "en",
      intent: { kind: "switch", workspace: "mnemo" },
    });
  });

  it("takes “project” for the noun, and keeps the words as said beside the name", () => {
    for (const text of ["switch to project keepdeck", "go to the project keepdeck", "open project keepdeck"]) {
      expect(parseCommand(text)?.intent, text).toMatchObject({ kind: "switch", workspace: "keepdeck" });
    }
    expect(parseCommand("open project keepdeck")?.intent).toEqual({
      kind: "switch",
      workspace: "keepdeck",
      withNoun: "project keepdeck",
    });
    expect(parseCommand("create a lead using codex in the project keep deck from folder app")?.intent).toMatchObject({
      workspace: "keep deck",
      withNoun: "the project keep deck",
      folder: "app",
    });
    expect(parseCommand("перейди в проект mnemo")?.intent).toMatchObject({ workspace: "mnemo" });
    expect(parseCommand("создай лида в проекте кипдек")?.intent).toMatchObject({ workspace: "кипдек" });
    // A project may be called just that, and "open" alone is still no command.
    expect(parseCommand("create a peer in project from folder app")?.intent).toEqual({
      kind: "spawn",
      role: "peer",
      workspace: "project",
      folder: "app",
    });
    expect(parseCommand("open mnemo")).toBeNull();
  });

  it("focus and close", () => {
    expect(parseCommand("focus on agent claude 2")).toEqual({
      locale: "en",
      intent: { kind: "focus", agent: "claude 2" },
    });
    expect(parseCommand("close agent reviewer")).toEqual({
      locale: "en",
      intent: { kind: "close", agent: "reviewer" },
    });
    // Bare close targets the selected pane — no agent captured.
    expect(parseCommand("Close.")).toEqual({
      locale: "en",
      intent: { kind: "close" },
    });
  });
});

describe("parseCommand — russian", () => {
  it("spawn with and without a task", () => {
    expect(parseCommand("Создай лида в KeepDeck")).toEqual({
      locale: "ru",
      intent: { kind: "spawn", role: "lead", workspace: "keepdeck" },
    });
    expect(
      parseCommand("создай агента-пира через Codex в вебсайте с задачей поправить хедер"),
    ).toEqual({
      locale: "ru",
      intent: { kind: "spawn", role: "peer", agentType: "codex", workspace: "вебсайте", task: "поправить хедер" },
    });
    expect(
      parseCommand("запусти лида в keepdeck и скажи ему прогнать тесты"),
    ).toEqual({
      locale: "ru",
      intent: { kind: "spawn", role: "lead", workspace: "keepdeck", task: "прогнать тесты" },
    });
    // No role named: heard, and refused by the controller.
    expect(parseCommand("Запусти нового агента.")).toEqual({
      locale: "ru",
      intent: { kind: "spawn" },
    });
  });

  it("switch, focus, close", () => {
    expect(parseCommand("Переключись на Website")).toEqual({
      locale: "ru",
      intent: { kind: "switch", workspace: "website" },
    });
    expect(parseCommand("перейди в воркспейс mnemo")).toEqual({
      locale: "ru",
      intent: { kind: "switch", workspace: "mnemo" },
    });
    expect(parseCommand("выбери агента claude 2")).toEqual({
      locale: "ru",
      intent: { kind: "focus", agent: "claude 2" },
    });
    expect(parseCommand("Закрой агента ревьюер")).toEqual({
      locale: "ru",
      intent: { kind: "close", agent: "ревьюер" },
    });
    expect(parseCommand("закрой")).toEqual({
      locale: "ru",
      intent: { kind: "close" },
    });
  });
});

describe("parseCommand — non-commands", () => {
  it("returns null instead of guessing", () => {
    expect(parseCommand("what a nice day")).toBeNull();
    expect(parseCommand("пожалуйста сделай что-нибудь")).toBeNull();
    expect(parseCommand("")).toBeNull();
    expect(parseCommand("...")).toBeNull();
  });
});

describe("grammar vocabulary", () => {
  it("every rule's leading verbs are in its pack's vocabulary — the model hint cannot drift", () => {
    for (const pack of DEFAULT_PACKS) {
      for (const rule of pack.rules) {
        const lead = rule.pattern.source.match(/^\^\(\?:([^)]+)\)/)?.[1] ?? rule.pattern.source.match(/^\^(\p{L}+)/u)?.[1];
        expect(lead, `${pack.locale}: ${rule.pattern.source}`).toBeTruthy();
        // Whole words: "open" is in the vocabulary only as a word of one of
        // its entries, never as a substring of another word.
        const words = new Set(pack.vocabulary.flatMap((entry) => entry.split(" ")));
        for (const verb of present(lead, "the lead").split("|")) {
          expect(words.has(verb), `${pack.locale} vocabulary lacks "${verb}"`).toBe(true);
        }
      }
    }
  });

  it("the model hint carries both locales' words once", () => {
    const words = commandVocabulary();
    expect(words).toContain("open workspace");
    expect(words).toContain("перейди");
    expect(new Set(words).size).toBe(words.length);
  });
});

describe("RU spawn with a spaced role", () => {
  it("«создай агента лида в …» reads like the hyphenated form", () => {
    expect(parseCommand("создай агента лида в кипдек")?.intent).toEqual({
      kind: "spawn",
      role: "lead",
      workspace: "кипдек",
    });
    expect(parseCommand("создай агента-пира в кипдек")?.intent).toMatchObject({ role: "peer" });
  });
});
