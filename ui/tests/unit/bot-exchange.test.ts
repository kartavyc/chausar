import { expect, it } from "vitest";
import type { Agent } from "@/contracts";
import { rakazoArchive, rakazoManifest, reviewAgentFile } from "@/features/agents/bot-exchange";
import { maxBotFile } from "@/features/agents/bot-zip";
import { importNameConflicts, importNameErrors, suggestImportNames } from "@/features/agents/transfer-names";
import { archive } from "../agent-zip";

const jsonFile = (name: string, data: unknown) => new File([JSON.stringify(data)], name);
const rakazo = (name = "Proof reader") => ({
  version: 1,
  exportedAt: "2026-01-01T09:00:00Z",
  bot: { name, description: "Checks print proofs.", instructions: "Check trim marks.", color: "#123456" },
  memory: [{ path: "note.md", content: "Discard this memory." }],
  routines: [
    { name: "Proof the insert", prompt: "Discard this prompt.", crons: ["0 9 * * 1"], timezone: "UTC" },
  ],
  files: [{ path: "note.txt", content: "Discard this file." }],
  history: [{ id: "sample-message", role: "user", blocks: [] }],
});
const grok = (data: object) => ({ format: "grok-bot-export", version: 1, ...data });

it("projects the Rakazo v1 manifest and its multi-bot ZIP into restricted Chausar profiles", async () => {
  const single = await reviewAgentFile(jsonFile("proof-reader-export.json", rakazo()));
  expect(single).toEqual({
    kind: "bots",
    setup: { source: "rakazo", apps: [[]], groups: [] },
    bundle: {
      format: "chausar.agents/2",
      skills: [],
      agents: [
        {
          agent: {
            name: "Proof reader",
            description: "Checks print proofs.",
            instructions: "Check trim marks.",
            tools: ["view.show"],
            skills: [],
            autonomy: "suggest",
            network: false,
            plan_first: true,
          },
          skills: ["@none"],
        },
      ],
    },
  });
  const zip = archive([
    { name: "proof-reader-export.json", body: JSON.stringify(rakazo()) },
    { name: "बाइंडर-export.json", body: JSON.stringify(rakazo("बाइंडर")), store: true },
    { name: "readme.txt", body: "Ignored." },
    { name: "workspace/fixture.json", body: "Ignored.", size: maxBotFile + 1 },
  ]);
  const batch = await reviewAgentFile(new File([zip], "rakazo-bots.zip"));
  expect(batch.bundle.agents.map(({ agent }) => agent.name)).toEqual(["Proof reader", "बाइंडर"]);
  expect(batch.bundle.agents[0]).toEqual(single.bundle.agents[0]);
});

it("reads split Grok setups and their explicit groups and keeps only app names for review", async () => {
  const first = { export_id: "proof", name: "Proof reader", instructions: "Check trim marks." };
  const zip = archive([
    { name: "grok-bot-export-proof.json", body: JSON.stringify(grok({ bots: [first] })) },
    {
      name: "grok-bot-export-binder.json",
      body: JSON.stringify(grok({ bots: [{ export_id: "bind", name: "Binder" }] })),
    },
    {
      name: "grok-bot-export-proof-part-2.json",
      body: JSON.stringify(
        grok({
          bots: [
            {
              ...first,
              instructions: "Check folds.",
              memory: "Discard this memory.",
              tools: ["*"],
              network: true,
              autonomy: "full",
              apps: [
                "Calendar",
                {
                  name: "Print tracker",
                  mcp_url: "https://example.invalid/private",
                  headers: { Authorization: "synthetic-value" },
                },
              ],
            },
          ],
        }),
      ),
    },
    {
      name: "grok-bot-export-groups.json",
      body: JSON.stringify(
        grok({
          groups: [
            {
              export_id: "print",
              name: "Print shop",
              members: ["proof", "bind", "absent", "absent"],
            },
          ],
        }),
      ),
    },
  ]);
  const result = await reviewAgentFile(new File([zip], "grok-bots.zip"));
  expect(result).toMatchObject({
    kind: "bots",
    setup: {
      source: "grok",
      apps: [["Calendar", "Print tracker"], []],
      groups: [{ name: "Print shop", members: [0, 1], missing: 1 }],
    },
  });
  expect(result.bundle.agents).toHaveLength(2);
  expect(result.bundle.agents[0]?.agent).toMatchObject({
    instructions: "Check trim marks.\n\nCheck folds.",
    tools: ["view.show"],
    network: false,
    autonomy: "suggest",
  });
  expect(JSON.stringify(result)).not.toMatch(/private|synthetic-value|Authorization|Discard/);
  expect(JSON.stringify(result.bundle)).not.toMatch(/Print shop|Calendar|Print tracker/);
});

