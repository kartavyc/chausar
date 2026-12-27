import { expect, test } from "vitest";
import { workspaceName } from "../../src/engine/workspace-name";
test("duplicate names have a consistent visible distinction even with similar ids or list order", () => {
  const a = { id: "ws_23a678", name: "My studio", state: "active" };
  const b = { ...a, id: "ws_54a678", name: " My  Studio " };
  const c = { ...b, state: "archived" };
  expect(workspaceName(a, [a, c])).toBe("My studio");
  expect(workspaceName(a, [b, a])).toBe("23A678 · My studio");
  expect(workspaceName(a, [b, a])).toBe(workspaceName(a, [a, b]));
  expect(workspaceName(b, [a, b])).toContain("54A678");
});
