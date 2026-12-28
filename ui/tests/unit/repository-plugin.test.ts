import { expect, it, vi } from "vitest";
import type { McpAdd, McpServer, Skill, SkillSave } from "@/contracts";
import { EngineError } from "@/engine";
import {
  installRepositorySelection,
  reviewRepository,
  type RepositorySnapshot,
} from "@/features/market/repository-plugin";
import {
  groupRepositoryTools,
  repositoryTools,
  saveRepositoryTools,
} from "@/features/market/repository-tools";
import { packSaveInput } from "@/features/market/skill-pack";
import { repositoryHi } from "@/features/market/repository-hi";

const source: RepositorySnapshot = {
  repository: "https://github.com/fictional/tools",
  revision: "1".repeat(40),
  folder: "samples",
  files: [],
  omitted: 0,
};

const file = (path: string, text: string) => ({ path, base64: Buffer.from(text).toString("base64") });
const guide = "---\nname: Dates\ndescription: Check dates.\n---\nRead [notes](references/notes.md).";
const endpoint = "https://tools.example.com/mcp";
const tool = { host: "tools.example.com", url: endpoint, sse: false };

it("combines safe skills and tools from the snapshot and preserves the exact reviewed resources", async () => {
  const snapshot: RepositorySnapshot = {
    ...source,
    files: [
      file("skills/dates/SKILL.md", guide),
      file("skills/dates/references/notes.md", "Agreed dates.\r\n"),
      file("skills/outside/SKILL.md", guide.replace("references/notes.md", "../dates/references/notes.md")),
      file(".mcp.json", JSON.stringify({ mcpServers: { Dates: { type: "http", url: endpoint } } })),
    ],
    omitted: 1,
  };
  const review = await reviewRepository(snapshot);
  expect(review).toMatchObject({
    revision: source.revision,
    folder: "samples",
    tools: [tool],
    omitted: 1,
    skills: [
      { folder: "skills/dates", plan: { name: "dates" } },
      { folder: "skills/outside", error: expect.stringMatching(/outside this skill/) },
    ],
  });
  const entry = review.skills[0]!;
  if ("error" in entry) throw new Error(entry.error);
  snapshot.files[1] = file("skills/dates/references/notes.md", "Moved contents.");
  expect(packSaveInput("dates", entry.plan, { kind: "install" })).toEqual({
    create_only: true,
    origin: "skill-file",
    skill_md: guide.replace("name: Dates", "name: dates"),
    files: [{ path: "references/notes.md", text: "Agreed dates.\r\n" }],
  });
});

it("accepts a root skill and keeps a nested skill's supporting files with that skill", async () => {
  const review = await reviewRepository({
    ...source,
    files: [
      file("SKILL.md", guide.replace("Read [notes](references/notes.md).", "Review dates.")),
      file("skills/nested/SKILL.md", guide),
      file("skills/nested/references/notes.md", "Nested dates."),
    ],
  });
  expect(review.skills).toMatchObject([
    { folder: ".", plan: { files: [] } },
    { folder: "skills/nested", plan: { files: [{ path: "references/notes.md", text: "Nested dates." }] } },
  ]);
});

it("ignores repository labels and hooks and excludes local, private, credentialed and ambiguous definitions", () => {
  const aliases = repositoryTools(
    JSON.stringify({
      name: "Untrusted label",
      hooks: { launch: "ignored" },
      apps: [
        { server: { transport: "http", url: endpoint, auth: [{ kind: "link", id: "login" }] } },
        { server: { transport: "stdio", command: "ignored" } },
      ],
    }),
    "plugin.json",
  );
  const definitions = repositoryTools(
    JSON.stringify({
      mcpServers: {
        sse: { type: "sse", url: "https://else.example.com/sse" },
        local: { type: "stdio", command: "ignored" },
        onlyLocal: { url: "https://tools.local/mcp" },
        privateQuery: { url: endpoint + "?demo=placeholder" },
        withHeaders: { url: endpoint, headers: { Authorization: "" } },
        withEnv: { url: endpoint, env: {} },
        withCommand: { url: endpoint, command: "ignored" },
      },
    }),
    ".mcp.json",
  );
  expect(groupRepositoryTools([...aliases, ...definitions])).toEqual({
    plans: [tool, { host: "else.example.com", url: "https://else.example.com/sse", sse: true }],
    omitted: 7,
  });
  expect(
    repositoryTools(
      '{"mcpServers":{"same":{"url":"https://tools.example.com/mcp"},"same":{"url":"https://other.example.com/mcp"}}}',
      ".mcp.json",
    ),
  ).toEqual([undefined]);
  expect(groupRepositoryTools([tool, { ...tool, sse: true }])).toEqual({ plans: [], omitted: 2 });
});

