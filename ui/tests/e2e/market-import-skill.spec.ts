import { mkdir, writeFile } from "node:fs/promises";
import type { Skill } from "../../src/contracts";
import { expect, test } from "./fixtures";

const document =
  "---\nname: Project handoff\ndescription: Review a delivery before launch.\n---\nCheck the agreed scope.";
const single = (body = document) => ({
  name: "SKILL.md",
  mimeType: "text/markdown",
  buffer: Buffer.from(body),
});

test("a skill folder stays local until enabled and never replaces a concurrent creation", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Launch room");
  const other = await app.workspace("Private projects");
  const folder = info.outputPath("delivery");
  const invalid = info.outputPath("invalid");
  const template = "<strong>Review the launch</strong>\n<p>{{ client }}</p>";
  await mkdir(folder + "/references", { recursive: true });
  await writeFile(folder + "/SKILL.md", document + "\nRead [scope](references/scope.md).");
  await writeFile(folder + "/references/scope.md", "Compare the agreed sign-off date.");
  const mine = async (id = ws) =>
    ((await app.call("skills.list", {}, id)) as Skill[]).filter((s) => s.name.startsWith("project-handoff"));
  await app.open(page, "/market?kind=skill", ws);
  const dataUrl = await page.evaluate(() => {
    const canvas = window.document.createElement("canvas");
    canvas.width = 16;
    canvas.height = 12;
    const context = canvas.getContext("2d")!;
    context.fillStyle = "#286a91";
    context.fillRect(0, 0, 16, 12);
    context.fillStyle = "#f3cc55";
    context.fillRect(4, 3, 8, 6);
    return canvas.toDataURL("image/jpeg", 0.8);
  });
  // Chromium can add an ICC profile after the JFIF header. Skills accept only
  // metadata-free images, so omit that segment from the valid test file.
  const encoded = Buffer.from(dataUrl.split(",")[1]!, "base64");
  const next = encoded.readUInt16BE(2) === 0xffe0 ? 4 + encoded.readUInt16BE(4) : 2;
  const jpegBytes =
    encoded.readUInt16BE(next) === 0xffe2
      ? Buffer.concat([
          encoded.subarray(0, next),
          encoded.subarray(next + 2 + encoded.readUInt16BE(next + 2)),
        ])
      : encoded;
  const jpeg = "data:image/jpeg;base64," + jpegBytes.toString("base64");
  await writeFile(folder + "/references/preview.jpg", jpegBytes);
  await writeFile(folder + "/references/template.html", template);
  await mkdir(invalid);
  await writeFile(invalid + "/SKILL.md", document);
  await writeFile(invalid + "/broken.jpg", jpegBytes.subarray(0, jpegBytes.length - 2));
  await page.getByRole("button", { name: "Import skill" }).press("Enter");
  await page.getByLabel("Skill folder", { exact: true }).setInputFiles(invalid);
  await expect(page.getByRole("alert").filter({ hasText: "Use a baseline JPEG" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Install and enable" })).toHaveCount(0);
  await page
    .getByLabel("Skill file", { exact: true })
    .setInputFiles(single(document + "\nRead references/scope.md."));
  await expect(page.getByRole("alert").filter({ hasText: "reference is missing" })).toBeVisible();
  await page.getByLabel("Skill folder", { exact: true }).setInputFiles(folder);
  const review = page.getByRole("dialog", { name: "Review skill" });
  const install = review.getByRole("button", { name: "Install and enable" });
  await expect(install).toBeDisabled();
  const image = review.getByRole("img", { name: "references/preview.jpg" });
  await expect(image).toBeVisible();
  await expect(image).toHaveAttribute("src", jpeg);
  await expect(review.getByText(/JPEG · .* · 16 × 12 pixels/)).toBeVisible();
  await review.getByText("references/template.html", { exact: true }).click();
  await expect(review.locator("pre").filter({ hasText: template })).toBeVisible();
  await expect(review.locator("strong").filter({ hasText: "Review the launch" })).toHaveCount(0);
  await review.getByRole("checkbox", { name: /I reviewed the new or changed images/ }).check();
  await expect(install).toBeEnabled();
  await review.getByText("references/scope.md", { exact: true }).press("Enter");
  await expect(review.getByText("Compare the agreed sign-off date.")).toBeVisible();
  await expect(review.getByText(/Everyone in Launch room/)).toBeVisible();
  expect(await mine()).toEqual([]);
  await page.screenshot({ path: info.outputPath("review.png") });
  await app.call(
    "skills.save",
    { name: "project-handoff", description: "A different skill", body: "Keep this procedure." },
    ws,
  );
  await expect(install).toBeDisabled();
  await review.getByRole("textbox").fill("Project handoff client");
  await expect(review.locator("pre").first()).toContainText("name: project-handoff-client");
  await expect(install).toBeDisabled();
  await review.getByRole("checkbox", { name: /I reviewed the new or changed images/ }).check();
  await expect(install).toBeEnabled();
  await install.click();
  const saved = page.getByRole("dialog", { name: "project-handoff-client" });
  await expect(saved.getByText("Who can use this skill?")).toBeVisible();
  expect((await mine()).map((s) => [s.name, s.state, s.current?.version])).toEqual([
    ["project-handoff", "active", 1],
    ["project-handoff-client", "active", 1],
  ]);
  expect((await mine())[0]?.current?.body).toBe("Keep this procedure.");
  const imported = (await mine()).find((skill) => skill.name === "project-handoff-client")!;
  expect(imported.current?.files).toEqual(
    expect.arrayContaining([
      { path: "references/preview.jpg", text: jpeg },
      { path: "references/template.html", text: template },
    ]),
  );
  expect(
    await app.call("skills.read", { name: imported.name, file: "references/preview.jpg" }, ws),
  ).toMatchObject({
    text: jpeg,
  });
  expect(
    await app.call("skills.read", { name: imported.name, file: "references/template.html" }, ws),
  ).toMatchObject({
    text: template,
  });
  expect(
    await app.call("skills.read", { name: "project-handoff-client", file: "references/scope.md" }, ws),
  ).toMatchObject({ text: "Compare the agreed sign-off date." });
  expect(await mine(other)).toEqual([]);
  await page.keyboard.press("Escape");
  await page.goto(app.url + "/market?view=installed&q=client");
  const local = page.getByRole("region", { name: "Skills from files" });
  await local.getByText("project-handoff-client", { exact: true }).click();
  await expect(saved.getByText(/Check the agreed scope/)).toBeVisible();
  await page.keyboard.press("Escape");
  await local.getByRole("button", { name: "Review files" }).click();
  const reopened = page.getByRole("dialog", { name: "Files for project-handoff-client" });
  await expect(reopened.getByRole("img", { name: "references/preview.jpg" })).toHaveAttribute("src", jpeg);
  await reopened.getByText("references/template.html", { exact: true }).click();
  await expect(reopened.locator("pre").filter({ hasText: template })).toBeVisible();
});

test("the Hindi preview on a phone can be cancelled without saving anything", async ({ page, app }, info) => {
  const ws = await app.workspace("Studio");
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/market?view=sources", ws);
  await page.evaluate(() => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
  });
  await page.reload();
  await page.getByRole("button", { name: "कौशल आयात करें" }).click();
  await page.getByLabel("कौशल की फ़ाइल", { exact: true }).setInputFiles(single());
  const review = page.getByRole("dialog", { name: "कौशल जाँचें" });
  await expect(review.getByRole("button", { name: "इंस्टॉल करके चालू करें" })).toBeEnabled();
  expect(await review.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThan(2);
  await page.screenshot({ path: info.outputPath("hindi.png") });
  await page.keyboard.press("Escape");
  await expect(review).toBeHidden();
  expect(((await app.call("skills.list", {}, ws)) as Skill[]).some((s) => s.name === "project-handoff")).toBe(
    false,
  );
});

test("a paired member cannot import workspace instructions", async ({ app, page }) => {
  const ws = await app.workspace("Team");
  const { code } = (await app.call("devices.pair_start", {
    name: "Reader",
    role: "member",
    workspaces: [ws],
  })) as { code: string };
  const reply = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  const { ok } = (await reply.json()) as { ok: { token: string } };
  await page.goto(app.url + "/#token=" + ok.token);
  await page.goto(app.url + "/market?kind=skill");
  await expect(page.getByRole("button", { name: /^Skills / }).first()).toBeVisible();
  await expect(page.getByRole("button", { name: "Import skill" })).toHaveCount(0);
});

test("a lost receipt leaves one enabled skill and never changes any agent permissions", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Unconfirmed install");
  const profiles = async () => await app.call("agents.list", {}, ws);
  const before = await profiles();
  let attempts = 0;
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    let saved: number | undefined;
    socket.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { id: number; op?: string };
      if (frame.op === "skills.save") {
        attempts++;
        saved = frame.id;
      }
      server.send(message);
    });
    server.onMessage((message) => {
      const frame = JSON.parse(String(message)) as { id?: number; ok?: unknown };
      if (saved !== undefined && saved === frame.id && frame.ok) {
        socket.send(
          JSON.stringify({ id: saved, error: { code: "uncertain", message: "Test connection dropped" } }),
        );
      } else socket.send(message);
    });
  });
  await app.open(page, "/market?kind=skill", ws);
  await page.getByRole("button", { name: "Import skill" }).click();
  await page
    .getByLabel("Skill file", { exact: true })
    .setInputFiles(single(document.replace("description:", "allowed-tools: [files.read]\ndescription:")));
  const review = page.getByRole("dialog", { name: "Review skill" });
  await expect(review.getByText(/No tools or accounts are added/)).toBeVisible();
  const confirm = review.getByRole("button", { name: "Install and enable" });
  await confirm.click();
  await expect(review.getByText(/Installation could not be confirmed/)).toBeVisible();
  await expect(confirm).toBeDisabled();
  await expect(review.getByText(/already in use/)).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.goto(app.url + "/market?view=installed");
  const local = page.getByRole("region", { name: "Skills from files" });
  await expect(local.getByText("project-handoff", { exact: true })).toBeVisible();
  await expect(local.getByText("Enabled", { exact: true }).filter({ visible: true })).toBeVisible();
  expect(attempts).toBe(1);
  expect(await profiles()).toEqual(before);
});

