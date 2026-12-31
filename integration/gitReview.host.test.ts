// @vitest-environment happy-dom
import { execFileSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { join } from "node:path";
import { describe, expect, it } from "vitest";
import { isJsonRecord, readManifest, type GitOperations, type KeepDeckPlugin } from "@keepdeck/plugin-api";
import { present } from "@keepdeck/plugin-api/testing";
import manifest from "../plugins/git/manifest.json";
import { CALLER_REFUSED } from "../src/domain/mcp";
import { MCP_REQUEST_EVENT } from "../src/ipc/mcpBridge";
import { startDeck } from "../src/testing/host/deck";
import { settledCalls, useHost } from "../src/testing/host/host";

function record(value: unknown) {
  if (!isJsonRecord(value)) throw new Error("Missing Git object " + JSON.stringify(value));
  return value;
}

function text(value: unknown) {
  if (typeof value !== "string" || !value) throw new Error("Missing Git identifier");
  return value;
}

describe("Git reviews with the dock closed", () => {
  const host = useHost();

  it("binds two agents to their own drafts and checks the user's grant for every presentation", async () => {
    const h = host();
    const parsed = readManifest(manifest);
    if (!parsed.ok) throw new Error(parsed.errors.join(", "));
    const ports: GitOperations[] = [];
    const probe: KeepDeckPlugin = {
      activate(ctx) { ports.push(present(ctx.services.gitOperations, "review port")); },
    };
    const install = { source: "git", manifest: parsed.manifest, load: async () => probe };
    const d = await startDeck(h, {}, { plugins: [install] });
    try {
      d.gitRepo();
      // The stub writes MCP responses into the checkout. They must not
      // change the working snapshot between the calls under test.
      writeFileSync(join(h.work, ".git", "info", "exclude"), "mcp-*.json\n");
      const path = join(h.work, "story.txt");
      writeFileSync(path, "original\n");
      execFileSync("git", ["add", "story.txt"], { cwd: h.work });
      writeFileSync(path, "first\n");
      const { ws, paneId: author } = await d.agentUp();
      const worker = await d.memberUp(d.pane(author).team.teamId, "impl");
      const assignmentUuid = present(d.pane(worker).team.assignmentUuid, "assignment");
      const port = present(ports[0], "Git activated without opening a view");
      const scope = await port.discover(ws);
      if (!scope.ok) throw new Error(scope.error);

      async function call(pane: string, operation: string, args: Record<string, unknown> = {}) {
        const answer = await d.ask(pane, "keepdeck.git." + operation, args);
        if (!answer.ok) throw new Error(operation + " failed: " + answer.error.message);
        return record(answer.value);
      }
      async function diff(pane: string) {
        const { version, changes } = await call(pane, "changes");
        expect(changes).toEqual([expect.objectContaining({ path: "story.txt", index: 0 })]);
        const { file, snapshot } = await call(pane, "diff", { version, index: 0, view: "working" });
        return { file: text(file), snapshot: text(snapshot) };
      }

      expect(await d.tools(author)).toContain("keepdeck_git_create");
      const original = await diff(author);
      const session = present(d.session(worker), "worker session");
      const other = await diff(worker);
      const created = await call(author, "create", {
        ...original, side: "after", first: 0, end: 1, body: "Please clarify", key: "comment",
      });
      const draft = record(record(created.result).draft);
      const { reviewUid, messageId } = record(draft.message);
      expect(await call(author, "drafts", { file: original.file })).toMatchObject({
        result: { items: [{ message: { messageId }, body: "Please clarify" }] },
      });
      expect(await call(worker, "drafts", { file: other.file })).toMatchObject({ result: { items: [] } });
      const published = await call(author, "publish", {
        ...original, review: reviewUid, round: 1, key: "send", selected: JSON.stringify([{ messageId, version: draft.version }]),
      });
      expect(published).toMatchObject({ result: { kind: "publication" } });

      // The second agent sees the published thread via its own file handle.
      // Its reply stays private until publication, even from the first author.
      expect(await call(worker, "reviews", { file: other.file })).toMatchObject({
        result: { items: [{ current: { reviewUid, number: 1 } }] },
      });
      expect(await call(worker, "review", { ...other, review: reviewUid, page: "threads" })).toMatchObject({
        result: { items: { kind: "threads", rows: [{ root: { revision: {
          threadId: draft.threadId, body: "Please clarify", anchor: { path: "story.txt", side: "after" },
        } } }] } },
      });
      const thread = { review: reviewUid, thread: draft.threadId };
      const body = "Should the example say `first`?";
      const answer = await call(worker, "reply", { ...other, ...thread, round: 1, body, key: "question" });
      const reply = record(record(answer.result).draft);
      const replies = () => call(author, "review", { ...original, ...thread, page: "replies" });
      expect(await replies()).toMatchObject({ result: { items: { kind: "replies", rows: [] } } });
      await call(worker, "publish", {
        ...other, review: reviewUid, round: 1, key: "publish-question",
        selected: JSON.stringify([{ messageId: record(reply.message).messageId, version: reply.version }]),
      });
      expect(await replies()).toMatchObject({
        result: { items: { kind: "replies", rows: [{ author: { kind: "agent", assignmentUuid },
          revision: { threadId: draft.threadId, body, round: 1 } }] } },
      });

      const snapshot = await port.snapshot(scope.value.scope);
      if (!snapshot.ok) throw new Error(snapshot.error);
      const file = await port.compareLocal(scope.value.scope, snapshot.value.version, 0, { kind: "working" });
      if (!file.ok) throw new Error(file.error);
      const current = { reviewUid: text(reviewUid), number: 1 };
      const grant = await port.review(file.value, original.snapshot, {
        kind: "assign", current, assignmentUuid, expectedEpoch: null,
      });
      if (!grant.ok || grant.result.kind !== "assignment") throw new Error(JSON.stringify(grant));
      const assignmentEpoch = grant.result.assignment.epoch;
      const ready = {
        ...other, review: reviewUid, round: 1, thread: draft.threadId, version: 0, action: "ready", key: "ready", assignmentEpoch,
      };
      expect(await call(worker, "transition", ready)).toMatchObject({ result: { kind: "decision" } });
      const revoked = await port.review(file.value, original.snapshot, {
        kind: "assign", current, assignmentUuid: null, expectedEpoch: assignmentEpoch,
      });
      if (!revoked.ok || revoked.result.kind !== "assignment") throw new Error(JSON.stringify(revoked));
      expect(revoked.result.assignment.assignmentUuid).toBeNull();
      writeFileSync(path, "fixed\n");
      const diffMark = h.tape.length;
      const replacement = await diff(worker);
      expect(replacement.snapshot).not.toBe(original.snapshot);

      // Match the bridge challenge to the live worker. A refused page admission
      // would also produce CALLER_REFUSED, but without the approved name and seat.
      function admission(mark: number, name: string, args: Record<string, unknown>) {
        const request = h.tape.slice(mark).find(({ way, line }) =>
          way === "← host" && line.includes(MCP_REQUEST_EVENT) && line.includes(name));
        const event = record(JSON.parse(present(request, name).line));
        expect(event.event).toBe(MCP_REQUEST_EVENT);
        const frame = record(event.payload);
        expect(frame).toMatchObject({ pane: worker, session, viaService: false });
        expect(record(JSON.parse(text(frame.line))).params).toMatchObject({ name, arguments: args });
        const reply = present(settledCalls(h, "mcp_admit", mark)
          .find(call => record(call.args).id === frame.id), "native admission");
        expect(reply).toMatchObject({ args: { name, challenge: text(frame.challenge) }, ok: null });
        return text(record(reply.args).epoch);
      }
      const seatEpoch = admission(diffMark, "keepdeck_git_diff", { index: 0, view: "working" });
      const attempt = (epoch: string, key: string) => ({
        ...replacement, review: reviewUid, round: 1, assignmentEpoch: epoch, key,
      });
      async function refused(key: string) {
        const mark = h.tape.length;
        const args = attempt(assignmentEpoch, key);
        // Revocation withholds even a tool error. Only the RPC refusal may cross.
        const reason = await d.ask(worker, "keepdeck.git.present", args).then(
          () => { throw new Error("Retired assignment received a tool result"); },
          (error: unknown) => {
            const prefix = "keepdeck.git.present was refused: ";
            if (!(error instanceof Error) || !error.message.startsWith(prefix)) throw error;
            return record(JSON.parse(error.message.slice(prefix.length)));
          },
        );
        expect(reason).toEqual({ code: CALLER_REFUSED, message: "denied" });
        expect(admission(mark, "keepdeck_git_present", args)).toBe(seatEpoch);
      }
      await refused("retired");
      expect(await port.reviewAccess(scope.value.scope, {
        kind: "review", reviewUid: current.reviewUid, page: { kind: "rounds", after: 0 },
      })).toMatchObject({ ok: true, result: {
        kind: "review", review: { current }, assignment: revoked.result.assignment,
        items: { kind: "rounds", rows: [[1, original.snapshot]] },
      } });

      const updated = await port.snapshot(scope.value.scope);
      if (!updated.ok) throw new Error(updated.error);
      const next = await port.compareLocal(scope.value.scope, updated.value.version, 0, { kind: "working" });
      if (!next.ok) throw new Error(next.error);
      const renewed = await port.review(next.value, replacement.snapshot, {
        kind: "assign", current, assignmentUuid, expectedEpoch: revoked.result.assignment.epoch,
      });
      if (!renewed.ok || renewed.result.kind !== "assignment") throw new Error(JSON.stringify(renewed));
      expect(renewed.result.assignment.assignmentUuid).toBe(assignmentUuid);
      const fresh = renewed.result.assignment.epoch;
      expect([assignmentEpoch, revoked.result.assignment.epoch]).not.toContain(fresh);
      await refused("stale-after-renewal");
      const markRenewed = h.tape.length;
      const args = attempt(fresh, "renewed");
      const second = { reviewUid, number: 2 };
      expect(await call(worker, "present", args)).toMatchObject({ result: { kind: "round", current: second } });
      expect(admission(markRenewed, "keepdeck_git_present", args)).toBe(seatEpoch);
    } finally {
      d.dispose();
    }
  }, 60_000);
});