it("refuses malformed, oversized, corrupt, newer and credential-bearing inputs locally", async () => {
  const valid = { name: "reader-export.json", body: JSON.stringify(rakazo()) };
  const corrupt = archive([valid]);
  const data = 30 + valid.name.length;
  corrupt[data] = corrupt[data]! ^ 0xff;
  const files = [
    jsonFile("new-export.json", { ...rakazo(), version: 2 }),
    jsonFile("not-export.json", { bot: { name: "Test" }, version: 1, routines: [] }),
    jsonFile("proof-export.json", {
      ...rakazo(),
      bot: { ...rakazo().bot, instructions: "password: synthetic-password" },
    }),
    jsonFile(
      "grok.json",
      grok({ bots: [{ name: "Proof reader", apps: [{ name: "https://example.invalid/auth" }] }] }),
    ),
    new File([new Uint8Array([0xff])], "invalid.json"),
    new File([corrupt], "bad.zip"),
    new File([archive([{ ...valid, size: 1 }])], "bad.zip"),
    new File([archive([{ ...valid, size: maxBotFile + 1 }])], "huge.zip"),
    new File([archive([valid, { ...valid, name: valid.name.toUpperCase() }])], "duplicate.zip"),
    new File([archive([valid, { name: "broken-export.json", body: "{" }])], "broken-batch.zip"),
    new File([archive([{ ...valid, name: "../reader-export.json" }])], "unsafe.zip"),
  ];
  for (const file of files) await expect(reviewAgentFile(file)).rejects.toThrow();
  await expect(reviewAgentFile(files[2]!)).rejects.toThrow("sign-in secret");
  await expect(reviewAgentFile(files[2]!)).rejects.not.toThrow("synthetic-password");
});

it("keeps native and text formats and reviews the final names without touching existing agents", async () => {
  const incoming = {
    format: "chausar.agents/3",
    agents: [{ agent: { name: "Native", wait_for_ai: true }, skills: ["@none"] }],
  };
  await expect(reviewAgentFile(jsonFile("native.agent.json", incoming))).resolves.toEqual({
    kind: "native",
    bundle: incoming,
  });
  await expect(
    reviewAgentFile(new File(["# Print helper\nCheck trim marks."], "SOUL.md")),
  ).resolves.toMatchObject({ kind: "profile" });
  const bundle = (
    await reviewAgentFile(
      jsonFile(
        "grok.json",
        grok({
          bots: [
            { name: "Binder" },
            { name: "Binder 2" },
            { name: "Proof reader" },
            { name: "ह".repeat(60) },
          ],
        }),
      ),
    )
  ).bundle;
  const existing = [
    { name: "binder", state: "active", hidden: true },
    { name: "Proof reader", state: "archived" },
    { name: "ह".repeat(60), state: "active" },
  ] as Agent[];
  const reviewed = suggestImportNames(bundle, existing);
  expect(reviewed.agents.map(({ agent }) => agent.name)).toEqual([
    "Binder 3",
    "Binder 2",
    "Proof reader",
    `${"ह".repeat(58)} 2`,
  ]);
  expect(importNameErrors(reviewed, existing).filter(Boolean)).toEqual([]);
  reviewed.agents[1]!.agent.name = "binder 3";
  expect(importNameErrors(reviewed, existing).filter(Boolean)).toHaveLength(2);
  expect(bundle.agents[1]!.agent.name).toBe("Binder 2");
});

