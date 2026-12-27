import type { Page } from "@playwright/test";
import type { Dashboard, Device } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { caller } from "./seed";

async function viewer(app: Stage, page: Page, workspaces: string[], name: string) {
  const { code } = (await app.call("devices.pair_start", { name, role: "viewer", workspaces })) as {
    code: string;
  };
  const r = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  const { ok } = (await r.json()) as { ok: { token: string } };
  await page.addInitScript(
    ([host, id]) => localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id })),
    [new URL(app.url).host, workspaces[0]!] as const,
  );
  await page.goto(app.url + "/#token=" + ok.token);
  return caller(app.url, ok.token);
}

async function share(app: Stage, page: Page, ws: string) {
  const d = (await app.call(
    "dashboards.save",
    {
      title: "Daily counter",
      pages: [{ title: "Today", widgets: [{ kind: "stat", title: "All leads", query: { type: "lead" } }] }],
    },
    ws,
  )) as Dashboard;
  await app.open(page, "/dashboards/" + d.id, ws);
  await page.getByRole("button", { name: "Share live dashboard" }).click();
  const url = new URL(await page.getByRole("textbox", { name: "Live dashboard link" }).inputValue());
  expect(url.hash).toBe("");
  expect(url.username).toBe("");
  expect(url.password).toBe("");
  expect(url.origin).toBe(new URL(app.url).origin);
  expect(Object.fromEntries(url.searchParams)).toEqual({ live: "1", workspace: ws, page: d.pages[0]!.id });
  return { url, d };
}

test("live presentations refresh, stay read-only and disappear when the viewer is disconnected", async ({
  page,
  app,
  browser,
}, info) => {
  const ws = await app.workspace("Hall office");
  const paired = await browser.newPage();
  try {
    const call = await viewer(app, paired, [ws], "Hall display");
    const { url, d } = await share(app, page, ws);
    await paired.goto(app.url + "/dashboards/" + d.id);
    await expect(paired.getByRole("region", { name: "All leads" })).toBeVisible();
    await expect(
      paired.getByRole("button", { name: /Share live dashboard|Ask about this page|Arrange/ }),
    ).toHaveCount(0);
    await paired.goto(url.href);
    const show = paired.getByRole("dialog", { name: "Dashboard presentation" });
    const stat = show.getByRole("region", { name: "All leads" });
    await expect(stat).toContainText("0");
    await expect(
      show.getByRole("button", { name: /About All leads|Share live dashboard|Ask about/ }),
    ).toHaveCount(0);
    await app.call("objects.create", { type: "lead", fields: { name: "New lead" } }, ws);
    await expect(stat).toContainText("1", { timeout: 20000 });
    await paired.screenshot({ path: info.outputPath("live.png") });
    await expect(
      call("dashboards.save", { id: d.id, title: "Changed", pages: d.pages, version: d.version }, ws),
    ).rejects.toThrow();
    await expect(call("dashboards.get", { id: d.id }, ws)).resolves.toMatchObject({ title: d.title });
    const remove = page.getByRole("button", { name: "Remove access for Hall display" });
    await remove.click();
    await page.getByRole("button", { name: "Disconnect device" }).click();
    await expect(remove).toHaveCount(0);
    await expect(show).toHaveCount(0);
    await expect(call("dashboards.get", { id: d.id }, ws)).rejects.toThrow();
  } finally {
    await paired.close();
  }
});

test("a live link opens its intended workspace and removing access preserves other workspaces", async ({
  page,
  app,
  browser,
}) => {
  const ws = await app.workspace("North office");
  const other = await app.workspace("West office");
  const paired = await browser.newPage();
  try {
    const call = await viewer(app, paired, [other, ws], "Review tablet");
    const { url, d } = await share(app, page, ws);
    const wrong = new URL(url);
    wrong.searchParams.set("workspace", other);
    await paired.goto(wrong.href);
    await expect(paired.getByText("This live dashboard is unavailable")).toBeVisible();
    await expect(paired.getByText(d.title)).toHaveCount(0);
    await paired.goto(url.href);
    await expect(paired.getByRole("region", { name: "All leads" })).toBeVisible();
    await page.getByRole("button", { name: "Remove access for Review tablet" }).click();
    await page.getByRole("button", { name: "Remove workspace access" }).click();
    await expect(paired.getByText("This live dashboard is unavailable")).toBeVisible({ timeout: 15000 });
    const device = ((await app.call("devices.list")) as Device[]).find(
      (item) => item.name === "Review tablet",
    );
    expect(device?.workspaces).toEqual([other]);
    await expect(call("dashboards.get", { id: d.id }, ws)).rejects.toThrow();
    await expect(call("dashboards.list", {}, other)).resolves.toBeDefined();
    await paired.reload();
    await expect(paired.getByText("This live dashboard is unavailable")).toBeVisible();
    await expect(paired.getByText(d.title)).toHaveCount(0);
    await page.getByRole("button", { name: "Preview live view" }).click();
    await expect(page.getByRole("dialog", { name: "Dashboard presentation" })).toBeVisible();
  } finally {
    await paired.close();
  }
});