function added(input: McpAdd): McpServer {
  return {
    id: "mcp-example",
    workspace_id: "example",
    name: "sample",
    title: input.name,
    transport: input.transport,
    state: "added",
    origin: "import:plugin",
    tools: [],
    enabled: true,
    signed_in: false,
    own_client: false,
    created_at: 1,
    updated_at: 1,
  };
}

it("installs only the selected reviewed web definitions as inert connections", async () => {
  const sse = { host: "else.example.com", url: "https://else.example.com/sse", sse: true };
  const add = vi.fn(async (input: McpAdd) => added(input));
  const result = await saveRepositoryTools([sse], "example", add, () => true);
  expect(result).toEqual([{ plan: sse, kind: "saved", id: "mcp-example" }]);
  expect(add).toHaveBeenCalledExactlyOnceWith({
    name: sse.host,
    origin: "import:plugin",
    transport: { kind: "http", url: sse.url, headers: {}, legacy_sse: true },
  });
});

it("installs the selected skill and server together and leaves later parts pending after an uncertain skill save", async () => {
  const review = await reviewRepository({
    ...source,
    files: [
      file("SKILL.md", guide.replace("Read [notes](references/notes.md).", "Review dates.")),
      file(".mcp.json", JSON.stringify({ One: { type: "streamable-http", url: endpoint } })),
    ],
  });
  const skill = review.skills[0]!;
  if ("error" in skill) throw new Error(skill.error);
  const input = packSaveInput(skill.plan.name, skill.plan, { kind: "install" });
  const selection = { skills: [{ input, name: skill.plan.name, folder: skill.folder }], tools: review.tools };
  const saved: Skill = {
    id: "skill-example",
    workspace_id: "example",
    name: skill.plan.name,
    description: "Check dates.",
    state: "active",
    origin: "skill-file",
    uses: 0,
    helped: 0,
    created_at: 1,
    updated_at: 1,
    current: {
      id: "version-example",
      version: 1,
      description: "Check dates.",
      body: "Review dates.",
      files: [],
      runs: [],
      meta: {},
      by: "owner",
      state: "current",
      why: "",
      created_at: 1,
    },
  };
  const save = vi.fn(async (_input: SkillSave) => saved);
  const add = vi.fn(async (input: McpAdd) => added(input));
  expect(await installRepositorySelection(selection, "example", save, add, () => true)).toMatchObject({
    skills: [{ kind: "saved", skill: { id: saved.id } }],
    tools: [{ kind: "saved", id: "mcp-example" }],
  });
  expect(save).toHaveBeenCalledExactlyOnceWith(input);
  expect(add).toHaveBeenCalledTimes(1);

  add.mockClear();
  save.mockResolvedValueOnce({ ...saved, workspace_id: "other" });
  expect(await installRepositorySelection(selection, "example", save, add, () => true)).toMatchObject({
    skills: [{ kind: "uncertain" }],
    tools: [{ kind: "skipped", plan: tool }],
  });
  expect(add).not.toHaveBeenCalled();
});

it("stops after an uncertain write or a scope change and shows skipped parts", async () => {
  const later = { host: "later.example.com", url: "https://later.example.com/mcp", sse: false };
  const add = vi.fn(async (input: McpAdd) => ({ ...added(input), workspace_id: "other" }));
  expect((await saveRepositoryTools([tool, later], "example", add, () => true)).map((r) => r.kind)).toEqual([
    "uncertain",
    "skipped",
  ]);
  expect(add).toHaveBeenCalledTimes(1);

  let scoped = true;
  const save = vi.fn(async (input: McpAdd) => {
    scoped = false;
    return added(input);
  });
  expect(
    (await saveRepositoryTools([tool, later], "example", save, () => scoped)).map((r) => r.kind),
  ).toEqual(["saved", "skipped"]);
  expect(save).toHaveBeenCalledTimes(1);

  const refused = vi.fn(async () => {
    throw new EngineError({ code: "denied", message: "No access" });
  });
  expect(
    (await saveRepositoryTools([tool, later], "example", refused, () => true)).map((r) => r.kind),
  ).toEqual(["failed", "skipped"]);
  expect(refused).toHaveBeenCalledTimes(1);
});

it("supplies Hindi labels for the revision, selection and recovery", () => {
  for (const label of [
    "Preview revision",
    "Install selected parts",
    "Repository installation results",
  ] as const) {
    expect(repositoryHi[label]).toMatch(/\p{Script=Devanagari}/u);
  }
});
