import { expect, it } from "vitest";
import { readSkill, safeName, skillName, skillFolders } from "@/features/market/skill-file";

const text =
  "---\nname: Client review\ndescription: >\n  Check each agreed milestone.\nmetadata:\n  revision: one\n---\n\nReview before sharing.";
function local(path: string, content: BlobPart = "A checklist.") {
  const file = new File([content], path.split("/").pop()!);
  Object.defineProperty(file, "webkitRelativePath", { value: path.includes("/") ? path : "" });
  return file;
}
const skill = (content = text) => local("Client/SKILL.md", content);

it("shows the complete skill and alters only the name in a saved copy", async () => {
  const plan = await readSkill([local("SKILL.md", "\ufeff" + text.replaceAll("\n", "\r\n"))]);
  expect(plan.name).toBe("client-review");
  expect(plan.instructions("launch")).toBe(text.replace("Client review", "launch"));
  expect(() => plan.instructions("a\nname: other")).toThrow();
  expect(skillName("Task — AUDIT")).toBe("task-audit");
  expect(skillName("a".repeat(100))).toHaveLength(64);
});
it("preserves the exact relative paths and text, including non-English references", async () => {
  const ref = "references/सूची.md";
  const plan = await readSkill([
    local("Client/" + ref, "समय जाँचें।"),
    skill(text + "\nSee [checklist](" + ref + ")."),
  ]);
  expect(plan.files).toEqual([{ path: ref, text: "समय जाँचें।" }]);
});
it("rejects a malformed header, repeated name, empty procedure or second skill", async () => {
  for (const bad of [
    "wrong",
    text.replace("name:", "'name': other\nname:"),
    text.replace("name:", "name: other\nname:"),
    text.split("Review before")[0]!,
  ])
    await expect(readSkill([skill(bad)])).rejects.toThrow();
  await expect(readSkill([skill(), local("Client/other/SKILL.md", text)])).rejects.toThrow();
});
it("rejects missing references, scripts, binary or invalid text, unsafe paths and collisions", async () => {
  await expect(readSkill([skill(text + "\nSee references/report.md.")])).rejects.toThrow(/reference/);
  await expect(readSkill([skill(text + "\nSee [review](./plan.md).")])).rejects.toThrow(/reference/);
  await expect(readSkill([skill(text + "\nRun scripts/start.py.")])).rejects.toThrow();
  for (const file of [
    local("Client/run.py"),
    local("Client/.env"),
    local("Client/credentials.json"),
    local("Client/note.json", JSON.stringify({ authorization: "example" })),
    local("Other/file.txt"),
    local("Client/../x.md"),
    local("Client/export.txt", new Uint8Array([255])),
    local("Client/bin.txt", "abc\u0000"),
    local("Client/foo.txt", "#!/bin/sh\necho no"),
    local("Client/file.txt", "do\u202Ecs"),
    local("Client/skill.md", text),
  ]) {
    await expect(readSkill([skill(), file])).rejects.toThrow();
  }
});
it("never echoes a suspected credential from the file name, instructions or a reference", async () => {
  const sample = "ghp_" + "X".repeat(30);
  expect(safeName(sample)).toBe("");
  for (const files of [
    [skill(text + sample)],
    [skill(), local("Client/" + sample + ".md")],
    [skill(), local("Client/notes.md", sample)],
  ]) {
    await expect(readSkill(files)).rejects.toThrow(
      /^Use plain text only\. Remove scripts, private files and sign-in details first\.$/,
    );
  }
});
it("limits count and size before reading any bytes", async () => {
  for (const files of [
    [skill(text.repeat(2000))],
    [skill(), local("Client/big.txt", "x".repeat(1_000_001))],
    [skill(), ...Array.from({ length: 51 }, (_, i) => local("Client/" + i + ".md"))],
  ]) {
    await expect(readSkill(files)).rejects.toThrow(/200 KB/);
  }
});

it("shows folders only and reads no siblings or pack notes when choosing a skill", async () => {
  const pack = skillFolders([
    local("Launch/README.md"),
    local("Launch/skills/Team/SKILL.md", text),
    local("Launch/skills/Team/project.md", "Checklist"),
    local("Launch/skills/Other/SKILL.md", "not a skill"),
  ]);
  expect(pack.map((x) => x.name)).toEqual(["skills/Other", "skills/Team"]);
  const chosen = pack[1]!;
  const plan = await readSkill(chosen.files, chosen);
  expect(plan.files).toEqual([{ path: "project.md", text: "Checklist" }]);
  expect(
    skillFolders([local("Launch/README.md"), local("Launch/Team/SKILL.md", text)]).map(
      (folder) => folder.name,
    ),
  ).toEqual(["Team"]);
});
it("rejects nested and shared packs and references that escape the selected skill", async () => {
  const other = local("Client/other/SKILL.md", text);
  const first = local("Client/first/SKILL.md", text + "\nSee ../other/SKILL.md");
  expect(() => skillFolders([skill(), other])).toThrow();
  expect(() => skillFolders([first, other, local("Client/shared.json")])).toThrow();
  const picked = skillFolders([first, other])[0]!;
  await expect(readSkill(picked.files, picked)).rejects.toThrow(/reference/);
  const group = skillFolders([
    first,
    other,
    local("Client/other/reference.md", "See [draft](../first/notes.md)"),
  ])[1]!;
  await expect(readSkill(group.files, group)).rejects.toThrow(/reference/);
  expect(() => skillFolders(Array.from({ length: 513 }, () => other))).toThrow(/512/);
});
it("a document-only revision can reuse an installed reference, but replacing its folder requires the complete set", async () => {
  const keep = [{ path: "references/dates.md", text: "Old dates" }];
  const linked = text + "\nReview references/dates.md";
  expect((await readSkill([local("SKILL.md", linked)], { keep })).files).toEqual(keep);
  await expect(readSkill([skill(linked)], { keep })).rejects.toThrow(/reference/);
});

it("checks reference definitions, nested references and encoded paths against this folder", async () => {
  const guide = local("Client/references/guide.md", "See [checklist][ref].\n\n[ref]: <check list.txt>");
  const check = local("Client/references/check list.txt", "Check each date.");
  await expect(readSkill([skill(), guide, check])).resolves.toMatchObject({ name: "client-review" });
  await expect(readSkill([skill(), guide])).rejects.toThrow(/reference/);
  for (const link of [
    "[ref]: ../sibling/notes.md",
    "[ref]: file:///desk/notes.md",
    "[ref]: %2e%2e%2Fsibling%2Fnotes.md",
    "[ref]: <notes without extension>",
    "[ref]: <C:\\desk\\notes.md>",
    "[ref]: //outside/notes.md",
    "See <file:///desk/notes.md>.",
  ]) {
    await expect(readSkill([skill(text + "\n\n" + link)])).rejects.toThrow(/reference/);
  }
});
