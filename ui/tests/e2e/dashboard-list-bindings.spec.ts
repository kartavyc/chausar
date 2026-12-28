import type { Agent, Conversation, Dashboard, Object as RecordRow, QueryResult } from "../../src/contracts";
import { viewer } from "./dashboard-viewer";
import { expect, KEYS, test } from "./fixtures";

const lists = [
  {
    type: "studio_partner",
    title: "Studio partner",
    plural: "Studio partners",
    widget: "Partner follow-up",
    fields: [
      { key: "stage", title: "Partner stage", kind: "select", options: ["Contacted", "Booked"] },
      { key: "ready", title: "Contract signed", kind: "boolean" },
      { key: "city", title: "City", kind: "text" },
    ],
    columns: ["Partner stage", "Contract signed", "City"],
    action: "Partner stage",
    row: {
      name: "Paper Kite Studio",
      stage: "Contacted",
      ready: false,
      city: "Pune",
      note: "Partner-only note",
    },
  },
  {
    type: "studio_workshop",
    title: "Workshop",
    plural: "Workshops",
    widget: "Room readiness",
    fields: [
      { key: "ready", title: "Room ready", kind: "boolean" },
      { key: "room", title: "Room", kind: "text" },
    ],
    columns: ["Room ready", "Room"],
    action: "Room ready",
    row: { name: "Paper Folding", ready: false, room: "Cedar room", note: "Workshop-only note" },
  },
] as const;