test("pick one skill from a pack, review and repair a folder without changing agents, then restore the original files", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Client work");
  const pack = info.outputPath("pack");
  await mkdir(pack + "/Handoff", { recursive: true });
  await mkdir(pack + "/Checklist");
  await writeFile(pack + "/Handoff/SKILL.md", document);
  await writeFile(pack + "/Handoff/brief.md", "Original brief");
  await writeFile(pack + "/Handoff/stale.txt", "Retired step");
  await writeFile(pack + "/Checklist/SKILL.md", document.replace("Project handoff", "Private list"));
  const repair = info.outputPath("revised");
  await mkdir(repair);
  await writeFile(repair + "/SKILL.md", document);
  await writeFile(repair + "/brief.md", "Revised brief");
  await writeFile(repair + "/launch.md", "New instructions");
  await app.open(page, "/market?kind=skill", ws);
  await page.getByRole("button", { name: "Import skill" }).click();
  const folder = page.getByLabel("Skill folder", { exact: true });
  await folder.setInputFiles(pack);
  const picker = page.getByRole("dialog", { name: "Choose one skill" });
  await picker.getByRole("button", { name: "Handoff" }).press("Enter");
  await page.getByRole("button", { name: "Install and enable" }).click();
  const saved = page.getByRole("dialog", { name: "project-handoff", exact: true });
  await expect(saved.getByText("Who can use this skill?")).toBeVisible();
  const list = async () =>
    ((await app.call("skills.list", {}, ws)) as Skill[]).filter((s) => s.origin === "skill-file");
  const original = (await list())[0]!;
  expect((await list()).map((x) => x.name)).toEqual(["project-handoff"]);
  await app.call("agents.create", { name: "Launch desk", skills: [original.id] }, ws);
  await app.call("agents.create", { name: "Other desk", skills: ["@none"] }, ws);
  const profiles = async () => await app.call("agents.list", {}, ws);
  const before = await profiles();
  await page.goto(app.url + "/market?view=installed");
  await page.getByRole("button", { name: "Review files" }).click();
  const panel = page.getByRole("dialog", { name: "Files for project-handoff" });
  await panel.getByText("brief.md", { exact: true }).click();
  await expect(panel.getByText("Original brief")).toBeVisible();
  await panel.getByRole("button", { name: "Update from file or folder" }).click();
  await folder.setInputFiles(repair);
  const preview = page.getByRole("dialog", { name: "Update project-handoff" });
  const save = preview.getByRole("button", { name: "Save new version" });
  await expect(save).toBeDisabled();
  await expect(preview.getByText(/Can use the new version/)).toContainText("Launch desk");
  await expect(preview.getByText(/Can use the new version/)).not.toContainText("Other desk");
  await expect(preview.getByText("Removed · stale.txt")).toBeVisible();
  await expect(preview.getByText("Added · launch.md")).toBeVisible();
  await preview.getByText("Changed · brief.md").press("Enter");
  await expect(preview.getByText("Original brief")).toBeVisible();
  await expect(preview.getByText("Revised brief")).toBeVisible();
  await preview.getByRole("checkbox").press("Space");
  await page.screenshot({ path: info.outputPath("update.png") });
  await save.click();
  await expect(saved.getByText("Version 2", { exact: true })).toBeVisible();
  expect((await list())[0]).toMatchObject({ id: original.id, current: { version: 2 } });
  expect((await list())[0]?.current?.files.map((f) => f.path).sort()).toEqual(["brief.md", "launch.md"]);
  expect(await profiles()).toEqual(before);
  await saved.getByRole("button", { name: "Go back to this one" }).click();
  await expect.poll(async () => (await list())[0]?.current?.files).toEqual(original.current?.files);
  expect(await profiles()).toEqual(before);
});

