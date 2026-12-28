import { expect, it, vi } from "vitest";
import { readSkill, safeName, skillName, skillFolders } from "@/features/market/skill-file";

const text =
  "---\nname: Client review\ndescription: >\n  Check each agreed milestone.\nmetadata:\n  revision: one\n---\n\nReview before sharing.";
function local(path: string, content: BlobPart = "A checklist.", type = "") {
  const file = new File([content], path.split("/").pop()!, { type });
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

it("keeps nested text resources intact when importing and when repairing only SKILL.md", async () => {
  const files = [
    {
      path: "assets/brand/चिह्न.svg",
      text: '<svg xmlns="http://www.w3.org/2000/svg"><title>चिह्न</title></svg>',
    },
    { path: "templates/email/invoice.html.j2", text: "\uFEFF<p>{{ customer }}</p>\r\n" },
    { path: "templates/email/fields.yaml", text: "fields:\n  - customer\n" },
  ];
  const document = text + "\nSee assets/brand/चिह्न.svg and [invoice](templates/email/invoice.html.j2).";
  const plan = await readSkill([skill(document), ...files.map((f) => local("Client/" + f.path, f.text))]);
  expect(plan.instructions("client-review")).toBe(document.replace("Client review", "client-review"));
  expect(plan.files).toEqual(files);

  const repaired = await readSkill([local("SKILL.md", document)], { keep: plan.files });
  expect(repaired.files).toEqual(files);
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
    local("Client/templates/credentials/options.yaml"),
    local("Client/templates/settings.yaml", "authorization: example"),
    local("Client/templates/start.j2", "\uFEFF#!/bin/sh\necho no"),
    local("Client/templates/start.js"),
    local("Client/templates/start.snippet", "#!/bin/sh\necho no"),
    local("Client/templates/bad.snippet", "authorization: example"),
    local("Client/templates/bad.snippet", new Uint8Array([0, 255])),
    local("Client/scripts/tool.snippet", "Example"),
    local("Client/references/bad.jsonl", '{"password":"example"}'),
    local("Client/bad.snippet", "Example", "application/javascript"),
    local("Client/assets/brand.svg", new Uint8Array([255])),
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
      /^Use plain text, small PNG images or small WebP images\. Baseline JPEGs without metadata also work\. Remove unsupported files, private files and sign-in details first\.$/,
    );
  }
});
it("limits count and size before reading any bytes", async () => {
  for (const files of [
    [skill(text.repeat(2000))],
    [skill(), local("Client/big.txt", "x".repeat(1_000_001))],
    [skill(), local("Client/templates/large.jinja2", "é".repeat(500_001))],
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
it("rejects nested packs, shared scripts and references that escape the selected skill", async () => {
  const other = local("Client/other/SKILL.md", text);
  const first = local("Client/first/SKILL.md", text + "\nSee ../other/SKILL.md");
  expect(() => skillFolders([skill(), other])).toThrow();
  for (const path of ["shared/run.sh", "scripts/notes.md", "shared/.env", "shared/credentials.json", "a.gif"])
    expect(() => skillFolders([first, other, local("Client/" + path)])).toThrow();
  expect(() => skillFolders([first, other, local("Client/A.md"), local("Client/a.md")])).toThrow();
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

it("copies only linked shared files into each skill and keeps every link working", async () => {
  const unused = local("Kit/shared/budget.csv", "Not for this skill");
  const readUnused = vi.spyOn(unused, "arrayBuffer");
  const tone = local("Kit/shared/tone guide.md", "See [words](./words.txt) and ../shared/words.txt.");
  const readTone = vi.spyOn(tone, "arrayBuffer");
  const folders = skillFolders([
    local(
      "Kit/skills/Reply/SKILL.md",
      text +
        '\nRead [tone](../../shared/tone%20guide.md#voice), <a href="../../terms.md">, `../../terms.md` and [plan][p].\n\n[p]: <../../shared/tone guide.md>',
    ),
    local("Kit/skills/Reply/references/steps.md", "Use ../../../terms.md, then ../notes.md."),
    local("Kit/skills/Reply/notes.md", "Own notes"),
    local("Kit/skills/Quote/SKILL.md", text + "\n[tone](<../../shared/tone guide.md>)"),
    local("Kit/skills/Plain/SKILL.md", text),
    local("Kit/README.md", "Pack notes"),
    local("Kit/terms.md", "Agreed terms"),
    local("Kit/shared/words.txt", "Plain words"),
    tone,
    unused,
  ]);
  const [plain, quote, reply] = await Promise.all(folders.map((f) => readSkill(f.files, f)));
  expect(reply!.instructions("reply")).toContain(
    'Read [tone](shared/tone%20guide.md#voice), <a href="terms.md">, `terms.md` and [plan][p].\n\n[p]: <shared/tone guide.md>',
  );
  const shared = [
    { path: "shared/tone guide.md", text: "See [words](./words.txt) and ../shared/words.txt." },
    { path: "shared/words.txt", text: "Plain words" },
  ];
  expect(Object.fromEntries(reply!.files.map((f) => [f.path, f.text]))).toEqual({
    "references/steps.md": "Use ../terms.md, then ../notes.md.",
    "notes.md": "Own notes",
    "terms.md": "Agreed terms",
    ...Object.fromEntries(shared.map((f) => [f.path, f.text])),
  });
  expect(quote!.instructions("quote")).toContain("[tone](<shared/tone guide.md>)");
  expect(quote!.files).toEqual(shared);
  expect(quote!.shared).toEqual({
    copied: ["shared/tone guide.md", "shared/words.txt"],
    unlinked: ["terms.md", "shared/budget.csv"],
  });
  expect(plain!.files).toEqual([]);
  expect(readTone).toHaveBeenCalledTimes(1);
  expect(readUnused).not.toHaveBeenCalled();

  // The saved copy is a complete folder: it can be chosen again without the pack.
  const copy = await readSkill([
    local("Reply/SKILL.md", reply!.instructions("reply")),
    ...reply!.files.map((f) => local("Reply/" + f.path, f.text)),
  ]);
  expect(copy.files).toEqual(reply!.files);
  expect(copy.instructions("reply")).toBe(reply!.instructions("reply"));
});

it("declines a shared reference that is unsafe, missing, ambiguous or in another skill", async () => {
  const read = async (body: string, ...files: File[]) => {
    const folder = skillFolders([
      local("Kit/A/SKILL.md", text + "\n" + body),
      local("Kit/B/SKILL.md", text),
      local("Kit/B/private.md", "Another skill"),
      ...files,
    ])[0]!;
    return readSkill(folder.files, folder);
  };
  const guide = (content: BlobPart) => local("Kit/shared/guide.md", content);
  for (const body of [
    "../shared/lost.md",
    "**../shared/lost.md**",
    "[b](../B/private.md)",
    "[up](../../Kit/shared/guide.md)",
    "Look in ../shared/ first.",
    "..\\shared\\guide.md",
    "../shared/Guide.md",
  ])
    await expect(read(body, guide("Fine"))).rejects.toThrow(/reference/);
  const link = "[guide](../shared/guide.md)";
  for (const content of ["[b](../B/private.md)", "[a](../A/SKILL.md)", "[x](lost.md)"])
    await expect(read(link, guide(content))).rejects.toThrow(/reference/);
  for (const content of ["#!/bin/sh\necho no", "Run scripts/start.py", new Uint8Array([255])])
    await expect(read(link, guide(content))).rejects.toThrow(/plain text/);
  await expect(read(link, guide("Fine"), local("Kit/A/shared/Guide.md"))).rejects.toThrow(/same path/);
  await expect(read(link, guide("x".repeat(1_000_001)))).rejects.toThrow(/200 KB/);
  // Shared files that link to each other in a circle are copied once.
  const circle = await read(link, guide("[b](b.md)"), local("Kit/shared/b.md", "[a](guide.md)"));
  expect(circle.files.map((f) => f.path)).toEqual(["shared/guide.md", "shared/b.md"]);
});

it("resolves portable skill-root references from nested documents without crossing into another skill", async () => {
  const template = local("Client/templates/price.snippet", "Cost {{ amount }}");
  const guide = local("Client/references/guide.md", "Read [price]({baseDir}/templates/price.snippet#cost).");
  const document = text + "\nRead `{baseDir}/references/guide.md`.";
  const plan = await readSkill([skill(document), template, guide]);
  expect(plan.instructions("client-review")).toContain("Read `references/guide.md`.");
  expect(plan.files[1]?.text).toBe("Read [price](../templates/price.snippet#cost).");
  await expect(readSkill([skill(document), guide])).rejects.toThrow(/reference/);
  for (const path of [
    "{baseDir}/lost.snippet",
    "{baseDir}/../other/price.snippet",
    "{baseDir}/%2e%2e/other/price.snippet",
  ]) {
    await expect(readSkill([skill(text + "\n[price](" + path + ")"), template])).rejects.toThrow(/reference/);
  }
});

it("keeps an opted-in skill’s own script sources byte-for-byte and checks their references", async () => {
  const path = "scripts/helpers/जाँच.py";
  const source = "\uFEFF#!/usr/bin/env python3\r\n# समीक्षा का उदाहरण\r\n";
  const guide = text + "\nRead [the example]({baseDir}/" + path + ").";
  const files = [skill(guide), local("Client/" + path, source, "text/x-python")];
  const plan = await readSkill(files, { allowScripts: true });
  expect(plan.files).toEqual([{ path, text: source }]);
  expect(plan.instructions(plan.name)).toContain("[the example](" + path + ")");
  const repair = await readSkill([local("SKILL.md", guide)], { allowScripts: true, keep: plan.files });
  expect(repair.files).toEqual(plan.files);
  await expect(readSkill(files)).rejects.toThrow();
  await expect(readSkill([skill(text + "\nRead " + path + ".")], { allowScripts: true })).rejects.toThrow(
    /reference/,
  );
  await expect(
    readSkill([skill(text + "\nRead scripts/."), files[1]!], { allowScripts: true }),
  ).rejects.toThrow(/reference/);
  await expect(
    readSkill([skill(text + "\n[example](https://example.invalid/scripts/example.py)")], {
      allowScripts: true,
    }),
  ).rejects.toThrow(/reference/);
});

it("rejects disguised scripts, unsafe bytes and scripts outside the selected folder", async () => {
  const files = [
    local("Client/scripts/sample.py", new Uint8Array([255])),
    local("Client/scripts/sample.py", "sample\u0000"),
    local("Client/scripts/sample.py", "sample\u202e"),
    local("Client/scripts/sample.py", 'sample = "fixture"\npassword = "example"'),
    local("Client/scripts/sample.py", "sample", "application/x-symlink"),
    local("Client/scripts/sample.py", "sample", "application/x-executable"),
    local("Client/scripts/sample.exe", "sample"),
    local("Client/scripts/sample.py.txt", "sample"),
    local("Client/scripts/token.py", "sample"),
    local("Client/scripts/../sample.py", "sample"),
    local("Client/examples/scripts/sample.py", "sample"),
  ];
  for (const file of files) {
    await expect(readSkill([skill(), file], { allowScripts: true })).rejects.toThrow();
  }
  const huge = local("Client/scripts/sample.py", "é".repeat(32_001));
  const read = vi.spyOn(huge, "arrayBuffer");
  await expect(readSkill([skill(), huge], { allowScripts: true })).rejects.toThrow(/64 KB/);
  expect(read).not.toHaveBeenCalled();
  await expect(
    readSkill([skill(), local("Client/scripts/Task.py"), local("Client/scripts/task.py")], {
      allowScripts: true,
    }),
  ).rejects.toThrow();
  const sibling = local("Pack/B/scripts/sample.py", "# For B only");
  const readSibling = vi.spyOn(sibling, "arrayBuffer");
  const [first] = skillFolders([
    local("Pack/A/SKILL.md", text + "\n[example](../B/scripts/sample.py)"),
    local("Pack/B/SKILL.md", text),
    sibling,
  ]);
  await expect(readSkill(first!.files, first)).rejects.toThrow(/reference/);
  expect(readSibling).not.toHaveBeenCalled();
});
