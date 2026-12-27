import { readFileSync } from "node:fs";
import type { Agent, AgentBundle } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("preview text on this device, import a restricted helper, review a portable copy, and add it again", async ({
  page,
  app,
}, info) => {
  const ws = await app.workspace("Imports");
  const agents = async () => (await app.call("agents.list", {}, ws)) as Agent[];
  await app.open(page, "/agents", ws);
  // A new workspace creates its lead asynchronously.
  await expect.poll(async () => (await agents()).some((a) => a.lead)).toBe(true);
  const original = await agents();
  const launch = page.getByRole("button", { name: "Import or export agents" });
  await launch.click();
  const upload = (name: string, text: string) =>
    page
      .getByLabel("Agent file", { exact: true })
      .setInputFiles({ name, mimeType: "text/plain", buffer: Buffer.from(text) });
  await upload(
    "SOUL.md",
    "---\nname: Box checker\ncommands: never-run-this\n---\n# Packaging\nCompare material quality. ![image](https://example.invalid/tracker)",
  );
  const review = page.getByRole("dialog", { name: "Review import" });
  await expect(review.getByLabel("Name", { exact: true })).toHaveValue("Box checker");
  await expect(review.locator("img")).toHaveCount(0);
  const instructions = review.getByLabel("Instructions", { exact: true });
  await expect(instructions).not.toHaveValue(/never-run-this/);
  await instructions.fill("Compare packaging costs. Ask before quoting a price.");
  await page.screenshot({ path: info.outputPath("profile.png") });
  expect(await agents()).toHaveLength(original.length);
  await review.getByRole("button", { name: "Add one agent" }).click();
  const added = page.getByRole("dialog", { name: "Agents added" });
  await expect(added).toBeVisible();
  const current = await agents();
  const saved = current.find((a) => a.name === "Box checker")!;
  expect(current).toHaveLength(original.length + 1);
  expect(saved).toMatchObject({
    instructions: "Compare packaging costs. Ask before quoting a price.",
    autonomy: "suggest",
    network: false,
    tools: ["view.show"],
    skills: ["@none"],
  });
  await added.getByRole("button", { name: "Done" }).click();
  await launch.click();
  const popup = page.getByRole("dialog");
  await popup.getByLabel("Agent to export").click();
  await page.getByRole("option", { name: "Box checker", exact: true }).click();
  await popup.getByRole("button", { name: "Review download" }).click();
  await expect(popup.getByLabel("Include model, tool and skill settings")).not.toBeChecked();
  const download = page.waitForEvent("download");
  await popup.getByRole("button", { name: "Download agent" }).click();
  const path = await (await download).path();
  const text = readFileSync(path, "utf8");
  const bundle = JSON.parse(text) as AgentBundle;
  expect(bundle.agents).toHaveLength(1);
  expect(bundle.agents[0]?.skills).toEqual(["@none"]);
  await page.setViewportSize({ width: 390, height: 844 });
  await launch.click();
  await upload("copy.json", text);
  await review.getByLabel("Include model, tool and skill settings").click();
  await review.getByText("Review every setting and skill file").click();
  await expect(review.locator("pre")).toContainText("packaging costs");
  await review.getByRole("button", { name: "Add one agent" }).click();
  await expect(added).toBeVisible();
  expect((await agents()).filter((a) => a.name.startsWith("Box checker"))).toHaveLength(2);
  expect(await app.call("runs.list", {}, ws)).toEqual([]);
});

test("an unrelated or ambiguous file cannot create agents or accidentally export everyone", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Invalid files");
  await app.open(page, "/agents", ws);
  await expect
    .poll(async () => ((await app.call("agents.list", {}, ws)) as Agent[]).some((a) => a.lead))
    .toBe(true);
  const agents = await app.call("agents.list", {}, ws);
  await page.getByRole("button", { name: "Import or export agents" }).click();
  const popup = page.getByRole("dialog");
  await expect(popup.getByRole("button", { name: "Review download" })).toBeDisabled();
  await page.getByLabel("Agent file", { exact: true }).setInputFiles({
    name: "bad.json",
    mimeType: "application/json",
    buffer: Buffer.from(
      JSON.stringify({
        format: "chausar.agents/2",
        agents: [{ agent: { name: "Test" }, skills: ["missing"] }],
      }),
    ),
  });
  await expect(popup.getByRole("alert")).toContainText("Choose an exported");
  await expect(popup.getByRole("button", { name: "Add one agent" })).toHaveCount(0);
  expect(await app.call("agents.list", {}, ws)).toEqual(agents);
});