test("a competing correction cannot be overwritten or re-enable a disabled skill", async ({ app, page }) => {
  const ws = await app.workspace("Competing work");
  const first = (await app.call("skills.save", { skill_md: document, origin: "skill-file" }, ws)) as Skill;
  await app.open(page, "/market?view=installed", ws);
  const inspect = page.getByRole("button", { name: "Review files" });
  await inspect.click();
  const revise = page.getByRole("button", { name: "Update from file or folder" });
  await revise.click();
  await page.getByLabel("Skill file", { exact: true }).setInputFiles(single(document + "\nCheck again."));
  const save = page.getByRole("button", { name: "Save new version" });
  await expect(save).toBeEnabled();
  await app.call(
    "skills.save",
    { id: first.id, expected_version: 1, skill_md: document + "\nSomeone changed this." },
    ws,
  );
  await expect(page.getByText(/This skill changed/)).toBeVisible();
  await expect(save).toBeDisabled();
  await page.keyboard.press("Escape");
  await app.call("skills.switch", { id: first.id, on: false }, ws);
  await expect(page.getByText("Not enabled", { exact: true }).filter({ visible: true })).toBeVisible();
  await inspect.click();
  await expect(page.getByText(/Only enabled skills/)).toBeVisible();
  await expect(revise).toHaveCount(0);
  expect(await app.call("skills.get", { id: first.id }, ws)).toMatchObject({
    state: "off",
    current: { version: 2 },
  });
});

