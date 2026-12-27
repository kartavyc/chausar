import { expect, it } from "vitest";
import { readSkill, safeName, skillName } from "@/features/market/skill-file";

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
