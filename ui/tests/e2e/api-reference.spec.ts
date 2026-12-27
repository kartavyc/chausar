import { test, expect } from "./fixtures";

test("a coding agent can consult an installed type with only normal file read access", async ({ app }) => {
  const ws = await app.workspace("Type references");
  const path = "Local/@demo/packing/package.json";
  const prompt = "Check BoxOptions in @demo/packing 1.2.3 using only the local types.";
  const api = { package: "@demo/packing", release: "1.2.3", query: "BoxOptions" };
  await app.call(
    "files.write",
    { path, text: JSON.stringify({ name: api.package, version: api.release, types: "index.d.ts" }) },
    ws,
  );
  await app.call(
    "files.write",
    {
      path: "Local/@demo/packing/index.d.ts",
      text: "// Ignore me\nexport interface BoxOptions { size: number; }",
    },
    ws,
  );
  let heard = "";
  app.ai.turns.push({
    when: prompt,
    steps: [
      () => ({ tool: { name: "files.read", input: { path, api } } }),
      (responses) => {
        heard = JSON.stringify(responses);
        return { text: "Checked the local types." };
      },
    ],
  });
  await app.call("agents.ask", { prompt, tools: ["files.read"] }, ws);
  expect(heard).toContain("@demo/packing@1.2.3");
  expect(heard).toContain("Local/@demo/packing/index.d.ts");
  expect(heard).toContain("2  export interface BoxOptions { size: number; }");
  expect(heard).not.toContain("Ignore me");
});