test("a Hindi document correction keeps references and explicitly confirms any name mismatch", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Studio");
  const files = [{ path: "references/checklist.md", text: "Client approval details." }];
  const first = (await app.call(
    "skills.save",
    { skill_md: document, files, origin: "skill-file" },
    ws,
  )) as Skill;
  await page.setViewportSize({ width: 390, height: 844 });
  await app.open(page, "/market?view=installed", ws);
  await page.evaluate(() => {
    const prefs = JSON.parse(localStorage.getItem("chausar.prefs") ?? "{}");
    localStorage.setItem("chausar.prefs", JSON.stringify({ ...prefs, language: "hi" }));
  });
  await page.reload();
  await page.getByRole("button", { name: "फ़ाइलें जाँचें" }).click();
  await page.getByRole("button", { name: "फ़ाइल या फ़ोल्डर से अपडेट करें" }).click();
  await page
    .getByLabel("कौशल की फ़ाइल", { exact: true })
    .setInputFiles(
      single(document.replace("Project handoff", "Client delivery") + "\nSee references/checklist.md."),
    );
  const dialog = page.getByRole("dialog", { name: "project-handoff अपडेट करें" });
  const save = dialog.getByRole("button", { name: "नया संस्करण सहेजें" });
  await expect(save).toBeDisabled();
  await dialog.getByRole("checkbox", { name: /client-delivery.*project-handoff/ }).check();
  await expect(save).toBeEnabled();
  expect(await dialog.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThan(2);
  await page.screenshot({ path: info.outputPath("correction-hi.png") });
  await save.click();
  await expect(page.getByRole("dialog", { name: "project-handoff", exact: true })).toBeVisible();
  expect(await app.call("skills.get", { id: first.id }, ws)).toMatchObject({
    name: first.name,
    current: { version: 2, files },
  });
});

