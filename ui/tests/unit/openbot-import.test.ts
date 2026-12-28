import { expect, it } from "vitest";
import { reviewAgentFile } from "@/features/agents/bot-exchange";
import { archive } from "../agent-zip";

const proof = { key: "proof-1", name: "Proof reader", title: "Reviewer", description: "Check trim marks." };
const format = "openbot-agent-import";
const manifest = (agents: unknown[] = [proof]) => ({ format, version: 1, agents });
const root = (data: unknown) => ({ name: "openbot-import.json", body: JSON.stringify(data) });
const read = (rows: Parameters<typeof archive>[0]) =>
  reviewAgentFile(new File([archive(rows)], "profiles.zip"));

it("checks the agent folders inside a wrapper and keeps only editable profile text", async () => {
  const data = {
    ...manifest([
      {
        ...proof,
        files: "agents/proof-1/files/",
        skills: ["folds", "agents/proof-1/skills/marks"],
        avatar: "agents/proof-1/avatar.png",
        memories: ["private memory"],
        routines: [{ active: true, instruction: "private routine" }],
        instructions: "private overrides",
        tools: ["*"],
        network: true,
        autonomy: "full",
        provider_id: "private provider",
        mcp: [{ headers: { Authorization: "private header" } }],
      },
      { key: "bind", name: "जिल्दसाज़", title: null, description: "" },
    ]),
    source: { app: "private source" },
    channels: [{ name: "private channel", members: ["proof-1", "bind"] }],
  };
  const entries = [
    { name: "agents/", body: "" },
    { name: "agents/proof-1/files/INSTRUCTIONS.md", body: "private instructions" },
    { name: "agents/proof-1/files/reader-export.json", body: "malformed private history" },
    { name: "agents/proof-1/skills/folds/SKILL.md", body: "private code" },
    { name: "agents/proof-1/skills/marks/SKILL.md", body: "private script" },
    { name: "agents/proof-1/avatar.png", body: "private image" },
    root(data),
  ];
  const result = await read([
    { name: "Batch/", body: "" },
    ...entries.map((row) => ({ ...row, name: "Batch/" + row.name })),
  ]);
  expect(result).toEqual(await read(entries));
  const ordinary = new File([archive(entries, false)], "profiles.zip");
  await expect(reviewAgentFile(ordinary)).resolves.toEqual(result);
  expect(result).toMatchObject({ kind: "openbot", selected: [false, false] });
  expect(result.bundle.agents).toHaveLength(2);
  expect(result.bundle.agents[0]).toEqual({
    agent: {
      name: proof.name,
      role: proof.title,
      instructions: proof.description,
      autonomy: "suggest",
      plan_first: true,
      network: false,
      tools: ["view.show"],
      skills: [],
    },
    skills: ["@none"],
  });
  expect(result.bundle.agents[1]?.agent.name).toBe("जिल्दसाज़");
  expect(JSON.stringify(result)).not.toMatch(/private|proof-1|channels|memories|routines|avatar/);
});

it("allows an agent with no attachments and never inflates discarded file contents", async () => {
  const entry = { ...root(manifest()), store: true };
  const expected = await read([entry]);
  expect(expected).toMatchObject({ kind: "openbot", selected: [true] });
  const file = { name: "agents/proof-1/files/data.bin", body: "ignored", store: true };
  const bytes = archive([file, entry]);
  bytes[30 + file.name.length] = 0xff;
  await expect(reviewAgentFile(new File([bytes], "openbot.zip"))).resolves.toEqual(expected);
});

it("rejects malformed versions, duplicate or unsafe keys and missing or cross-agent references", async () => {
  for (const data of [
    { ...manifest(), version: 2 },
    { ...manifest(), format: "openbot-instance-transfer" },
    manifest([]),
    manifest([proof, proof]),
    manifest([null]),
    manifest(Array.from({ length: 101 }, (_, i) => ({ ...proof, key: String(i) }))),
    ...[
      { key: "-agent" },
      { key: "a".repeat(65) },
      { key: "../proof-1" },
      { title: 1 },
      { name: " " },
      { description: undefined },
      { description: "x".repeat(2001) },
      { avatar: "agents/proof-1/missing.png" },
      { files: "agents/proof-1/files" },
      { skills: ["missing"] },
      { skills: [null] },
      { files: "agents/proof-1/../files" },
      { skills: ["agents/other/skills/x"] },
    ].map((patch) => manifest([{ ...proof, ...patch }])),
  ])
    await expect(read([root(data)])).rejects.toThrow();
  const cross = manifest([
    { ...proof, files: "agents/other/files" },
    { ...proof, key: "other" },
  ]);
  await expect(read([root(cross), { name: "agents/other/files/doc.txt", body: "" }])).rejects.toThrow();
});

it("refuses unsafe, ambiguous, linked and corrupt archives without falling back to another format", async () => {
  const valid = { ...root(manifest()), store: true };
  for (const name of [
    "agents/proof-1/../notes",
    "agents/proof-1/files/.env.local",
    "agents/proof-1/C:/file",
    "agents/proof-1/files/private_key",
    "agents/proof-1/files/nested.zip",
    "agents/other/file",
    "agents/proof-1",
    "agents/proof-1/\\evil",
    "OPENBOT-IMPORT.JSON",
    "reader-export.json",
    "Batch/openbot-import.json",
  ])
    await expect(read([valid, { name, body: "" }])).rejects.toThrow();
  const file = { name: "agents/proof-1/avatar.png", body: "image", store: true };
  const bytes = archive([file, valid]);
  const central = bytes.length - 22 - 46 * 2 - valid.name.length - file.name.length;
  const mutations = [
    [central + 41, 0xa0], // Unix symlink
    [central + 8, 9], // encrypted
    [30, 0x2e], // local path differs
    [central + 46 + file.name.length + 42, 0], // overlapping local entries
    [central - 17, 0x20], // wrong manifest CRC
  ] as const;
  for (const [at, byte] of mutations) {
    await expect(reviewAgentFile(new File([bytes.with(at, byte)], "bad.zip"))).rejects.toThrow();
  }
});

it("rejects hidden text and sign-in details in decoded fields without echoing them", async () => {
  for (const patch of [
    { name: "Sample\u202eprivate" },
    { title: "token=private" },
    { description: "पासवर्ड: private-sample" },
    { description: "password: private-sample" },
    { description: "https://example.invalid/private" },
    { description: "private\u0000" },
  ]) {
    const attempt = read([root(manifest([{ ...proof, ...patch }]))]);
    await expect(attempt).rejects.toThrow();
    await expect(attempt).rejects.not.toThrow(/private-sample|token=private|Sample|example.invalid/);
  }
});
