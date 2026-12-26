import { describe, expect, it } from "vitest";
import {
  DEFAULT_SETTINGS,
  SCROLLBACK_MAX,
  SCROLLBACK_MIN,
  SETTINGS_VERSION,
  hydrateSettings,
  serializeSettings,
} from ".";
import { report, restore } from "./settings.testSupport";
import { present } from "@keepdeck/plugin-api/testing";

/** Per-key tolerant reading of a stored settings document. */

describe("hydrateSettings", () => {
  it("an empty object yields pure defaults and no decisions", () => {
    const doc = restore("{}");
    expect(doc.settings).toEqual(DEFAULT_SETTINGS);
    expect(doc.chosen).toEqual({});
    expect(doc.extras).toEqual({});
  });

  it("rejects only what isn't a JSON object — the quarantine cases", () => {
    expect(hydrateSettings("{corrupt")).toBeNull();
    expect(hydrateSettings("null")).toBeNull();
    expect(hydrateSettings('"a string"')).toBeNull();
    expect(hydrateSettings("[1,2]")).toBeNull();
  });

  it("quarantines a document whose floor is above this build", () => {
    expect(
      hydrateSettings(JSON.stringify({ version: 99, minVersion: 99, scrollback: 1 })),
    ).toBeNull();
  });

  it("reads every recognized key, and records each as chosen", () => {
    const stored = {
      version: SETTINGS_VERSION,
      defaultYolo: true,
      scrollback: 50_000,
      suspendedAgentPlacement: "tray",
      dockMode: "floating",
      plugins: {
        enabled: { git: true },
        values: { git: { remote: "origin" } },
      },
      notifications: { enabled: false, mode: "system" },
      usageDisplay: "left",
      parkAgentsOnLaunch: true,
      artifacts: true,
      tasksBoard: { list: { folded: ["done"] } },
    };
    const doc = restore(JSON.stringify(stored));
    expect(doc.settings).toEqual({
      defaultYolo: true,
      scrollback: 50_000,
      suspendedAgentPlacement: "tray",
      dockMode: "floating",
      plugins: { enabled: { git: true }, values: { git: { remote: "origin" } }, consented: {} },
      notifications: { enabled: false, mode: "system", mutedPlugins: [] },
      usageDisplay: "left",
      remoteAgents: false,
      parkAgentsOnLaunch: true,
      artifacts: true,
      artifactAutoOpen: true,
      tasksBoard: { list: { folded: ["done"] } },
    });
    // Everything the file said is a decision; `remoteAgents`
    // and `artifactAutoOpen`, which it did not mention, are not.
    expect(Object.keys(doc.chosen).sort()).toEqual(
      Object.keys(stored)
        .filter((key) => key !== "version")
        .sort(),
    );
  });

  it("a malformed value degrades ONLY its own key", () => {
    // The file is hand-editable: one typo must not reset the other settings.
    const doc = restore(
      JSON.stringify({ version: SETTINGS_VERSION, defaultYolo: 7, scrollback: 50_000 }),
    );
    expect(doc.settings).toEqual({ ...DEFAULT_SETTINGS, scrollback: 50_000 });
    // And the unusable key is NOT a decision — re-writing it as a synthesized
    // default would grow the file while recording nothing.
    expect(doc.chosen).toEqual({ scrollback: 50_000 });
  });

  it("clamps scrollback into bounds and whole lines", () => {
    const at = (scrollback: unknown) =>
      restore(JSON.stringify({ version: SETTINGS_VERSION, scrollback })).settings.scrollback;
    expect(at(5)).toBe(SCROLLBACK_MIN);
    expect(at(1e9)).toBe(SCROLLBACK_MAX);
    expect(at(20_000.7)).toBe(20_001);
    // Not even a finite number → the default, not a clamp of garbage.
    expect(at("many")).toBe(DEFAULT_SETTINGS.scrollback);
    expect(at(Number.NaN)).toBe(DEFAULT_SETTINGS.scrollback);
  });

  it("v30: resets every old scrollback choice once — 1k, 10k and 200k alike — and keeps the rest", () => {
    for (const version of [undefined, 1, 29]) {
      for (const old of [undefined, 1_000, 10_000, 200_000, "lots"]) {
        const stored = {
          ...(version === undefined ? {} : { version }),
          ...(old === undefined ? {} : { scrollback: old }),
          dockMode: "floating",
        };
        const hydrated = hydrateSettings(JSON.stringify(stored));
        expect(hydrated).not.toBeNull();
        const doc = present(hydrated, "hydrated old settings").doc;
        expect(doc.settings.scrollback, `version ${version}, scrollback ${old}`).toBe(
          DEFAULT_SETTINGS.scrollback,
        );
        expect(doc.settings.scrollback).toBe(100_000);
        expect(doc.chosen).not.toHaveProperty("scrollback");
        expect(doc.settings.dockMode).toBe("floating");
        expect(doc.chosen.dockMode).toBe("floating");
        expect(report(JSON.stringify(stored)).degraded).toEqual([]);
        const saved = JSON.parse(serializeSettings(doc));
        expect(saved.version).toBe(SETTINGS_VERSION);
        expect(saved).not.toHaveProperty("scrollback");
        expect(saved.dockMode).toBe("floating");
      }
    }
  });

  it("v30: keeps choices written at 30 explicitly across two launches, including both bounds and the default", () => {
    for (const choice of [SCROLLBACK_MIN, 100_000, SCROLLBACK_MAX]) {
      const saved = serializeSettings(
        restore(JSON.stringify({ version: 30, scrollback: choice })),
      );
      expect(restore(saved).settings.scrollback).toBe(choice);
      expect(restore(saved).chosen.scrollback).toBe(choice);
      // Saving the second launch again keeps it a fixed point.
      expect(serializeSettings(restore(saved))).toBe(saved);
    }
  });

  it("v30: a newer revision's stored scrollback is read as-is", () => {
    expect(restore(JSON.stringify({ version: 31, scrollback: 200_000 })).settings.scrollback).toBe(
      200_000,
    );
  });

  it("accepts tray placement for suspended agents and rejects malformed values", () => {
    expect(
      restore('{"suspendedAgentPlacement":"tray"}').settings.suspendedAgentPlacement,
    ).toBe("tray");
    for (const bad of ["strip", "hidden", true, 1]) {
      expect(
        restore(JSON.stringify({ suspendedAgentPlacement: bad })).settings
          .suspendedAgentPlacement,
      ).toBe("pane");
    }
  });

  it("accepts each known dockMode, and falls back to docked otherwise", () => {
    for (const mode of ["docked", "floating"]) {
      expect(restore(JSON.stringify({ dockMode: mode })).settings.dockMode).toBe(mode);
    }
    // Absent, misspelled, or the wrong type — each lands on the mode the dock
    // had before the setting existed, without touching its neighbours.
    for (const bad of [undefined, "float", "right", true, 1]) {
      expect(restore(JSON.stringify({ dockMode: bad })).settings.dockMode).toBe("docked");
    }
  });

  it("snaps a malformed usageDisplay back to the default", () => {
    expect(restore('{"usageDisplay":"sideways"}').settings.usageDisplay).toBe("used");
  });

  it("reads the booleans and refuses a non-boolean, whichever way it points", () => {
    // Asserting `false` against a file that says `"yes"` proves nothing on its
    // own — `false` is the default, so deleting the reader outright would leave
    // it green. Each key is driven ON first, then corrupted.
    for (const key of ["defaultYolo", "remoteAgents", "parkAgentsOnLaunch", "artifacts"]) {
      expect(restore(JSON.stringify({ [key]: true })).settings).toMatchObject({
        [key]: true,
      });
      for (const bad of ["yes", 1, null]) {
        expect(restore(JSON.stringify({ [key]: bad })).settings).toMatchObject({
          [key]: false,
        });
      }
    }
  });

  it("preserves unknown keys, including a stored __proto__", () => {
    // Hand edits and keys written by a newer build must survive our saves. The
    // `__proto__` case is the one that used to vanish: assigning it into an
    // ordinary object hits Object.prototype's setter and creates no own key, so
    // the next save dropped it. Written as raw JSON on purpose — in an object
    // LITERAL `__proto__:` sets the prototype and never becomes a key at all.
    const doc = restore('{"version":1,"futureToggle":{"nested":true},"__proto__":{"a":1}}');
    expect(doc.extras).toMatchObject({ futureToggle: { nested: true } });
    expect(Object.keys(doc.extras)).toContain("__proto__");
    // And it survives the save, which is the promise being kept.
    expect(serializeSettings(doc)).toContain('"__proto__"');
  });
});