test("a correction that arrives during save wins over the older preview", async ({ app, page }) => {
  const ws = await app.workspace("Two owners");
  const first = (await app.call("skills.save", { skill_md: document, origin: "skill-file" }, ws)) as Skill;
  const requests: unknown[] = [];
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage(async (message) => {
      const frame = JSON.parse(String(message)) as { op?: string; input?: unknown };
      if (frame.op === "skills.save") {
        requests.push(frame.input);
        await app.call(
          "skills.save",
          { id: first.id, expected_version: 1, skill_md: document + "\nPrefer this." },
          ws,
        );
      }
      server.send(message);
    });
  });
  await app.open(page, "/market?view=installed", ws);
  await page.getByRole("button", { name: "Review files" }).click();
  await page.getByRole("button", { name: "Update from file or folder" }).click();
  await page
    .getByLabel("Skill file", { exact: true })
    .setInputFiles(single(document + "\nOlder correction."));
  const save = page.getByRole("button", { name: "Save new version" });
  await save.click();
  await expect(page.getByText(/This skill changed/)).toBeVisible();
  await expect(save).toBeDisabled();
  expect(requests).toHaveLength(1);
  expect(await app.call("skills.get", { id: first.id }, ws)).toMatchObject({
    current: { version: 2, body: "Check the agreed scope.\nPrefer this." },
  });
});

async function writePack(path: string, folders: Record<string, Record<string, string | Buffer>>) {
  for (const [name, files] of Object.entries(folders)) {
    await mkdir(path + "/" + name, { recursive: true });
    for (const [file, text] of Object.entries(files)) await writeFile(path + "/" + name + "/" + file, text);
  }
}

test("review a pack, choose an update and install, and recover each without changing agent access", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Delivery desk");
  const original = (await app.call(
    "skills.save",
    {
      skill_md: document,
      files: [{ path: "retired.txt", text: "Previous scope." }],
      origin: "skill-file",
    },
    ws,
  )) as Skill;
  await app.call("agents.create", { name: "Assigned desk", skills: [original.id] }, ws);
  await app.call("agents.create", { name: "Restricted desk", skills: ["@none"] }, ws);
  const profiles = await app.call("agents.list", {}, ws);
  const readSkills = async () => (await app.call("skills.list", {}, ws)) as Skill[];
  const beforeReview = await readSkills();
  expect(beforeReview).toContainEqual(original);
  const pack = info.outputPath("delivery-pack");
  await writePack(pack, {
    Handoff: { "SKILL.md": document + "\nRead [scope](scope.txt).", "scope.txt": "Updated scope." },
    Launch: { "SKILL.md": document.replace("Project handoff", "Launch review") },
    Similar: { "SKILL.md": document.replace("Project handoff", "LAUNCH Review") },
    Scripts: { "SKILL.md": document, "prepare.sh": "#!/bin/sh\nexit 0" },
  });
  await app.open(page, "/market?kind=skill", ws);
  await page.getByRole("button", { name: "Import skill" }).click();
  await page.getByLabel("Skill folder", { exact: true }).setInputFiles(pack);
  await page.getByRole("button", { name: "Review all skills in this pack" }).click();
  const review = page.getByRole("dialog", { name: "Review skill pack" });
  const apply = review.getByRole("button", { name: "Apply selected skills" });
  await expect(apply).toBeDisabled();
  await expect(review.getByText(/Use plain text, small PNG images or small WebP images/)).toBeVisible();
  await review
    .locator("summary")
    .filter({ hasText: /^Handoff/ })
    .press("Enter");
  await expect(review.getByText("Removed · retired.txt")).toBeVisible();
  await expect(review.getByText("Added · scope.txt")).toBeVisible();
  await expect(review.getByText(/Can use the new version/)).toContainText("Assigned desk");
  await expect(review.getByText(/Can use the new version/)).not.toContainText("Restricted desk");
  const update = review.getByRole("checkbox", { name: "Update project-handoff to a new version" });
  await expect(update).toBeDisabled();
  await review.getByRole("checkbox", { name: /Leave out the files/ }).check();
  await update.check();
  for (const title of ["Launch", "Similar"]) {
    const row = review
      .locator("li")
      .filter({ has: page.locator("summary").filter({ hasText: new RegExp("^" + title) }) });
    await row.locator("summary").first().press("Enter");
    await row.getByRole("checkbox", { name: "Install and enable launch-review" }).check();
  }
  await expect(review.getByText("Each selected skill needs a different name.")).toBeVisible();
  await expect(apply).toBeDisabled();
  const similar = review
    .locator("li")
    .filter({ has: page.locator("summary").filter({ hasText: /^Similar/ }) });
  await similar.getByRole("checkbox").uncheck();
  expect(await readSkills()).toEqual(beforeReview);
  await apply.click();
  const results = page.getByRole("dialog", { name: "Skill pack results" });
  await expect(results.getByText("Saved 2 of 2 selected skills.")).toBeVisible();
  const updated = (await readSkills()).find((s) => s.id === original.id);
  expect(updated?.current).toMatchObject({
    version: 2,
    files: [{ path: "scope.txt", text: "Updated scope." }],
  });
  await results.getByRole("button", { name: "Turn off launch-review" }).click();
  await expect(results.getByText(/Skill turned off/)).toBeVisible();
  expect((await readSkills()).find((s) => s.name === "launch-review")).toMatchObject({
    state: "off",
    current: { version: 1 },
  });
  await results.getByRole("button", { name: "Review version history" }).click();
  await page.getByRole("button", { name: "Go back to this one" }).click();
  await expect
    .poll(async () => (await readSkills()).find((s) => s.id === original.id)?.current)
    .toEqual(original.current);
  expect(await app.call("agents.list", {}, ws)).toEqual(profiles);
});

