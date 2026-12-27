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
  await mkdir(folder + "/references", { recursive: true });
  await writeFile(folder + "/SKILL.md", document + "\nRead [scope](references/scope.md).");
  await writeFile(folder + "/references/scope.md", "Compare the agreed sign-off date.");
  const mine = async (id = ws) =>
    ((await app.call("skills.list", {}, id)) as Skill[]).filter((s) => s.name.startsWith("project-handoff"));
  await app.open(page, "/market?kind=skill", ws);
  await page.getByRole("button", { name: "Import skill" }).press("Enter");
  await page
    .getByLabel("Skill file", { exact: true })
    .setInputFiles(single(document + "\nRead references/scope.md."));
  await expect(page.getByRole("alert").filter({ hasText: "reference is missing" })).toBeVisible();
  await page.getByLabel("Skill folder", { exact: true }).setInputFiles(folder);
  const review = page.getByRole("dialog", { name: "Review skill" });
  const install = review.getByRole("button", { name: "Install and enable" });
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
  await install.click();
  const saved = page.getByRole("dialog", { name: "project-handoff-client" });
  await expect(saved.getByText("Who can use this skill?")).toBeVisible();
  expect((await mine()).map((s) => [s.name, s.state, s.current?.version])).toEqual([
    ["project-handoff", "active", 1],
    ["project-handoff-client", "active", 1],
  ]);
  expect((await mine())[0]?.current?.body).toBe("Keep this procedure.");
  expect(
    await app.call("skills.read", { name: "project-handoff-client", file: "references/scope.md" }, ws),
  ).toMatchObject({ text: "Compare the agreed sign-off date." });
  expect(await mine(other)).toEqual([]);
  await page.keyboard.press("Escape");
  await page.goto(app.url + "/market?view=installed&q=client");
  const local = page.getByRole("region", { name: "Skills from files" });
  await local.getByText("project-handoff-client", { exact: true }).click();
  await expect(saved.getByText(/Check the agreed scope/)).toBeVisible();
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
  await expect(local.getByText("Enabled", { exact: true })).toBeVisible();
  expect(attempts).toBe(1);
  expect(await profiles()).toEqual(before);
});