test("a paired viewer cannot open live rows after losing record workspace access", async ({
  app,
  page,
  browser,
}) => {
  const here = await app.workspace("Leads");
  const other = await app.workspace("Separate project");
  const paired = await browser.newPage();
  try {
    const call = await viewer(app, paired, [other, here], "Read only tablet");
    await app.call(
      "objects.create",
      { type: "customer", fields: { name: "Private row", city: "Pune", email: "hidden@example.org" } },
      here,
    );
    const d = (await app.call(
      "dashboards.save",
      {
        title: "Workspace leads",
        pages: [
          {
            title: "Today",
            widgets: [
              {
                title: "Contacts",
                kind: "records",
                query: { records: { type: "customer" } },
                options: { columns: ["city"] },
              },
            ],
          },
        ],
      },
      here,
    )) as Dashboard;
    await app.open(page, "/dashboards/" + d.id, here);
    await page.getByRole("button", { name: "Share live dashboard" }).click();
    const url = await page.getByRole("textbox", { name: "Live dashboard link" }).inputValue();
    await paired.goto(url);
    const widget = paired.getByRole("region", { name: "Contacts" });
    await expect(widget).toContainText("Private row");
    await expect(widget).not.toContainText("hidden@example.org");
    await expect(widget.getByRole("button")).toHaveCount(0);
    await page.getByRole("button", { name: "Remove access for Read only tablet" }).click();
    await page.getByRole("button", { name: "Remove workspace access" }).click();
    await expect(paired.getByText("This live dashboard is unavailable")).toBeVisible({ timeout: 15000 });
    await expect(paired.getByText("Private row")).toHaveCount(0);
    await expect(call("objects.query", { type: "customer" }, here)).rejects.toThrow();
    await expect(call("dashboards.data", { id: d.id }, here)).rejects.toThrow();
    await expect(call("dashboards.data", { id: d.id }, other)).rejects.toThrow();
    await paired.reload();
    await expect(paired.getByText("This live dashboard is unavailable")).toBeVisible();
    await expect(paired.getByText("Private row")).toHaveCount(0);
  } finally {
    await paired.close();
  }
});