test("two agent lists keep their own columns and reviewed edits on the same dashboard", async ({
  fresh: app,
  browser,
  page,
}) => {
  test.slow();
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const ws = await app.workspace("Paper studio");
  const agent = (await app.call("agents.create", { name: "Meera", autonomy: "autonomous" }, ws)) as Agent;
  const chat = (await app.call(
    "conversations.create",
    { kind: "direct", agent_ids: [agent.id] },
    ws,
  )) as Conversation;
  const request = "Make separate lists for our studio partners and workshops.";
  const reply = "Both lists are in Records.";
  app.ai.turns.push({
    when: request,
    steps: [
      ...lists.flatMap((list) => [
        () => ({
          tool: {
            name: "objects.type_save",
            input: {
              name: list.type,
              title: list.title,
              plural: list.plural,
              agent_owned: true,
              title_field: "name",
              fields: [
                { key: "name", title: "Name", kind: "text", required: true },
                ...list.fields,
                { key: "note", title: "Internal note", kind: "text", important: true },
              ],
            },
          },
        }),
        () => ({ tool: { name: "objects.create", input: { type: list.type, fields: list.row } } }),
      ]),
      () => ({ text: reply }),
    ],
  });
  await app.open(page, "/chat/" + chat.id, ws);
  const composer = page.locator("textarea[data-message]").last();
  await composer.fill(request);
  await composer.press("Enter");
  await expect(page.getByText(reply, { exact: true })).toBeVisible();
  for (const list of lists) {
    expect(await app.call("objects.type_get", { name: list.type }, ws)).toMatchObject({
      schema_agent_id: agent.id,
    });
  }

  const board = (await app.call(
    "dashboards.save",
    {
      title: "Studio handover",
      pages: [
        {
          title: "Overview",
          widgets: [
            { id: "welcome", kind: "text", title: "Welcome", options: { text: "Studio handover summary" } },
          ],
        },
      ],
    },
    ws,
  )) as Dashboard;
  const dashboard = { id: board.id };
  const path = "/dashboards/" + board.id;
  for (const list of lists) {
    await page.goto(app.url + "/records");
    await page.getByRole("button", { name: "Agent tables" }).click();
    const gallery = page.getByRole("dialog", { name: "Agent tables" });
    await gallery
      .getByRole("region", { name: list.plural })
      .getByRole("button", { name: "Add live table" })
      .click();
    const picker = page.getByRole("dialog", { name: "Add live table" });
    await picker.getByRole("checkbox", { name: "Internal note" }).uncheck();
    for (const name of list.columns) await picker.getByRole("checkbox", { name, exact: true }).check();
    await picker.getByLabel("Title", { exact: true }).fill(list.widget);
    await picker.getByRole("combobox", { name: "Edit directly in the table" }).click();
    await page.getByRole("option", { name: list.action, exact: true }).click();
    await picker.getByRole("combobox", { name: "Destination" }).click();
    await page.getByRole("option", { name: board.title, exact: true }).click();
    await picker.getByRole("button", { name: "Pin and open" }).click();
    await expect(page.getByRole("region", { name: list.widget })).toContainText(list.row.name);
  }

  const partners = page.getByRole("region", { name: lists[0].widget });
  const workshops = page.getByRole("region", { name: lists[1].widget });
  await expect(partners.getByRole("columnheader")).toHaveText(["Name", ...lists[0].columns, "Last change"]);
  await expect(workshops.getByRole("columnheader")).toHaveText(["Name", ...lists[1].columns, "Last change"]);
  await expect(partners).not.toContainText(lists[1].row.name);
  await expect(workshops).not.toContainText(lists[0].row.name);
  const privateRows = /Paper Kite Studio|Paper Folding|Partner-only note|Workshop-only note|Cedar room/;
  await expect(page.locator("main")).not.toContainText(/Partner-only note|Workshop-only note/);

  const saved = (await app.call("dashboards.get", dashboard, ws)) as Dashboard;
  const widgets = saved.pages[0]!.widgets!.filter((w) => w.kind === "records");
  expect(widgets).toMatchObject([
    {
      query: { records: { type: lists[0].type } },
      options: { columns: ["stage", "ready", "city"], change: "stage" },
    },
    { query: { records: { type: lists[1].type } }, options: { columns: ["ready", "room"], change: "ready" } },
  ]);
  const live = (await app.call("dashboards.data", dashboard, ws)) as Record<string, QueryResult>;
  const partnerRow = live[widgets[0]!.id!]!.rows![0]!;
  const workshopRow = live[widgets[1]!.id!]!.rows![0]!;
  expect(partnerRow.fields).toEqual({ stage: "Contacted", ready: false, city: "Pune" });
  expect(workshopRow.fields).toEqual({ ready: false, room: "Cedar room" });

  const partnerAction = { name: "Change Partner stage for Paper Kite Studio" };
  const workshopAction = { name: "Change Room ready for Paper Folding" };
  const partnerEdit = partners.getByRole("button", partnerAction);
  const workshopEdit = workshops.getByRole("button", workshopAction);
  await expect(
    partners.getByRole("button", { name: "Change Contract signed for Paper Kite Studio" }),
  ).toHaveCount(0);
  const readRow = (row: RecordRow) => app.call("objects.get", { id: row.id }, ws);

  await partnerEdit.click();
  const partnerReview = page.getByRole("dialog", partnerAction);
  await partnerReview.getByRole("combobox", { name: "New value" }).click();
  await page.getByRole("option", { name: "Booked", exact: true }).click();
  await partnerReview.getByRole("button", { name: "Cancel" }).click();
  expect(await readRow(partnerRow)).toMatchObject({ version: partnerRow.version, fields: lists[0].row });

  await partnerEdit.click();
  await partnerReview.getByRole("combobox", { name: "New value" }).click();
  await page.getByRole("option", { name: "Booked", exact: true }).click();
  await partnerReview.getByRole("button", { name: "Save change" }).click();
  await expect(partnerEdit).toHaveText("Booked");
  expect(await readRow(workshopRow)).toMatchObject({ version: workshopRow.version, fields: lists[1].row });

  await workshopEdit.click();
  const workshopReview = page.getByRole("dialog", workshopAction);
  await workshopReview.getByRole("button", { name: "Save change" }).click();
  await expect(workshopEdit).toHaveText("Yes");

  await app.kill();
  await app.restart();
  await page.reload();
  await expect(partnerEdit).toHaveText("Booked");
  await expect(workshopEdit).toHaveText("Yes");
  expect(await readRow(partnerRow)).toMatchObject({ fields: { ...lists[0].row, stage: "Booked" } });
  expect(await readRow(workshopRow)).toMatchObject({ fields: { ...lists[1].row, ready: true } });

  for (const op of ["dashboards.publish_preview", "dashboards.export", "dashboards.snapshot"]) {
    const output = JSON.stringify(await app.call(op, dashboard, ws));
    expect(output).toContain("Studio handover summary");
    expect(output).not.toMatch(privateRows);
  }

  const paired = await browser.newPage();
  try {
    const call = await viewer(app, paired, [ws], "Studio viewer");
    await paired.goto(app.url + path);
    for (const [index, list] of lists.entries()) {
      const card = paired.getByRole("region", { name: list.widget });
      await expect(card).toContainText(list.row.name);
      await expect(card.getByRole("button", index === 0 ? partnerAction : workshopAction)).toHaveCount(0);
    }
    await expect(paired.locator("main")).not.toContainText(/Partner-only note|Workshop-only note/);
    await expect(
      call("objects.update", { id: workshopRow.id, fields: { ready: false } }, ws),
    ).rejects.toThrow();
  } finally {
    await paired.close();
  }
});