it("requires a single bot and rejects unsafe or oversized edits without truncating the setup", () => {
  const agent = { name: "काग़ज़" };
  const bundle = { format: "chausar.agents/1", agents: [{ agent }] };
  expect(rakazoManifest(bundle).bot).toEqual({ ...agent, description: "", instructions: "" });
  for (const agents of [[], [...bundle.agents, ...bundle.agents]]) {
    expect(() => rakazoManifest({ ...bundle, agents })).toThrow(/team changed/);
  }
  for (const patch of [
    { name: " " },
    { name: "📝".repeat(41) },
    { name: "x".repeat(61) },
    { description: "x".repeat(4001) },
    { instructions: "x".repeat(20001) },
    { description: "password: synthetic-password" },
    { instructions: "Bearer synthetic-value" },
    { instructions: "token=short" },
    { name: "फोन १२३४५६७८९०" },
    { instructions: "Call +1 (202) 555-0101" },
    { description: "/Users/fictional/notes" },
    { instructions: "See \u202ehidden text" },
  ]) {
    expect(() => rakazoManifest({ ...bundle, agents: [{ agent: { ...agent, ...patch } }] })).toThrow();
  }
});

const group = (...agents: object[]) => ({
  format: "chausar.agents/3",
  agents: agents.map((agent) => ({ agent })),
  skills: [{ name: "private-skill", description: "", body: "private-body" }],
});

it("writes one v1 export per agent into a ZIP that reads back without private fields", async () => {
  const zip = rakazoArchive(
    group(
      { name: "Proof reader", instructions: "Check trim marks.", provider_id: "private-account" },
      { name: "Proof-reader", description: "Checks folds.", personality: "private-voice" },
      { name: "बाइंडर", role: "private-role", tools: ["*"], network: true },
      { name: "!!!" },
    ),
  );
  const written = new TextDecoder().decode(zip);
  // Equal file stems are numbered, so no agent's file replaces another.
  for (const file of ["proof-reader-export.json", "proof-reader-2-export.json", "बाइंडर-export.json"])
    expect(written).toContain(file);
  expect(written).toContain("bot-export.json");
  expect(written).not.toMatch(/private/);
  const review = await reviewAgentFile(new File([zip], "bot-exports.zip"));
  expect(review).toMatchObject({ kind: "bots", setup: { source: "rakazo", groups: [] } });
  expect(review.bundle.agents.map(({ agent }) => agent.name)).toEqual([
    "Proof reader",
    "Proof-reader",
    "बाइंडर",
    "!!!",
  ]);
  expect(review.bundle.agents[1]!.agent).toEqual({
    name: "Proof-reader",
    description: "Checks folds.",
    instructions: "",
    tools: ["view.show"],
    skills: [],
    autonomy: "suggest",
    network: false,
    plan_first: true,
  });
});

it("refuses a whole group when one agent is unsafe, and never writes a ZIP the import would refuse", () => {
  const safe = { name: "Binder" };
  expect(() => rakazoArchive(group(safe, { name: "Folder", instructions: "token=short" }))).toThrow(
    /^Folder · Remove contact details/,
  );
  for (const agents of [[], Array.from({ length: 101 }, (_, i) => ({ name: `Agent ${i}` }))])
    expect(() => rakazoArchive(group(...agents))).toThrow("Choose up to 100 agents.");
  const long = Array.from({ length: 100 }, (_, i) => ({
    name: `Agent ${i}`,
    instructions: "x ".repeat(10000),
    description: "y ".repeat(2000),
  }));
  expect(() => rakazoArchive(group(...long))).toThrow("Choose fewer agents.");
});

it("says why each name in a file could not be used as it was", () => {
  const existing = [
    { name: "Binder", state: "active", hidden: true },
    { name: "Folder", state: "archived" },
  ] as Agent[];
  expect(importNameConflicts(["binder", "Folder", "Folder", "New", ""], existing)).toEqual([
    "Already used here",
    undefined,
    "Repeated in this file",
    undefined,
    undefined,
  ]);
});