describe("hydrateSettings — the plugins bag", () => {
  it("defaults to empty maps when the field is absent, and chooses nothing", () => {
    const doc = restore("{}");
    expect(doc.settings.plugins).toEqual({ enabled: {}, values: {}, consented: {} });
    expect(doc.chosen.plugins).toBeUndefined();
  });

  it("reads enabled flags and per-plugin values verbatim", () => {
    const doc = restore(
      JSON.stringify({
        plugins: {
          enabled: { git: true, notes: false },
          values: { git: { remote: "origin", depth: 3 } },
        },
      }),
    );
    expect(doc.settings.plugins).toEqual({
      enabled: { git: true, notes: false },
      values: { git: { remote: "origin", depth: 3 } },
      consented: {},
    });
  });

  it("a malformed entry degrades on its own, keeping its siblings", () => {
    // The file is hand-editable: one bad plugin id must not wipe the rest.
    const doc = restore(
      JSON.stringify({
        plugins: {
          enabled: { git: true, bad: "not a bool" },
          values: { git: { x: 1 }, bad: "not an object" },
        },
      }),
    );
    expect(doc.settings.plugins).toEqual({
      enabled: { git: true },
      values: { git: { x: 1 } },
      consented: {},
    });
  });

  it("a non-record plugins field degrades to defaults instead of rejecting the document", () => {
    const doc = restore(
      JSON.stringify({ version: SETTINGS_VERSION, plugins: "not an object", scrollback: 20_000 }),
    );
    expect(doc.settings.plugins).toEqual({ enabled: {}, values: {}, consented: {} });
    expect(doc.settings.scrollback).toBe(20_000); // rest of the doc survives
    expect(doc.chosen.plugins).toBeUndefined(); // and it chose nothing
  });

  it("an ALL-EMPTY bag the file carried is still a decision", () => {
    // It used to read as a failure, so the key was dropped on the next save —
    // the same erasure this document model exists to prevent.
    const doc = restore('{"plugins":{"enabled":{},"values":{},"consented":{}}}');
    expect(doc.chosen.plugins).toEqual({ enabled: {}, values: {}, consented: {} });
  });

  it("reads the tasks board's posture — the codes as stored, each once; what is no code degrades only itself", () => {
    // Which codes a board has, and their order, are the views'.
    const stored = JSON.stringify({ tasksBoard: { list: { folded: ["done", "parked", "backlog", "done"] } } });
    expect(restore(stored).settings.tasksBoard).toEqual({ list: { folded: ["done", "parked", "backlog"] } });
    expect(report(stored).degraded).toEqual([]);
    const junk = JSON.stringify({ tasksBoard: { list: { folded: ["done", 7, ""] } } });
    expect(restore(junk).settings.tasksBoard).toEqual({ list: { folded: ["done"] } });
    expect(report(junk).degraded).toEqual(["tasksBoard.list.folded"]);
    // A posture that says nothing of the list holds no folds of its own: the
    // views fold by their default.
    expect(restore(JSON.stringify({ tasksBoard: {} })).settings.tasksBoard).toEqual({ list: {} });
    // An empty fold list is a choice: every group open.
    expect(restore(JSON.stringify({ tasksBoard: { list: { folded: [] } } })).settings.tasksBoard.list.folded).toEqual([]);
  });

  it("v27: a stored list of folded epics is consumed — never degraded, never written back; the group folds untouched", () => {
    const stored = JSON.stringify({ version: 26, tasksBoard: { list: { folded: ["done"], foldedEpics: ["u-1", "u-2"] } } });
    expect(restore(stored).settings.tasksBoard).toEqual({ list: { folded: ["done"] } });
    expect(report(stored).degraded).toEqual([]);
    expect(JSON.parse(serializeSettings(restore(stored))).tasksBoard).toEqual({ list: { folded: ["done"] } });
  });


  it("v25: a stored view — the board's, or the older tasksView — is consumed, never degraded or written back", () => {
    const doc = restore(JSON.stringify({ version: 24, tasksView: "list", tasksBoard: { view: "board", list: { folded: [] } } }));
    expect(doc.settings.tasksBoard).toEqual({ list: { folded: [] } });
    expect(report(JSON.stringify({ tasksBoard: { view: "board" } })).degraded).toEqual([]);
    const written = JSON.parse(serializeSettings(doc));
    expect(written).not.toHaveProperty("tasksView");
    expect(written.tasksBoard).toEqual({ list: { folded: [] } });
    // A lone tasksView chooses nothing now.
    expect(restore(JSON.stringify({ version: 23, tasksView: "list" })).chosen).not.toHaveProperty("tasksBoard");
  });

  it("v5 graduation: an explicit experimentRunPresets=false disables the Run plugin", () => {
    const doc = restore(JSON.stringify({ experimentRunPresets: false }));
    expect(doc.settings.plugins.enabled["keepdeck.run"]).toBe(false);
    // Consumed, not an extra: the retired key must not be rewritten forever.
    expect(doc.extras).toEqual({});
    // And the mapping is a DECISION, so it does not depend on the written value
    // merely differing from the default to survive.
    expect(doc.chosen.plugins?.enabled["keepdeck.run"]).toBe(false);
  });

  it("v5 graduation: a stored true enables the Run plugin (preserves prior state)", () => {
    // Plugins default OFF, so an experiment-ON user's Run must be carried
    // over explicitly or it would vanish.
    expect(
      restore(JSON.stringify({ experimentRunPresets: true })).settings.plugins.enabled[
        "keepdeck.run"
      ],
    ).toBe(true);
  });

  // A retired key is CONSUMED, whatever it said: neither a decision nor an
  // extra (an extra would be rewritten forever), and not a degradation either
  // — the file said nothing wrong, it said something nobody asks any more.
  for (const [key, values] of [
    // v18: the MCP transport lost its switch.
    ["mcpServer", [true, false, "yes"]],
    // v19: the tray became the only shape for a minimized agent.
    ["minimizeStyle", ["tray", "strip", "none", "mosaic"]],
    // v20: the grid became the only deck layout.
    ["deckLayout", ["grid", "list", "spiral"]],
    // v21: agent teams graduated from Experimental.
    ["agentTeams", [true, false, "yes"]],
    // v28: an agent id belongs to the member being created.
    ["defaultAgent", ["codex", null, 7]],
    // v29: the task board lost its switch.
    ["tasks", [true, false, "yes"]],
  ] as const) {
    it(`retired ${key} is consumed, whatever it said`, () => {
      for (const value of values) {
        const hydrated = hydrateSettings(JSON.stringify({ [key]: value }));
        expect(hydrated).not.toBeNull();
        const settings = present(hydrated, "the hydrated settings");
        expect(settings.doc.chosen).toEqual({});
        expect(settings.doc.extras).toEqual({});
        expect(settings.provenance.degraded).toEqual([]);
      }
    });
  }

  it("v5 graduation: an absent flag leaves the Run plugin unset (default off)", () => {
    expect(restore("{}").settings.plugins.enabled["keepdeck.run"]).toBeUndefined();
  });

  it("v5 graduation: an explicit plugins.enabled entry outranks the retired flag", () => {
    const doc = restore(
      JSON.stringify({
        experimentRunPresets: false,
        plugins: { enabled: { "keepdeck.run": true } },
      }),
    );
    expect(doc.settings.plugins.enabled["keepdeck.run"]).toBe(true);
  });

  it("v5 graduation keeps the rest of a stored bag", () => {
    const doc = restore(
      JSON.stringify({
        experimentRunPresets: true,
        plugins: { enabled: { "keepdeck.git": true }, consented: { "acme.x": "fp" } },
      }),
    );
    expect(doc.settings.plugins.enabled).toEqual({
      "keepdeck.git": true,
      "keepdeck.run": true,
    });
    expect(doc.settings.plugins.consented).toEqual({ "acme.x": "fp" });
  });
});

