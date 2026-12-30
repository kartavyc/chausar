import type { Agent, Conversation, TypeDef } from "../../src/contracts";
import { desktopComputers } from "./computers";
import { type Stage, expect, test } from "./fixtures";
import { pairMember } from "./pair-member";

async function studio(app: Stage) {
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
  return { ws, maker, chat: c.id };
}

test("an agent creates a shared table and the owner puts it to work on a dashboard", async ({
  app,
  page,
}, info) => {
  const { ws } = await studio(app);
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

test("agent settings open only this creator’s tables, live rows and a way back", async ({ app, page }) => {
  const { ws, maker, chat } = await studio(app);
  const other = (await app.call("agents.create", { name: "Dolly" }, ws)) as Agent;
  await app.open(page, `/chat/${chat}?panel=agent-settings:${maker.id}&agentTab=${maker.id}:manage`, ws);
  await page.getByRole("link", { name: "Agent tables", exact: true }).click();
  await expect(page.getByText("Made by Meera", { exact: true })).toBeVisible();
  await page.getByRole("link", { name: /Partners.*Partner name/ }).click();
  const table = page.getByRole("table", { name: "Partners" });
  await expect(table).toContainText("Red Studio");
  await app.call(
    "objects.create",
    { type: "partner", fields: { name: "Indigo Studio", city: "Gurugram" } },
    ws,
  );
  await expect(table).toContainText("Gurugram");
  await page.reload();
  await expect(table).toContainText("Indigo Studio");
  await page.getByRole("link", { name: "Back to agent tables" }).click();
  await expect(page.getByRole("link", { name: /Partners/ })).toBeVisible();
  await page.goto(app.url + `/agents/${other.id}?tab=tables&table=partner`);
  await expect(page.getByText("This table is unavailable.")).toBeVisible();
  await expect(table).toHaveCount(0);
  await page.getByRole("link", { name: "Back to agent tables" }).click();
  await expect(page.getByText("Dolly has not made any tables yet.")).toBeVisible();

  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.goto(app.url + `/agents/${maker.id}?tab=tables&table=partner`);
  await expect(page.getByRole("link", { name: "एजेंट की तालिकाओं पर वापस जाएँ" })).toBeVisible();
  await expect(table).toContainText("Indigo Studio");
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test("an owner shares a table link with one namesake and takes it back after restart and loss of access", async ({
  app,
  page,
}) => {
  test.setTimeout(90000);
  const { ws, maker } = await studio(app);
  const archived = (await app.call("agents.create", { name: "Neha", role: "Events" }, ws)) as Agent;
  await app.call("agents.archive", { id: archived.id }, ws);
  const recipient = (await app.call("agents.create", { name: "Neha", role: "Accounts" }, ws)) as Agent;
  await app.call("agents.create", { name: "No searches", tools: ["objects.types"] }, ws);
  const elsewhere = await app.workspace("Other studio");
  await app.call("agents.create", { name: "Outside" }, elsewhere);
  const path = (id: string) => `/agents/${id}?tab=tables&table=partner`;
  const review = () => app.call("objects.table_links", {}, ws);
  const permissions = await app.call("permissions.list", {}, ws);
  await app.open(page, path(maker.id), ws);
  const panel = page.getByRole("region", { name: "Table links" });
  await panel.getByRole("button", { name: "Share table" }).click();
  const picker = page.getByRole("dialog", { name: "Share table" });
  await expect(picker).not.toContainText("No searches");
  await expect(picker).not.toContainText("Outside");
  await expect(picker).not.toContainText("Events");
  await picker.getByRole("searchbox").fill("Neha");
  await picker.getByRole("button", { name: /Neha.*Accounts/ }).click();
  const confirm = picker.getByRole("button", { name: "Share link" });
  await app.call("agents.update", { id: recipient.id, name: "Ritu" }, ws);
  await expect(picker.getByRole("alert")).toContainText("The table or agent changed");
  await expect(confirm).toBeDisabled();
  await picker.getByRole("button", { name: "Cancel" }).click();
  await expect(picker).toHaveCount(0);
  await app.call("agents.update", { id: recipient.id, name: "Neha" }, ws);
  await panel.getByRole("button", { name: "Share table" }).click();
  await picker.getByRole("button", { name: /Neha.*Accounts/ }).click();
  await confirm.click();
  await expect(panel.getByRole("link", { name: /Neha.*Accounts/ })).toBeVisible();
  expect(await review()).toMatchObject({ tables: { partner: { recipients: [recipient.id] } } });
  expect(await app.call("objects.table_links", {}, elsewhere)).toMatchObject({ tables: {} });
  expect(await app.call("permissions.list", {}, ws)).toEqual(permissions);
  await panel.getByRole("link", { name: /Neha.*Accounts/ }).click();
  await expect(page).toHaveURL(app.url + path(recipient.id));
  await expect(page.getByRole("table", { name: "Partners" })).toContainText("Red Studio");
  await page.goto("about:blank");
  await app.kill();
  await app.restart();
  await page.goto(app.url + `/agents/${recipient.id}?tab=tables`);
  await expect(page.getByText(/Shared with Neha.*Accounts/)).toBeVisible();
  await page.getByRole("link", { name: /Partners.*Made by Meera/ }).click();
  await expect(page.getByRole("table", { name: "Partners" })).toContainText("Delhi");
  await app.call(
    "permissions.save",
    {
      policy: {
        title: "Require review",
        rule: "ask",
        scope: { tools: ["objects.query"], agent_ids: [recipient.id] },
      },
    },
    ws,
  );
  await expect(panel).toContainText("needs permission");
  await panel.getByRole("button", { name: "Remove link" }).click();
  const remove = page.getByRole("dialog", { name: "Remove table link?" });
  await remove.getByRole("button", { name: "Cancel" }).click();
  expect(await review()).toMatchObject({ tables: { partner: { recipients: [recipient.id] } } });
  await panel.getByRole("button", { name: "Remove link" }).click();
  await remove.getByRole("button", { name: "Remove link" }).click();
  await expect(page.getByText(/has not made any tables/)).toBeVisible();
  await page.goto(app.url + path(recipient.id));
  await expect(page.getByText("This table is unavailable.")).toBeVisible();
  await page.goto(app.url + path(maker.id));
  await expect(page.getByRole("table", { name: "Partners" })).toContainText("Red Studio");
  await expect(panel).toContainText("No links shared yet.");
  await panel.getByRole("button", { name: "Share table" }).click();
  await expect(picker).not.toContainText("Neha");
});

test("a paired member following the owner’s settings link sees no table controls", async ({ app, page }) => {
  const { ws, maker } = await studio(app);
  const member = await pairMember(app, ws);
  await desktopComputers(page, { url: app.url, token: member.token }, ws, []);
  await page.goto("http://tauri.localhost/agents/" + maker.id + "?tab=tables&table=partner");
  await expect(page.getByText("Agent settings are unavailable here.")).toBeVisible();
  await expect(page.getByRole("radio", { name: "Agent tables" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Share table" })).toHaveCount(0);
  await expect(page.getByRole("button", { name: /Archive table|Restore table/ })).toHaveCount(0);
  await expect(page.getByText("Red Studio")).toHaveCount(0);
});

test("the owner reviews a table archive and restores it after restart on a narrow screen", async ({
  app,
  page,
}) => {
  test.setTimeout(90000);
  const { ws, maker } = await studio(app);
  const recipient = (await app.call("agents.create", { name: "Tara", role: "Accounts" }, ws)) as Agent;
  const path = (id: string) => `/agents/${id}?tab=tables&table=partner`;
  await app.call(
    "objects.set_table_link",
    {
      workspace_id: ws,
      table: "partner",
      creator_id: maker.id,
      creator_name: maker.name,
      recipient_id: recipient.id,
      recipient_name: recipient.name,
      version: 1,
      revision: "",
      share: true,
    },
    ws,
  );
  const old = (await app.call("objects.create", { type: "partner", fields: { name: "Earlier" } }, ws)) as {
    id: string;
  };
  await app.call("objects.archive", { id: old.id }, ws);
  await app.open(page, path(recipient.id), ws);
  const table = page.getByRole("table", { name: "Partners" });
  await expect(table).toContainText("Red Studio");
  const archive = page.getByRole("button", { name: "Archive table", exact: true });
  await expect(archive).toHaveCount(0);
  await page.goto(app.url + path(maker.id));
  await archive.click();
  const dialog = page.getByRole("dialog", { name: "Archive table?" });
  await expect(dialog).toContainText("Made by " + maker.name);
  await expect(dialog).toContainText("Active records · 1");
  await expect(dialog).toContainText("Archived records · 1");
  await expect(dialog).toContainText("Saved agent links · 1");
  await app.call("objects.create", { type: "partner", fields: { name: "New Studio" } }, ws);
  await expect(dialog.getByRole("alert")).toContainText("Close this window and review again.");
  const confirm = dialog.getByRole("button", { name: "Archive table" });
  await expect(confirm).toBeDisabled();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(table).toContainText("New Studio");
  await archive.click();
  await expect(dialog).toContainText("Active records · 2");
  await confirm.click();
  await expect(page.getByText("This table is archived.", { exact: false })).toBeVisible();
  await expect(table).toHaveCount(0);
  await expect(page.getByRole("button", { name: "Share table" })).toHaveCount(0);
  await page.goto(app.url + path(recipient.id));
  await expect(page.getByText("This table is unavailable.")).toBeVisible();
  await page.goto(app.url + "/records?type=partner");
  await expect(page.getByText("This table is unavailable.")).toBeVisible();
  await page.getByRole("button", { name: "Agent tables" }).click();
  await expect(page.getByRole("region", { name: "Archived tables" })).toContainText("Partners");
  await page.goto("about:blank");
  await app.kill();
  await app.restart();
  await page.setViewportSize({ width: 390, height: 844 });
  await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
  await page.goto(app.url + `/agents/${maker.id}?tab=tables`);
  const archived = page.getByRole("region", { name: "संग्रह में रखी तालिकाएँ" });
  await archived.getByRole("link", { name: /Partners/ }).click();
  await page.getByRole("button", { name: "तालिका वापस लाएँ" }).click();
  const restore = page.getByRole("dialog", { name: "तालिका वापस लाएँ?" });
  await expect(restore).toContainText("सक्रिय रिकॉर्ड · 2");
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await restore.getByRole("button", { name: "तालिका वापस लाएँ" }).click();
  await expect(table).toContainText("Red Studio");
  await expect(table).toContainText("New Studio");
  await expect(table).not.toContainText("Earlier");
  await page.goto(app.url + path(recipient.id));
  await expect(table).toContainText("Red Studio");
  expect(await app.call("objects.type_get", { name: "partner" }, ws)).toMatchObject({
    schema_agent_id: maker.id,
    version: 1,
  });
});
