import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import type { Skill } from "@/contracts";
import { EngineError } from "@/engine";
import { skillFolders } from "@/features/market/skill-file";
import { packSaveInput, packTarget, readPack, savePack, type PackWrite } from "@/features/market/skill-pack";
import { VersionFiles } from "@/features/market/skill-resources";
import { compareFiles, needsScriptReview, SupportingChanges } from "@/features/market/skill-revision";

const source = "---\nname: Review\ndescription: Check the date.\n---\nCompare the dates.";
const plan = { name: "review", instructions: () => source, files: [] };
const skill: Skill = {
  id: "skill",
  workspace_id: "workspace",
  name: "review",
  description: "Check the date.",
  state: "active",
  origin: "skill-file",
  current: {
    id: "revision-1",
    version: 1,
    description: "Check the date.",
    body: "Compare the dates.",
    meta: {},
    files: [],
    why: "",
    runs: [],
    by: "owner",
    state: "current",
    created_at: 1,
  },
  uses: 0,
  helped: 0,
  created_at: 1,
  updated_at: 1,
};

function local(path: string, text: BlobPart = source) {
  const file = new File([text], path.split("/").at(-1)!);
  Object.defineProperty(file, "webkitRelativePath", { value: path });
  return file;
}

it("previews each selected folder independently and leaves pack notes unread", async () => {
  const notes = local("Pack/README.md");
  const readNotes = vi.spyOn(notes, "arrayBuffer");
  const entries = await readPack(
    skillFolders([
      local("Pack/Good/SKILL.md"),
      local("Pack/Script/SKILL.md"),
      local("Pack/Script/launch.sh"),
      local("Pack/Outside/SKILL.md", source + "\n[ref]: file:///tmp/sibling.md"),
      notes,
    ]),
  );
  expect(entries).toMatchObject([
    { folder: "Good", plan: { name: "review", files: [] } },
    { folder: "Outside", error: expect.stringMatching(/reference/) },
    { folder: "Script", error: expect.stringMatching(/plain text/) },
  ]);
  expect(readNotes).not.toHaveBeenCalled();
});

it("bounds the bytes read from a pack before parsing", async () => {
  const small = local("Pack/A/SKILL.md");
  const read = vi.spyOn(small, "arrayBuffer");
  const large = local("Pack/B/SKILL.md");
  Object.defineProperty(large, "size", { value: 16_000_000 });
  await expect(readPack(skillFolders([small, large]))).rejects.toThrow(/16 MB/);
  const shared = local("Pack/shared.csv", "Dates");
  Object.defineProperty(shared, "size", { value: 16_000_000 });
  await expect(readPack(skillFolders([small, shared]))).rejects.toThrow(/16 MB/);
  expect(read).not.toHaveBeenCalled();
});

it("keeps one skill's broken shared reference from stopping the others", async () => {
  const entries = await readPack(
    skillFolders([
      local("Pack/Good/SKILL.md", source + "\nUse ../shared/dates.md"),
      local("Pack/Lost/SKILL.md", source + "\nUse ../shared/lost.md"),
      local("Pack/shared/dates.md", "Agreed dates"),
    ]),
  );
  expect(entries).toMatchObject([
    { folder: "Good", plan: { files: [{ path: "shared/dates.md", text: "Agreed dates" }] } },
    { folder: "Lost", error: expect.stringMatching(/reference/) },
  ]);
});

it("reviews nested templates and linked shared assets as text and passes that exact preview to save", async () => {
  const template = { path: "templates/email/quote.html", text: "<p>{{ total }}</p>\r\n" };
  const guide = { path: "shared/guide.md", text: "\uFEFF[mark]: art/mark.svg\n" };
  const mark = { path: "shared/art/mark.svg", text: "<svg><title>Mark</title></svg>" };
  const unused = local("Pack/shared/unused.css", "p { color: green }");
  const readUnused = vi.spyOn(unused, "arrayBuffer");
  const [entry] = await readPack(
    skillFolders([
      local("Pack/Review/SKILL.md", source + "\nRead [guide](../shared/guide.md)."),
      local("Pack/Review/" + template.path, template.text),
      local("Pack/" + guide.path, guide.text),
      local("Pack/" + mark.path, mark.text),
      unused,
    ]),
  );
  if (!entry || "error" in entry) throw new Error("Expected a pack preview");
  expect(readUnused).not.toHaveBeenCalled();
  expect(entry.plan.files).toEqual([template, guide, mark]);
  expect(entry.plan.instructions("review")).toContain("[guide](shared/guide.md)");

  const previous = { ...skill, current: { ...skill.current!, files: [{ ...template, text: "<p>Old</p>" }] } };
  const rows = compareFiles(previous.current, entry.plan);
  expect(rows.map(({ state, path }) => [state, path])).toEqual([
    ["Changed", template.path],
    ["Added", guide.path],
    ["Added", mark.path],
  ]);
  const html = renderToStaticMarkup(createElement(SupportingChanges, { rows, version: 1 }));
  expect(html).toContain("&lt;p&gt;{{ total }}&lt;/p&gt;");
  expect(html).toContain("&lt;svg&gt;&lt;title&gt;Mark&lt;/title&gt;&lt;/svg&gt;");
  expect(html).not.toContain("<svg");

  const target = packTarget("review", entry.plan, previous, previous);
  if (target.kind !== "update") throw new Error("Expected a guarded update");
  expect(packSaveInput("review", entry.plan, target)).toMatchObject({
    id: skill.id,
    expected_version: 1,
    files: [template, guide, mark],
  });
  const input = packSaveInput("review", entry.plan, { kind: "install" });
  const save = vi.fn().mockResolvedValue({ ...skill, current: { ...skill.current, files: input.files } });
  const [result] = await savePack([{ folder: entry.folder, name: "review", input }], save, () => true);
  expect(result?.kind).toBe("saved");
  expect(save).toHaveBeenCalledExactlyOnceWith({
    create_only: true,
    origin: "skill-file",
    skill_md: entry.plan.instructions("review"),
    files: [template, guide, mark],
  });
});

