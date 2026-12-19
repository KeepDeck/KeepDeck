import { execFileSync } from "node:child_process";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import {
  CANONICAL_DIR,
  REPORTERS,
  rendered,
  stale,
} from "./sync-reporters.mjs";

/**
 * Each reporter is authored once under resources/reporters/ and shipped as a
 * real file inside every plugin that runs it. These pin the copies to that
 * source rather than to each other: identical-but-both-wrong passes a
 * copy-to-copy comparison, and a fix landing in one plugin and not the others
 * is a per-agent bug no unit test would catch.
 */
describe("reporter shell scripts", () => {
  it("ships every copy exactly as the canonical file renders", () => {
    expect(
      stale(),
      "run `node scripts/sync-reporters.mjs` to refresh these",
    ).toEqual([]);
  });

  it("keeps the shebang on line 1 and the generated banner under it", () => {
    for (const { name } of REPORTERS.filter((r) => r.name.endsWith(".sh"))) {
      const lines = rendered(name).split("\n");
      // A shell script whose first line is a comment has no interpreter line;
      // the banner must never take that slot.
      expect(lines[0], name).toBe("#!/bin/sh");
      expect(lines[1], name).toContain("GENERATED from resources/reporters/");
    }
  });

  it("leaves the canonical files without a banner", () => {
    // A banner in the source would ship doubled, and would tell a reader
    // editing the right file that they are in the wrong one.
    for (const { name } of REPORTERS) {
      const source = readFileSync(join(CANONICAL_DIR, name), "utf8");
      expect(source, name).not.toContain("GENERATED from");
    }
  });

  it("guards envelope size in bytes, not characters", () => {
    // The bridge cap is bytes; ${#var} counts characters under the UTF-8
    // locale every spawn gets. The guard must never regress to it.
    const script = readFileSync(join(CANONICAL_DIR, "kd-status-hook.sh"), "utf8");
    expect(script).toContain("wc -c");
    expect(script).not.toMatch(/\$\{#payload\}"? -gt/);
  });

  it("keeps the reduction threshold under the bridge's own envelope cap", () => {
    // The shell threshold and the cap it exists to stay below live in
    // different languages in different crates, with nothing but this test
    // linking them. They have already drifted once — the shell sat at
    // exactly half the bridge's limit, so every payload in the gap was
    // reduced although it would have been delivered whole. Tighten the cap
    // in Rust without this, and the drift goes the other way: envelopes
    // between the new cap and the stale threshold are forwarded intact and
    // dropped unread, stranding the pane the reduction exists to save.
    const script = readFileSync(join(CANONICAL_DIR, "kd-status-hook.sh"), "utf8");
    // Anchored to the guard's own variable: a bare `-gt` would happily match
    // any later comparison someone adds above it and silently start
    // asserting the wrong number.
    const threshold = script.match(/"\$bytes"\s+-gt\s+(\d+)/);
    if (threshold === null) throw new Error("no byte threshold found in the reporter");

    // The cap lives with the composition that enforces it, not with the wire
    // types — see the split in src-tauri/src/bridge/.
    const bridge = readFileSync("src-tauri/src/bridge/mod.rs", "utf8");
    const cap = bridge.match(/MAX_ENVELOPE_BYTES[^=]*=\s*([0-9*\s]+);/);
    if (cap === null) throw new Error("no MAX_ENVELOPE_BYTES found in the bridge");
    const capBytes = cap[1]
      .split("*")
      .reduce((product, part) => product * Number(part.trim()), 1);

    // BOTH directions. Too high and an envelope the bridge rejects is
    // forwarded whole, stranding the pane; too low and every payload in the
    // gap is needlessly reduced — the drift that already happened once, when
    // the shell sat at exactly half. The lower bound leaves room only for the
    // wrapper (~170 bytes with uuid-ish pane and token values).
    expect(Number(threshold[1])).toBeLessThan(capBytes - 512);
    expect(Number(threshold[1])).toBeGreaterThan(capBytes - 2048);
  });

  // A correlation is an OPAQUE TOKEN: the deck hands it straight back, and
  // the only contract on it is non-empty (`Report::correlation` in
  // bridge/wire.rs, `correlationOf` in src/app/mail/hookReply.ts). There is
  // no pin here because there is nothing to hold in step.
  //
  // One stood here, tying the deck's grammar to `spool::is_usable_name`, and
  // it outlived its subject: the transport applied that rule before writing
  // an answer to a FILE, and once no answer was a file the rule stopped
  // governing correlations at all — the pin stayed green because the two
  // alphabets happened to match, certifying agreement with a predicate that
  // no longer had an opinion. Should a correlation become a name again, the
  // grammar is born again at whatever owns that name, with its own reason.
  // It does not come back from here.

  it("has the courier and the renderer agreeing on the ask they exchange", () => {
    // Two halves of one round trip that cannot import each other: the
    // renderer is TypeScript compiled into the deck, the courier is a plain
    // JS file opencode loads into its own process. Between them sit two
    // literals, and a mismatch in either is silent in exactly the way that
    // costs mail.
    //
    // The EVENT NAME is how the renderer knows the question is for it — the
    // deck takes the pane's queue before rendering, so a renderer that says
    // "not mine" hands back an empty answer while the messages ride the
    // restore path, every turn, forever. The VERSION is how the courier
    // knows the answer is one it can read; a courier that rejects it drops
    // messages the deck has already booked as delivered.
    const courier = readFileSync(
      "plugins/opencode-common/resources/keepdeck-plugin/mail-courier.js",
      "utf8",
    );
    const renderer = readFileSync("plugins/opencode-common/src/mail.ts", "utf8");
    // The ask itself — its default channel and the reply version it reads —
    // is the part both opencode generations share.
    const asker = readFileSync(
      "plugins/opencode-common/resources/keepdeck-plugin/mail-ask.js",
      "utf8",
    );

    // Two asks, one per channel: the default at a turn's edges, and the one
    // after a tool call mid-turn. Each must be a name the renderer declares.
    const edge = asker.match(/async \(target, type = "([^"]+)"\)/);
    if (edge === null) throw new Error("no default ask type in the courier");
    expect(renderer).toContain(`MAIL_ASK_EVENT = "${edge[1]}"`);
    const tool = courier.match(/"tool\.execute\.after"[\s\S]*?await ask\([^,]+, "([^"]+)"\)/);
    if (tool === null) throw new Error("no ask after a tool call in the courier");
    expect(renderer).toContain(`MAIL_TOOL_ASK_EVENT = "${tool[1]}"`);

    const courierVersion = asker.match(/REPLY_VERSION\s*=\s*(\d+)/);
    if (courierVersion === null) throw new Error("no REPLY_VERSION in the courier");
    // Both numbers read out, then compared — a `toContain` on the rendered
    // text would pass with the courier at 1 and the renderer at 10.
    const rendererVersion = renderer.match(/MAIL_REPLY_VERSION\s*=\s*(\d+)/);
    if (rendererVersion === null) throw new Error("no MAIL_REPLY_VERSION in the renderer");
    expect(rendererVersion[1]).toBe(courierVersion[1]);
  });

  it("has claude's Mod and its plugin agreeing on the facts it states and the hello it says", () => {
    // Plain JS claude loads beside TypeScript compiled into the deck: the
    // event names and the envelope type are literals on both sides, and a
    // mismatch is silent — a fact nobody normalizes, a hello nobody admits,
    // and with it a pane whose status records are never handed over.
    const mod = readFileSync(
      "plugins/claude/resources/keepdeck-mod/hooks/register.js",
      "utf8",
    );
    const status = readFileSync("plugins/claude/src/status.ts", "utf8");
    for (const constant of ["MOD_INTERRUPT_EVENT", "MOD_PROMPT_ACCEPTED_EVENT"]) {
      const name = status.match(new RegExp(`${constant} = "([^"]+)"`))?.[1];
      expect(name, `no ${constant} in status.ts`).toBeTruthy();
      expect(mod).toContain(`state("${name}")`);
    }
    const wire = readFileSync("src-tauri/src/bridge/wire.rs", "utf8");
    expect(wire).toContain('("companion.hello", COMPANION_HELLO_EVENT)');
    expect(mod).toContain('makeEnvelope("companion.hello"');
    // And its word that a ring started no turn — unheard, the deck waits out
    // its cadence and the pane its mail, as it did before there was a word.
    expect(wire).toContain('("companion.declined", COMPANION_DECLINED_EVENT)');
    expect(mod).toContain('makeEnvelope("companion.declined"');
    // The wake line it submits is the terminal's own, word for word: the
    // model reads the same sentence whichever way the pane was woken.
    const delivery = readFileSync("src/app/mail/ptyDelivery.ts", "utf8");
    const terminalLine = delivery.match(/const WAKE_LINE =\s*"([^"]+)"/)?.[1];
    expect(terminalLine, "no WAKE_LINE in ptyDelivery.ts").toBeTruthy();
    expect(mod).toContain(`"${terminalLine}"`);
    const ipc = readFileSync("src/ipc/companions.ts", "utf8");
    for (const constant of ["COMPANION_HELLO_EVENT", "COMPANION_DECLINED_EVENT"]) {
      const rustEvent = wire.match(new RegExp(`${constant}: &str = "([^"]+)"`))?.[1];
      expect(rustEvent, `no ${constant} in wire.rs`).toBeTruthy();
      expect(ipc).toContain(`${constant} = "${rustEvent}"`);
    }
  });

  it("keeps the deck's patience shorter than every asker's, in every language", () => {
    // One relationship with three homes: how long a reporter waits for the
    // deck's answer, against how long the deck holds the connection open.
    //
    // The ordering INVERTED at the cutoff, and it is worth saying why. While
    // an answer was a file, the asker had to give up first: the deck started
    // its own clock when it wrote, and an asker still polling after the deck
    // had discarded the file would find nothing, with the messages already
    // marked handed over. Now the answer travels on the connection, so the
    // deck must give up first — then it answers 504, which an asker can read,
    // instead of leaving it timing out against a socket that says nothing.
    const shell = readFileSync(join(CANONICAL_DIR, "lib/reporter-send.sh"), "utf8");
    const shellWaitMs = Number(shell.match(/^SEND_MAX=([\d.]+)/m)?.[1]) * 1000;
    expect(shellWaitMs, "no SEND_MAX in the shared sender").toBeGreaterThan(0);

    const plugin = readFileSync(join(CANONICAL_DIR, "keepdeck-wire.js"), "utf8");
    const pluginWaitMs = Number(
      plugin.match(/SEND_TIMEOUT_MS\s*=\s*(\d[\d_]*)/)?.[1]?.replace(/_/g, ""),
    );
    expect(pluginWaitMs, "no SEND_TIMEOUT_MS in the plugin").toBeGreaterThan(0);

    const waiters = readFileSync("src-tauri/src/bridge/waiters.rs", "utf8");
    const deckWaitMs = Number(
      waiters
        .match(/HOOK_WAIT[^=]*=\s*Duration::from_millis\((\d[\d_]*)\)/)?.[1]
        ?.replace(/_/g, ""),
    );
    expect(deckWaitMs, "no HOOK_WAIT in the bridge").toBeGreaterThan(0);

    // The deck runs out first, so silence always arrives with a status on it.
    expect(deckWaitMs).toBeLessThan(shellWaitMs);
    expect(deckWaitMs).toBeLessThan(pluginWaitMs);
    // And not so far under that a slow round trip is called a miss: the gap
    // is room for the deck's own answer to travel, not a second budget.
    expect(shellWaitMs - deckWaitMs).toBeLessThan(1000);
    expect(pluginWaitMs - deckWaitMs).toBeLessThan(1000);
  });

  it("speaks ONE protocol version, in every language that names it", () => {
    // The number lives in three places that cannot import each other: the
    // deck decides it, the app stamps it into KEEPDECK_BRIDGE, and every
    // reporter writes it into the envelopes it sends. A comment saying
    // "mirrors wire.rs" is not a mechanism — it went stale the moment the
    // deck moved to 2 while the app still armed panes with 1, and nothing
    // noticed, because no reporter reads the field it lied in.
    const wire = readFileSync("src-tauri/src/bridge/wire.rs", "utf8");
    const deck = Number(
      wire.match(/BRIDGE_PROTOCOL_VERSION: u64 = (\d+)/)?.[1],
    );
    expect(deck, "no BRIDGE_PROTOCOL_VERSION in wire.rs").toBeGreaterThan(0);

    const plans = readFileSync("src/app/spawnSpecs/plans.ts", "utf8");
    expect(
      Number(plans.match(/BRIDGE_PROTOCOL_VERSION = (\d+)/)?.[1]),
      "the app arms panes with a version the deck does not speak",
    ).toBe(deck);

    // Every envelope any reporter sends, canonical shell and plugin alike.
    // FOUND, not listed. The shell half always walked its directory; the
    // plugin half was two paths written by hand, so a third sender would
    // stamp whatever it liked and this would go on checking the two it knew
    // about — the same shape of blindness that let the app fall behind the
    // deck in the first place.
    //
    // A sender is a file that reaches the deck: it either imports the shared
    // client or posts an envelope itself. Both are searched for, so a plugin
    // that grows its own client is still caught.
    const senders = [
      ...readdirSync(CANONICAL_DIR)
        .filter((name) => name.endsWith(".sh"))
        .map((name) => join(CANONICAL_DIR, name)),
      ...readdirSync("plugins", { withFileTypes: true })
        .filter((entry) => entry.isDirectory())
        .flatMap((entry) => {
          const dir = join("plugins", entry.name, "resources");
          if (!existsSync(dir)) return [];
          return readdirSync(dir)
            .filter((name) => name.endsWith(".js"))
            .map((name) => join(dir, name))
            .filter((path) => {
              const body = readFileSync(path, "utf8");
              return /sendEnvelope|KEEPDECK_BRIDGE/.test(body);
            });
        }),
    ];
    // Every sender must be COVERED, which is not the same as every sender
    // stamping. A sender that builds its own envelope answers for its own
    // version; one that takes the envelope from a shared builder answers
    // through it. Counting stamps instead punished the better arrangement —
    // the opencode pair went from four hand-written envelopes to one builder
    // and the total fell below a floor written when there were more.
    const uncovered = [];
    for (const path of senders) {
      const body = readFileSync(path, "utf8");
      const stamps = [...body.matchAll(/"v":\s*(\d+)|\bv:\s*(\d+),/g)];
      for (const match of stamps) {
        expect(
          Number(match[1] ?? match[2]),
          `${path} stamps a version the deck refuses`,
        ).toBe(deck);
      }
      // The builder lives beside them and is searched in its own right, so a
      // sender that imports it is answered for.
      if (stamps.length === 0 && !/makeEnvelope/.test(body)) {
        uncovered.push(path);
      }
    }
    // The guard has to SEE something, or a renamed field would empty it and
    // it would pass by finding nothing to check.
    expect(senders.length, "no senders found to check").toBeGreaterThan(0);
    expect(uncovered, "a sender answers to no protocol version").toEqual([]);
  });

  it("reads the bridge fields the deck minted, and nothing that is not one", () => {
    // Read by parameter expansion now, not `printf | sed | head` — so what the
    // pipeline used to settle by matching is pinned here, case by case.
    /** @param {string | null} bridge */
    const read = (bridge) =>
      execFileSync(
        "/bin/sh",
        ["-c", `. "${join(CANONICAL_DIR, "lib/reporter-bridge.sh")}"; printf '%s|%s|%s' "$pane" "$token" "$socket"`],
        { env: { PATH: process.env.PATH, ...(bridge === null ? {} : { KEEPDECK_BRIDGE: bridge }) } },
      ).toString();
    const minted = JSON.stringify({ v: 3, dir: "/run/d", pane: "pane-3", token: "f00d", socket: "/home/bridge/a1b2c" });
    expect(read(minted)).toBe("pane-3|f00d|/home/bridge/a1b2c");
    expect(read('{"pane" : "pane-3",\t"token":\t"f00d"}')).toBe("pane-3|f00d|");
    expect(read('{"pane":5,"token":"f00d","socket":null}'), "not a string").toBe("|f00d|");
    expect(read('{"pane":"pane-3","token":"f00d","url":"http://127.0.0.1:4/r"}'), "an address no longer handed out")
      .toBe("pane-3|f00d|");
    expect(read('{"pane":"old","pane":"pane-3"}'), "the last one").toBe("pane-3||");
    expect(read('{"pane"}')).toBe("||");
    expect(read(""), "a deck that published nothing").toBe("||");
    expect(read(null), "a pane the deck did not spawn").toBe("||");
  });

  it("posts every envelope to the bridge's one route, over its socket, in every language", () => {
    // On a unix socket a reporter names the route itself — there is no
    // address handed out whole any more — so the deck's path and every
    // sender's are one fact with three homes.
    const http = readFileSync("src-tauri/src/bridge/http.rs", "utf8");
    const route = http.match(/const ENVELOPE_PATH: &str = "([^"]+)"/)?.[1];
    expect(route, "no ENVELOPE_PATH in the bridge").toBeTruthy();

    const wire = readFileSync(join(CANONICAL_DIR, "keepdeck-wire.js"), "utf8");
    const pluginUrl = wire.match(/ENVELOPE_URL = "([^"]+)"/)?.[1];
    expect(pluginUrl, "no ENVELOPE_URL in the wire").toBeTruthy();
    expect(new URL(pluginUrl ?? "").pathname).toBe(route);

    const shell = readFileSync(join(CANONICAL_DIR, "lib/reporter-send.sh"), "utf8");
    expect(shell, "the shell sender goes over the socket").toMatch(/--unix-socket "\$socket"/);
    expect(shell.match(/(http:\/\/\S+)/)?.[1], "the shell sender posts where the plugin does").toBe(pluginUrl);
  });

  it("leaves no reporter writing into the run directory", () => {
    // The cutoff, pinned. Every lane a reporter had for REACHING the deck is
    // the connection now; the run directory carries the doorbell and nothing
    // else. A reporter that started writing envelopes again would be
    // reporting into a directory nothing watches — alive-looking and silent,
    // which is the failure this whole channel exists to make impossible.
    for (const name of readdirSync(CANONICAL_DIR)) {
      if (!name.endsWith(".sh")) continue;
      const body = readFileSync(join(CANONICAL_DIR, name), "utf8");
      const staging = body.match(/^\s*[^#\n]*mktemp\s+"?\$dir/m);
      expect(staging, `${name} still stages a file in the inbox`).toBeNull();
    }
    const shared = readFileSync(
      join(CANONICAL_DIR, "lib/reporter-send.sh"),
      "utf8",
    );
    expect(shared).not.toMatch(/mktemp/);
    const plugin = readFileSync(
      "plugins/opencode-common/resources/keepdeck-plugin/keepdeck-bridge.js",
      "utf8",
    );
    expect(plugin, "the plugin still knows how to write an inbox")
      .not.toMatch(/writeFileSync|renameSync/);
  });
});
