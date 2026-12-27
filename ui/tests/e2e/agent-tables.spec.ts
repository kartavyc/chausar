import type { Agent, Conversation, TypeDef } from "../../src/contracts";
import { expect, test } from "./fixtures";

test("an agent creates a shared table and the owner puts it to work on a dashboard", async ({
  app,
  page,
}, info) => {
  const ws = await app.workspace("Studio team");
  const maker = (await app.call("agents.create", { name: "Meera", autonomy: "autonomous" }, ws)) as Agent;
  const c = (await app.call(
    "conversations.create",
    { title: "Partner data", agent_ids: [maker.id], kind: "direct" },
    ws,
  )) as Conversation;
  const when = "Keep a table of all studio partners";
  app.ai.turns.push({
    when,
    steps: [
      () => ({
        tool: {
          name: "objects.type_save",
          input: {
            name: "partner",
            title: "Partner",
            plural: "Partners",
            agent_owned: true,
            title_field: "name",
            fields: [
              { key: "name", title: "Partner name", kind: "text", required: true },
              { key: "city", title: "City", kind: "text", important: true },
            ],
          },
        },
      }),
      () => ({
        tool: {
          name: "objects.create",
          input: { type: "partner", fields: { name: "Red Studio", city: "Delhi" } },
        },
      }),
      () => ({ text: "Saved the studio." }),
    ],
  });
  await app.call("messages.send", { conversation_id: c.id, text: when }, ws);
  await expect
    .poll(
      async () =>
        ((await app.call("objects.types", {}, ws)) as TypeDef[]).find((k) => k.name === "partner")
          ?.schema_agent_id,
    )
    .toBe(maker.id);
  await app.open(page, "/records", ws);
  await page.getByRole("button", { name: "Agent tables" }).click();
  const gallery = page.getByRole("dialog", { name: "Agent tables" });
  await expect(gallery).toContainText("Made by Meera");
  await gallery.getByPlaceholder("Find a table, agent or field").fill("unrelated");
  await expect(gallery).toContainText("Nothing matches");
  await gallery.getByPlaceholder("Find a table, agent or field").fill("city");
  await page.screenshot({ path: info.outputPath("gallery.png") });
  await gallery.getByRole("button", { name: "Open table" }).click();
  await expect(page).toHaveURL(/records.*type=partner/);
  await expect(page.getByRole("table").first()).toContainText("Red Studio");
  await expect(page.getByText("Made by Meera", { exact: true })).toBeVisible();
  await page.setViewportSize({ width: 390, height: 840 });
  await page.getByRole("button", { name: "Agent tables" }).click();
  await expect(gallery).toBeVisible();
  await page.screenshot({ path: info.outputPath("mobile.png"), animations: "disabled" });
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await gallery.getByRole("button", { name: "Add live table" }).click();
  const pin = page.getByRole("dialog", { name: "Add live table" });
  await pin.getByLabel("Dashboard name").fill("Partner tracker");
  await pin.getByRole("button", { name: "Create and open" }).click();
  const view = page.getByRole("region", { name: "Partners" });
  await expect(view).toContainText("Red Studio");
  await expect(view).toContainText("Delhi");
  await view.getByRole("button", { name: "Add a partner" }).click();
  const form = page.getByRole("dialog");
  await form.getByLabel("Partner name").fill("Green Studio");
  await form.getByLabel("City").fill("Pune");
  await form.getByRole("button", { name: "Add", exact: true }).click();
  const details = page.getByRole("dialog", { name: "Details" });
  await expect(details).toContainText("Green Studio");
  await details.getByRole("button", { name: "Change", exact: true }).click();
  const edit = page.getByRole("dialog", { name: "Change this partner" });
  await edit.getByLabel("City").fill("Mumbai");
  await edit.getByRole("button", { name: "Save", exact: true }).click();
  await expect(details).toContainText("Mumbai");
  await details.getByRole("button", { name: "Close panel" }).click();
  await expect(view).toContainText("Green Studio");
  await page.reload();
  await expect(view).toContainText("Mumbai");
});
test("starting a table gives the owner an editable request and never overwrites a chat draft", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("No tables yet");
  await app.open(page, "/records", ws);
  await page.getByRole("button", { name: "Agent tables" }).click();
  await page.getByRole("button", { name: "Ask for a table" }).click();
  const box = page.getByRole("textbox", { name: /Message Chausar/ });
  await expect(box).toHaveValue(/table you maintain/);
  await box.fill("Keep these notes intact");
  await page.goto(app.url + "/records");
  await page.getByRole("button", { name: "Agent tables" }).click();
  await page.getByRole("button", { name: "Resume draft" }).click();
  await expect(box).toHaveValue("Keep these notes intact");
  expect(await app.call("conversations.list", {}, ws)).toEqual([]);
});