it("only prepares guarded writes for reviewed names and revisions", () => {
  const update = packTarget("review", plan, skill, skill);
  expect(update.kind).toBe("update");
  if (update.kind !== "update") throw new Error("Expected an update");
  expect(packSaveInput("review", plan, update)).toEqual({
    id: skill.id,
    expected_version: 1,
    skill_md: source,
    files: [],
  });
  expect(packSaveInput("review", plan, { kind: "install" })).toEqual({
    create_only: true,
    origin: "skill-file",
    skill_md: source,
    files: [],
  });
  for (const changed of [
    { ...skill, state: "off" as const },
    { ...skill, proposed: skill.current },
    { ...skill, current: { ...skill.current!, id: "new" } },
    { ...skill, workspace_id: "another" },
    undefined,
  ])
    expect(packTarget("review", plan, skill, changed).kind).toBe("stale");
  expect(packTarget("review", plan, undefined, skill).kind).toBe("stale");
  for (const collision of [
    { ...skill, origin: "playbook:site" },
    { ...skill, state: "off" as const },
    { ...skill, proposed: skill.current },
  ])
    expect(packTarget("review", plan, collision, collision).kind).toBe("collision");
  expect(packTarget("different", plan, skill, skill).kind).toBe("collision");
});

const writes: PackWrite[] = ["first", "second", "third", "fourth"].map((folder) => ({
  folder,
  name: "review",
  input: { create_only: true },
}));

it("keeps confirmed and failed results and stops after an unconfirmed receipt", async () => {
  const save = vi
    .fn()
    .mockResolvedValueOnce(skill)
    .mockRejectedValueOnce(new EngineError({ code: "conflict", message: "Name taken" }))
    .mockRejectedValueOnce(new EngineError({ code: "uncertain", message: "Confirmation lost" }));
  const results = await savePack(writes, save, () => true);
  expect(results.map((result) => result.kind)).toEqual(["saved", "failed", "uncertain", "skipped"]);
  expect(save).toHaveBeenCalledTimes(3);
});

it("skips remaining writes after scope changes or authorization fails", async () => {
  let active = true;
  const save = vi.fn(async () => {
    active = false;
    return skill;
  });
  expect((await savePack(writes, save, () => active)).map((result) => result.kind)).toEqual([
    "saved",
    "skipped",
    "skipped",
    "skipped",
  ]);
  const denied = vi.fn().mockRejectedValue(new EngineError({ code: "denied", message: "Role changed" }));
  expect((await savePack(writes, denied, () => true)).map((result) => result.kind)).toEqual([
    "failed",
    "skipped",
    "skipped",
    "skipped",
  ]);
  expect(denied).toHaveBeenCalledTimes(1);
});

it("shows only the selected revision's inert snippets and rows without interpreting markup", async () => {
  const snippet = {
    path: "templates/price.snippet",
    text: '<img src="https://example.invalid/no">\r\n{{ total }}',
  };
  const rows = { path: "references/items.tsv", text: "Item\tCost\nकागज़\t100\n" };
  const [entry] = await readPack(
    skillFolders([
      local("Pack/Proof/SKILL.md", source + "\nSee [example](../" + snippet.path + ")."),
      local("Pack/Proof/" + rows.path, rows.text),
      local("Pack/" + snippet.path, snippet.text),
    ]),
  );
  if (!entry || "error" in entry) throw new Error("Expected a snippet preview");
  const input = packSaveInput("review", entry.plan, { kind: "install" });
  expect(input.files).toEqual([rows, snippet]);
  const current = {
    ...skill.current!,
    id: "revision-2",
    version: 2,
    files: [{ ...snippet, text: "Replacement" }],
  };
  const previous = { ...skill.current!, files: input.files! };
  const render = (version: typeof previous) => renderToStaticMarkup(createElement(VersionFiles, { version }));
  const html = render(previous);
  expect(html).toContain("Supporting files for version 1");
  expect(html).toContain("&lt;img");
  expect(html).not.toContain("<img");
  expect(html).toContain(rows.text);
  expect(html).not.toContain("Replacement");
  expect(render(current)).toContain("Replacement");
  expect(render(current)).not.toContain("example.invalid");
});

it("shows bundled source as plain text and only asks for renewed review of added or changed scripts", async () => {
  const path = "scripts/example.js";
  const text = "// <script>example</script>\r\n";
  const [entry] = await readPack(
    skillFolders([local("Pack/Review/SKILL.md"), local("Pack/Review/" + path, text)]),
  );
  if (!entry || "error" in entry) throw new Error("Expected a pack preview");
  const current = skill.current!;
  const rows = compareFiles(current, entry.plan);
  expect(needsScriptReview(rows)).toBe(true);
  const markup = renderToStaticMarkup(createElement(SupportingChanges, { rows }));
  expect(markup).toContain("&lt;script&gt;example&lt;/script&gt;");
  expect(markup).not.toContain("<script>");
  expect(packSaveInput("review", entry.plan, { kind: "install" }).files).toEqual([{ path, text }]);
  const installed = { ...current, files: [{ path, text }] };
  expect(needsScriptReview(compareFiles(installed, entry.plan))).toBe(false);
  expect(needsScriptReview(compareFiles(installed, plan))).toBe(false);
  expect(
    needsScriptReview(compareFiles({ ...installed, files: [{ path, text: "// earlier" }] }, entry.plan)),
  ).toBe(true);
});
