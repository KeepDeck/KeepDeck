import { createServer } from "node:http";
import { isJsonRecord } from "@keepdeck/plugin-api";

// A deterministic local provider drives the same tool sequence for both workspaces.
export function openCodeModel() {
  const requests: string[] = [];
  const catalogs = new Map<string, string[]>();
  const asked = new Set<string>();
  const assigned = new Set<string>();
  const results = new Map<string, string>();
  const firstSkills = new Map<string, string[]>();
  const requested = new Set<string>();
  const loaded = new Map<string, string>();
  const sentLibrary = new Set<string>();
  const toolResults = new Map<string, string>();
  const model = createServer((req, res) => {
    let raw = "";
    req.on("data", (chunk) => { raw += chunk; });
    req.on("end", () => {
      requests.push(raw);
      const input: unknown = JSON.parse(raw);
      if (!isJsonRecord(input)) return res.end();
      const probe = ["alpha", "bravo"].find((key) => raw.includes("fixture-" + key));
      const call = probe && !asked.has(probe) && raw.includes("keepdeck_workspace_list");
      if (call) {
        firstSkills.set(probe, raw.match(/local-(?:alpha|bravo)-description/g) ?? []);
        const tools = Array.isArray(input.tools) ? input.tools.filter(isJsonRecord) : [];
        catalogs.set(probe, tools.map((t) => isJsonRecord(t.function) ? String(t.function.name) : "")
          .filter((name) => name.startsWith("keepdeck_")).map((name) => name.slice("keepdeck_".length)).sort());
        asked.add(probe);
      }
      const assign = !call && probe && asked.has(probe) && !assigned.has(probe) && raw.includes("keepdeck_task_create");
      if (assign) assigned.add(probe);
      else if (probe && assigned.has(probe)) {
        const messages = Array.isArray(input.messages) ? input.messages.filter(isJsonRecord) : [];
        const answer = messages.find((item) => item.role === "tool" && item.tool_call_id === "call_2");
        if (answer) results.set(probe, JSON.stringify(answer.content));
      }
      const skill = probe && results.has(probe) && !requested.has(probe);
      if (skill) requested.add(probe);
      else if (probe && requested.has(probe)) {
        const messages = Array.isArray(input.messages) ? input.messages.filter(isJsonRecord) : [];
        const answer = messages.find((item) => item.role === "tool" && item.tool_call_id === "call_3");
        if (answer) loaded.set(probe, JSON.stringify(answer.content));
      }
      const library = probe && loaded.has(probe) && !sentLibrary.has(probe);
      if (library) sentLibrary.add(probe);
      else if (probe && sentLibrary.has(probe)) {
        const messages = Array.isArray(input.messages) ? input.messages.filter(isJsonRecord) : [];
        const answer = messages.find((item) => item.role === "tool" && item.tool_call_id === "call_4");
        if (answer) toolResults.set(probe, JSON.stringify(answer.content));
      }
      const delta = library ? { role: "assistant", tool_calls: [{
        id: "call_4", index: 0, type: "function", function: { name: "keepdeck_library_call",
          arguments: JSON.stringify({ server: "memory", tool: "read", arguments: {} }) },
      }] } : skill ? { role: "assistant", tool_calls: [{
        id: "call_3", index: 0, type: "function", function: { name: "skill", arguments: '{"id":"local"}' },
      }] } : assign ? { role: "assistant", tool_calls: [{
        id: "call_2", index: 0, type: "function", function: { name: "keepdeck_task_create",
          arguments: JSON.stringify({ title: "Test assignment", assignee: "lead" }) },
      }] } : call ? { role: "assistant", tool_calls: [{
        id: "call_1", index: 0, type: "function", function: { name: "keepdeck_workspace_list", arguments: "{}" },
      }] } : { role: "assistant", content: "fixture result" };
      const entry = { id: "chatcmpl-demo", created: 1, model: "synthetic", object: "chat.completion.chunk" };
      res.writeHead(200, { "Content-Type": "text/event-stream" });
      for (const [part, finish] of [[delta, null], [{}, (call || assign || skill || library) ? "tool_calls" : "stop"]]) {
        res.write("data: " + JSON.stringify({ ...entry, choices: [{ index: 0, delta: part, finish_reason: finish }] }) + "\n\n");
      }
      res.end("data: [DONE]\n\n");
    });
  });
  return { model, requests, catalogs, results, firstSkills, loaded, toolResults };
}
