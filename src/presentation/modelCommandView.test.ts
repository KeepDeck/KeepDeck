import { expect, it } from "vitest";
import { modelRefusalWords } from "./modelCommandView";

it("lists forty models in a refusal and says how many are left", () => {
  const models = Array.from({ length: 43 }, (_, n) => ({ id: `m${n}`, label: `M${n}`, efforts: [] }));
  const said = modelRefusalWords({ kind: "unknown", agentType: "alpha", choice: { id: "x" }, catalog: { models } }).split("\n");
  expect(said).toHaveLength(42);
  expect(said.slice(-2)).toEqual(["id:m39 (M39)", "and 3 more, see agent.models"]);
});