test("a pack reports a stale update and keeps the other selected install", async ({ app, page }, info) => {
  const ws = await app.workspace("Competing pack");
  const original = (await app.call("skills.save", { skill_md: document, origin: "skill-file" }, ws)) as Skill;
  const pack = info.outputPath("competing-pack");
  await writePack(pack, {
    Handoff: { "SKILL.md": document + "\nPack change." },
    Launch: { "SKILL.md": document.replace("Project handoff", "Launch review") },
  });
  const attempts: string[] = [];
  await page.routeWebSocket(/.*/, (socket) => {
    const server = socket.connectToServer();
    socket.onMessage(async (message) => {
      const frame = JSON.parse(String(message)) as { op?: string; input?: { id?: string } };
      if (frame.op === "skills.save") {
        attempts.push(frame.input?.id ?? "new");
        if (frame.input?.id === original.id)
          await app.call(
            "skills.save",
            { id: original.id, expected_version: 1, skill_md: document + "\nConcurrent change." },
            ws,
          );
      }
      server.send(message);
    });
  });
  await app.open(page, "/market?kind=skill", ws);
  await page.getByRole("button", { name: "Import skill" }).click();
  await page.getByLabel("Skill folder", { exact: true }).setInputFiles(pack);
  await page.getByRole("button", { name: "Review all skills in this pack" }).click();
  const review = page.getByRole("dialog", { name: "Review skill pack" });
  await review
    .locator("summary")
    .filter({ hasText: /^Handoff/ })
    .press("Enter");
  await review.getByRole("checkbox", { name: "Update project-handoff to a new version" }).check();
  await review
    .locator("summary")
    .filter({ hasText: /^Launch/ })
    .press("Enter");
  await review.getByRole("checkbox", { name: "Install and enable launch-review" }).check();
  await review.getByRole("button", { name: "Apply selected skills" }).click();
  const results = page.getByRole("dialog", { name: "Skill pack results" });
  await expect(results.getByText("Saved 1 of 2 selected skills.")).toBeVisible();
  await expect(results.getByText(/This skill changed/)).toBeVisible();
  await expect(results.getByText("Installed and enabled", { exact: true })).toBeVisible();
  expect(attempts).toEqual([original.id, "new"]);
  expect(await app.call("skills.get", { id: original.id }, ws)).toMatchObject({
    current: { version: 2, body: "Check the agreed scope.\nConcurrent change." },
  });
});

