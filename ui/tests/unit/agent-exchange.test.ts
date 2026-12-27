import { expect, test } from "vitest";
import { checkText, maxSize, readAgentFile, transferCopy } from "../../src/features/agents/exchange";

test("profile copies retain instructions without carrying permission or provider settings", () => {
  const bundle = readAgentFile(
    "agent.json",
    JSON.stringify({
      format: "chausar.agents/1",
      agents: [
        {
          agent: {
            name: "Assistant",
            instructions: "Compare sources.",
            model: "Example",
            provider_id: "Example",
            network: true,
            tools: [],
            extra_dirs: ["private"],
          },
          skills: ["Compare"],
        },
      ],
      skills: [{ name: "Compare", description: "Compare packaging", body: "Explain all differences" }],
    }),
  );
  expect(transferCopy(bundle, false)).toEqual({
    format: "chausar.agents/2",
    skills: [],
    agents: [
      {
        skills: ["@none"],
        agent: {
          name: "Assistant",
          instructions: "Compare sources.",
          tools: ["view.show"],
          skills: [],
          autonomy: "suggest",
          network: false,
          plan_first: true,
        },
      },
    ],
  });
  expect(transferCopy(bundle, true).skills).toHaveLength(1);
});
test("profiles ignore front matter settings and blank names never consume a following line", () => {
  const bundle = readAgentFile(
    "Notes.MD",
    "\ufeff---\r\nname: \r\nDistraction\r\nnetwork: true\r\n---\r\n# Helper\r\nStay local.",
  );
  expect(bundle.agents[0]?.agent).toMatchObject({
    name: "Helper",
    instructions: "# Helper\r\nStay local.",
    network: false,
  });
});
test("invalid, oversized, incomplete and ambiguous files are rejected locally", () => {
  expect(() => checkText("a".repeat(maxSize + 1))).toThrow();
  expect(() => readAgentFile("x.zip", "content")).toThrow();
  expect(() => readAgentFile("x.md", "---\nname: Empty\n---")).toThrow();
  expect(() => readAgentFile("x.md", "a\0b")).toThrow();
  expect(() => readAgentFile("x.md", "-----BEGIN PRIVATE KEY-----")).toThrow();
  for (const agent of [
    { name: "Bad\0name" },
    { name: "Bad", skills: ["dangling"] },
    { name: "Bad", tools: {} },
    { name: "Bad", instructions: 1 },
    { name: "Bad", fallbacks: [null] },
  ]) {
    expect(() =>
      readAgentFile("x.json", JSON.stringify({ format: "chausar.agents/2", agents: [{ agent }] })),
    ).toThrow();
  }
});