test("an installed table changes just the reviewed field and a viewer cannot change records", async ({
  app,
  page,
  browser,
}, info) => {
  const prepare = async (ws: string) => {
    await app.call(
      "objects.type_save",
      {
        name: "prospect",
        title: "Prospect",
        plural: "Prospects",
        title_field: "name",
        fields: [
          { key: "name", title: "Name", kind: "text", required: true },
          { key: "step", title: "Step", kind: "select", options: ["Open", "Waiting"] },
          { key: "notes", title: "Staff notes", kind: "text" },
        ],
      },
      ws,
    );
  };
  const source = await app.workspace("Templates");
  const ws = await app.workspace("Follow ups");
  await prepare(source);
  const board = (await app.call(
    "dashboards.save",
    {
      title: "Leads today",
      pages: [
        {
          title: "Open",
          widgets: [
            {
              kind: "records",
              title: "Top contacts",
              query: { records: { type: "prospect" } },
              options: { columns: ["step"], change: "step" },
            },
          ],
        },
      ],
    },
    source,
  )) as Dashboard;
  const out = (await app.call("market.export", { kind: "dashboard", item: board.id }, source)) as {
    text: string;
  };
  const got = (await app.call("market.import", { text: out.text }, ws)) as { id: string; source: string };
  const ref = { kind: "dashboard", id: got.id, source: got.source };
  expect(((await app.call("market.get", ref, ws)) as { blocked: string[] }).blocked).not.toEqual([]);
  await app.open(
    page,
    "/market?panel=package:" + encodeURIComponent("dashboard/" + got.id + "@" + got.source),
    ws,
  );
  const panel = page.getByRole("complementary", { name: "Details" });
  await expect(panel).toContainText("Why it cannot be installed");
  await expect(panel).toContainText("prospect");
  await panel.getByRole("button", { name: "Add a kind of record" }).click();
  const creator = page.getByRole("dialog", { name: "Add a kind of record" });
  await expect(creator).toBeVisible();
  await creator.getByRole("button", { name: "Cancel" }).click();
  await prepare(ws);
  await expect(panel).toContainText("People who can edit records can also change one field from this table.");
  await expect(panel).not.toContainText("Why it cannot be installed");
  const detail = (await app.call("market.get", ref, ws)) as { content: string; blocked: string[] };
  expect(detail.blocked).toEqual([]);
  const installed = (await app.call(
    "market.install",
    { ...ref, content: detail.content, values: {} },
    ws,
  )) as { items: { id: string }[] };
  const path = "/dashboards/" + installed.items[0]!.id;
  const row = (await app.call(
    "objects.create",
    { type: "prospect", fields: { name: "Mint Studio", step: "Open", notes: "Private detail" } },
    ws,
  )) as { id: string };
  const paired = await browser.newPage();
  try {
    await app.open(page, path, ws);
    const widget = page.getByRole("region", { name: "Top contacts" });
    const action = { name: "Change Step for Mint Studio" };
    await expect(widget.getByRole("button", action)).toBeVisible();
    await expect(widget).not.toContainText("Private detail");
    const call = await viewer(app, paired, [ws], "Reception");
    await paired.goto(app.url + path);
    const readonly = paired.getByRole("region", { name: "Top contacts" });
    await expect(readonly).toContainText("Mint Studio");
    await expect(readonly.getByRole("button", action)).toHaveCount(0);
    await expect(call("objects.update", { id: row.id, fields: { step: "Waiting" } }, ws)).rejects.toThrow();
    await widget.getByRole("button", action).click();
    const review = page.getByRole("dialog", action);
    await review.getByRole("combobox").click();
    await page.getByRole("option", { name: "Waiting" }).click();
    await app.call("objects.update", { id: row.id, fields: { notes: "A new detail" } }, ws);
    await expect(review.getByRole("alert")).toContainText("changed");
    await expect(review.getByRole("button", { name: "Save change" })).toBeDisabled();
    await review.getByRole("button", { name: "Cancel" }).click();
    await widget.getByRole("button", action).click();
    await review.getByRole("combobox").click();
    await page.getByRole("option", { name: "Waiting" }).click();
    await expect(page.getByRole("listbox")).toHaveCount(0);
    await page.screenshot({ path: info.outputPath("change.png"), animations: "disabled" });
    await review.getByRole("button", { name: "Save change" }).click();
    await expect(readonly).toContainText("Waiting");
    expect(await app.call("objects.get", { id: row.id }, ws)).toMatchObject({
      fields: { step: "Waiting", notes: "A new detail" },
    });
    await widget.getByRole("button", { name: "About Top contacts" }).click();
    await page.getByRole("menuitem", { name: "Edit live table" }).click();
    const editor = page.getByRole("dialog", { name: "Edit live table" });
    await expect(editor.getByRole("combobox", { name: "Edit directly in the table" })).toContainText("Step");
    await editor.getByRole("checkbox", { name: "Step" }).uncheck();
    await editor.getByRole("button", { name: "Save", exact: true }).click();
    await expect(editor).toHaveCount(0);
    await expect(widget.getByRole("button", action)).toHaveCount(0);
    await page.getByRole("button", { name: "Share live dashboard" }).click();
    await page.getByRole("button", { name: "Remove access for Reception" }).click();
    await page.getByRole("button", { name: "Disconnect device" }).click();
    await expect(readonly).toHaveCount(0);
    await expect(call("dashboards.get", { id: installed.items[0]!.id }, ws)).rejects.toThrow();
  } finally {
    await paired.close();
  }
});