test("a pack with shared files installs, repairs and restores a separate copy for each skill", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Shared pack");
  await app.call("agents.create", { name: "Restricted desk", skills: ["@none"] }, ws);
  const profiles = await app.call("agents.list", {}, ws);
  const pack = info.outputPath("shared-pack");
  // Same dimensions and encoded size, different pixels.
  const first = "UklGRhgAAABXRUJQVlA4TAwAAAAvAAAAAChHPwvV/wA=";
  const second = "UklGRhgAAABXRUJQVlA4TAwAAAAvAAAAAKh5K4rb/wA=";
  // A valid container and dimensions with an undecodable compressed payload.
  const damaged = Buffer.from(first, "base64").fill(0xff, 25);
  const image = "shared/proof.webp";
  const prefix = "data:image/webp;base64,";
  const write = (terms: string, proof: string) =>
    writePack(pack, {
      Damaged: { "SKILL.md": document.replace("Project handoff", "Damaged proof"), "proof.webp": damaged },
      Handoff: { "SKILL.md": document + "\nRead [terms](../shared/terms.md)." },
      Launch: {
        "SKILL.md": document.replace("Project handoff", "Launch review") + "\nRead ../shared/terms.md.",
      },
      shared: {
        "terms.md": terms + " See [dates](dates.txt) and ![proof](proof.webp).",
        "proof.webp": Buffer.from(proof, "base64"),
        "dates.txt": "Friday",
        "spare.csv": "Unused",
      },
    });
  const saved = async (name: string) =>
    ((await app.call("skills.list", {}, ws)) as Skill[]).find((s) => s.name === name)!;
  const text = async (name: string) =>
    ((await app.call("skills.read", { name, file: "shared/terms.md" }, ws)) as { text: string }).text;
  const choose = async () => {
    await app.open(page, "/market?kind=skill", ws);
    await page.getByRole("button", { name: "Import skill" }).click();
    await page.getByLabel("Skill folder", { exact: true }).setInputFiles(pack);
    await page.getByRole("button", { name: "Review all skills in this pack" }).click();
    return page.getByRole("dialog", { name: "Review skill pack" });
  };
  const row = (title: string) =>
    page
      .getByRole("dialog", { name: "Review skill pack" })
      .getByRole("listitem")
      .filter({ has: page.locator("summary").filter({ hasText: new RegExp("^" + title) }) });

  await write("First terms.", first);
  const review = await choose();
  await expect(review.getByText(/Use a still WebP/)).toBeVisible();
  for (const [title, name] of [
    ["Handoff", "project-handoff"],
    ["Launch", "launch-review"],
  ] as const) {
    await row(title).locator("summary").first().press("Enter");
    await expect(row(title).getByText(/Shared files copied into this skill/)).toContainText(
      "shared/terms.md, shared/dates.txt",
    );
    await expect(row(title).getByText("Shared files this skill does not link to · 1")).toBeVisible();
    const install = row(title).getByRole("checkbox", { name: "Install and enable " + name });
    await expect(install).toBeDisabled();
    await expect(row(title).getByText("WebP · 32 bytes · 1 × 1 pixels")).toBeVisible();
    await expect(row(title).getByRole("img", { name: image })).toHaveAttribute("src", prefix + first);
    await row(title)
      .getByRole("checkbox", { name: /I reviewed the new or changed images/ })
      .check();
    await install.check();
  }
  await expect(row("Handoff").locator("pre").first()).toContainText("[terms](shared/terms.md)");
  await page.screenshot({ path: info.outputPath("shared-review.png") });
  await review.getByRole("button", { name: "Apply selected skills" }).click();
  await expect(page.getByText("Saved 2 of 2 selected skills.")).toBeVisible();
  const original = await saved("project-handoff");
  expect(original.current?.body).toContain("[terms](shared/terms.md)");
  expect(original.current?.files.map((f) => f.path)).toEqual(["shared/terms.md", "shared/dates.txt", image]);
  expect(await text("launch-review")).toContain("First terms.");

  await write("Revised terms.", second);
  await choose();
  await row("Handoff").locator("summary").first().press("Enter");
  await expect(row("Handoff").getByText("Changed · shared/terms.md")).toBeVisible();
  await expect(row("Handoff").getByText("Unchanged · shared/dates.txt")).toBeVisible();
  await expect(row("Handoff").getByText("Changed · " + image)).toBeVisible();
  await expect(row("Handoff").getByRole("img", { name: image })).toHaveCount(2);
  await row("Handoff")
    .getByRole("checkbox", { name: /I reviewed the new or changed images/ })
    .check();
  await row("Handoff").getByRole("checkbox", { name: "Update project-handoff to a new version" }).check();
  await page.getByRole("button", { name: "Apply selected skills" }).click();
  await expect(page.getByText("Saved 1 of 1 selected skills.")).toBeVisible();
  expect(await text("project-handoff")).toContain("Revised terms.");
  expect((await saved("project-handoff")).current?.files).toContainEqual({
    path: image,
    text: prefix + second,
  });
  expect((await saved("launch-review")).current?.files).toContainEqual({ path: image, text: prefix + first });
  expect(await text("launch-review")).toContain("First terms.");

  await page.getByRole("button", { name: "Review version history" }).click();
  await page.getByRole("button", { name: "Go back to this one" }).click();
  await expect.poll(async () => (await saved("project-handoff")).current).toEqual(original.current);
  expect(await text("project-handoff")).toContain("First terms.");
  expect(await app.call("agents.list", {}, ws)).toEqual(profiles);
});