describe("hydrateSettings — the notifications bag", () => {
  it("defaults when the field is absent, and chooses nothing", () => {
    const doc = restore("{}");
    expect(doc.settings.notifications).toEqual(DEFAULT_SETTINGS.notifications);
    expect(doc.chosen.notifications).toBeUndefined();
  });

  it("reads a stored mode and enabled flag", () => {
    expect(
      restore('{"notifications":{"enabled":false,"mode":"app"}}').settings.notifications,
    ).toEqual({ enabled: false, mode: "app", mutedPlugins: [] });
  });

  it("a malformed field degrades alone, keeping its siblings", () => {
    const doc = restore(
      JSON.stringify({
        notifications: {
          enabled: "nope",
          mode: "system",
          mutedPlugins: ["keepdeck.git", 7],
        },
      }),
    );
    expect(doc.settings.notifications).toEqual({
      enabled: true,
      mode: "system",
      mutedPlugins: ["keepdeck.git"],
    });
  });

  it("an unknown mode falls back to the default", () => {
    expect(
      restore('{"notifications":{"mode":"carrier-pigeon"}}').settings.notifications.mode,
    ).toBe("system-and-app");
  });

  it("an ALL-DEFAULT bag the file carried is still a decision", () => {
    // Same erasure as the plugins bag: reading "equal to the default" as
    // "unusable" dropped the key the user's file explicitly held.
    const doc = restore(
      '{"notifications":{"enabled":true,"mode":"system-and-app","mutedPlugins":[]}}',
    );
    expect(doc.chosen.notifications).toEqual(DEFAULT_SETTINGS.notifications);
  });

  it("never aliases the shared default mutedPlugins array", () => {
    const doc = restore('{"notifications":{"mode":"app"}}');
    expect(doc.settings.notifications.mutedPlugins).toEqual([]);
    expect(doc.settings.notifications.mutedPlugins).not.toBe(
      DEFAULT_SETTINGS.notifications.mutedPlugins,
    );
  });
});

describe("the shared default bags are frozen", () => {
  it("refuses an in-place write, so no document can poison the default", () => {
    // A document that chose neither bag shares these very objects; before they
    // were frozen, one stray write would have changed the default for every
    // module that reads it as a fallback, process-wide.
    const shared = restore("{}").settings;
    expect(shared.plugins).toBe(DEFAULT_SETTINGS.plugins);
    expect(() => {
      shared.plugins.enabled["keepdeck.git"] = true;
    }).toThrow();
    expect(() => {
      shared.notifications.mutedPlugins.push("keepdeck.run");
    }).toThrow();
    expect(DEFAULT_SETTINGS.plugins.enabled).toEqual({});
  });
});