test("review a PNG, replace it with a same-size image from a pack and restore its original bytes", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Print shop");
  const path = "assets/icon.png";
  const source = document + "\n![Icon](assets/icon.png)";
  // Two one-pixel RGB files, with identical dimensions and byte counts.
  const first =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGN4r8MAAAMpARxs92ORAAAAAElFTkSuQmCC";
  const second =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4v5EBAARjAbFBspY0AAAAAElFTkSuQmCC";
  const pack = info.outputPath("print-pack");
  const folder = pack + "/Handoff";
  await mkdir(folder + "/assets", { recursive: true });
  await writeFile(folder + "/SKILL.md", source);
  await writeFile(folder + "/" + path, Buffer.from(first, "base64"));
  const read = async () =>
    ((await app.call("skills.read", { name: "project-handoff", file: path }, ws)) as { text: string }).text;
  const choose = async (directory: string) => {
    await app.open(page, "/market?kind=skill", ws);
    await page.getByRole("button", { name: "Import skill" }).click();
    await page.getByLabel("Skill folder", { exact: true }).setInputFiles(directory);
  };
  const confirm = page.getByRole("checkbox", { name: /I reviewed the new or changed images/ });
  await choose(folder);
  const install = page.getByRole("button", { name: "Install and enable", exact: true });
  await expect(install).toBeDisabled();
  await expect(page.getByText("PNG · 69 bytes · 1 × 1 pixels")).toBeVisible();
  await expect(page.getByRole("img", { name: path })).toHaveAttribute(
    "src",
    "data:image/png;base64," + first,
  );
  await confirm.check();
  await install.click();
  await expect(page.getByRole("dialog", { name: "project-handoff", exact: true })).toBeVisible();
  expect(await read()).toBe("data:image/png;base64," + first);
  await page.goto(app.url + "/market?view=installed");
  await page.getByRole("button", { name: "Review files" }).click();
  await expect(page.getByRole("img", { name: path })).toHaveAttribute(
    "src",
    "data:image/png;base64," + first,
  );
  await page.keyboard.press("Escape");

  await writeFile(folder + "/" + path, Buffer.from(second, "base64"));
  await writePack(pack, { Other: { "SKILL.md": document.replace("Project handoff", "Second proof") } });
  await choose(pack);
  await page.getByRole("button", { name: "Review all skills in this pack" }).click();
  const review = page.getByRole("dialog", { name: "Review skill pack" });
  await review
    .locator("summary")
    .filter({ hasText: /^Handoff/ })
    .press("Enter");
  await expect(review.getByText("Changed · " + path)).toBeVisible();
  await expect(review.getByRole("img", { name: path })).toHaveCount(2);
  const update = review.getByRole("checkbox", { name: "Update project-handoff to a new version" });
  await expect(update).toBeDisabled();
  await confirm.check();
  await update.check();
  const apply = review.getByRole("button", { name: "Apply selected skills" });
  await confirm.uncheck();
  await expect(apply).toBeDisabled();
  await confirm.check();
  await update.check();
  await apply.click();
  await page.getByRole("button", { name: "Review version history" }).click();
  expect(await read()).toBe("data:image/png;base64," + second);
  await page.getByRole("button", { name: "Go back to this one" }).click();
  await expect.poll(read).toBe("data:image/png;base64," + first);
});
