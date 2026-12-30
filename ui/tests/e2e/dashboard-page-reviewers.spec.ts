import type { Locator, Page } from "@playwright/test";
import type {
  Dashboard,
  Me,
  Object as RecordRow,
  PageListGrant,
  PageReviewers,
  Published,
  PublishPreview,
} from "../../src/contracts";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { caller } from "./seed";

async function pair(app: Stage, page: Page, workspace: string) {
  const name = "Review tablet";
  const { code } = (await app.call("devices.pair_start", {
    name,
    role: "member",
    workspaces: [workspace],
  })) as {
    code: string;
  };
  const result = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  const { ok } = (await result.json()) as { ok: { token: string } };
  const call = caller(app.url, ok.token);
  const me = (await call("people.me", {}, workspace)) as Me;
  expect(me.device_id).toBeTruthy();
  await page.addInitScript(
    ([host, ws]) => {
      localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: ws }));
      sessionStorage.setItem("chausar.window-workspace." + host, ws);
    },
    [new URL(app.url).host, workspace] as const,
  );
  await page.goto(app.url + "/#token=" + ok.token);
  return { call, id: me.device_id! };
}

async function draft(app: Stage, workspace: string, text: string, prior?: Dashboard) {
  return (await app.call(
    "dashboards.save",
    {
      id: prior?.id,
      version: prior?.version,
      title: "Sample workshop review",
      pages: [
        {
          id: "review",
          title: "Review notes",
          widgets: [{ id: "agenda", kind: "text", title: "Agenda", options: { text } }],
        },
        {
          id: "private",
          title: "Private worksheet",
          widgets: [{ id: "notes", kind: "text", title: "Materials", options: { text: "Owner worksheet" } }],
        },
      ],
    },
    workspace,
  )) as Dashboard;
}

async function choose(dialog: Locator, page: Page, label: string, option: string | RegExp) {
  await dialog.getByRole("combobox", { name: label }).click();
  await page.getByRole("option", { name: option }).click();
}

test("named devices read one page from the selected version and lose open views on revocation", async ({
  fresh: app,
  page,
  browser,
}) => {
  test.setTimeout(60_000);
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const ws = await app.workspace("Sample print workshop");
  const first = await draft(app, ws, "Early agenda for the owner");
  const second = await draft(app, ws, "Reviewed first agenda", first);
  const current = await draft(app, ws, "Reviewed current agenda", second);
  const path = "/dashboards/" + current.id;
  const target = { id: current.id, page: "review" };
  const recipientContext = await browser.newContext();
  const recipient = await recipientContext.newPage();
  const other = await browser.newPage();
  try {
    const reviewed = await pair(app, recipient, ws);
    const excluded = await pair(app, other, ws);
    const { content } = (await app.call(
      "dashboards.publish_preview",
      { id: current.id },
      ws,
    )) as PublishPreview;
    const publicLink = (await app.call("dashboards.publish", { id: current.id, content }, ws)) as Published;
    expect(await (await fetch(app.url + publicLink.path)).text()).toContain("Reviewed current agenda");
    await other.goto(app.url + path + "?page=private");
    await expect(other.getByText("Owner worksheet", { exact: true })).toBeVisible();

    await app.open(page, path + "?page=review", ws);
    await page.getByRole("button", { name: "More", exact: true }).click();
    await page.getByRole("menuitem", { name: "Page reviewers" }).click();
    const dialog = page.getByRole("dialog", { name: "Page reviewers" });
    await expect(dialog.getByRole("combobox", { name: "First visible version" })).toHaveText(
      `Version ${current.version}`,
    );
    await dialog.getByRole("combobox", { name: "Reviewer device" }).click();
    await expect(page.getByRole("option", { name: new RegExp(excluded.id) })).toBeVisible();
    await page.getByRole("option", { name: new RegExp(reviewed.id) }).click();
    await choose(dialog, page, "First visible version", `Version ${second.version}`);
    await dialog.getByRole("button", { name: "Review grant" }).click();
    await expect(dialog).toContainText(reviewed.id);
    await expect(dialog).toContainText(`from version ${second.version} onward`);
    await expect(dialog).toContainText("restricts the entire dashboard and closes existing public links");
    await expect(excluded.call("dashboards.get", { id: current.id }, ws)).resolves.toMatchObject({
      title: current.title,
    });
    await dialog.getByRole("button", { name: "Grant page access" }).click();
    await expect(dialog.getByRole("status")).toHaveText("Page access granted");
    const grants = dialog.getByRole("region", { name: "Devices with page access" });
    await expect(grants).toContainText(reviewed.id);
    await expect(grants).not.toContainText(excluded.id);
    await expect(other.getByText("Owner worksheet", { exact: true })).toHaveCount(0);
    await expect(reviewed.call("dashboards.list", {}, ws)).resolves.toMatchObject([
      { id: current.id, pages: [{ id: "review" }] },
    ]);
    await expect(excluded.call("dashboards.list", {}, ws)).resolves.toEqual([]);
    const closedLink = await fetch(app.url + publicLink.path);
    expect(closedLink.ok).toBe(false);
    expect(await closedLink.text()).not.toContain("Reviewed current agenda");

    await recipient.goto(app.url + path + "?page=review");
    await expect(recipient.getByText("Reviewed current agenda", { exact: true })).toBeVisible();
    await expect(recipient.getByText("Private worksheet", { exact: true })).toHaveCount(0);
    await expect(
      recipient.getByRole("main").getByRole("button", { name: /^(More|Arrange|Ask about this page)$/ }),
    ).toHaveCount(0);
    await recipient.getByRole("button", { name: "Previous version" }).click();
    await expect(recipient.getByText("Reviewed first agenda", { exact: true })).toBeVisible();
    await expect(recipient.getByRole("button", { name: "Previous version" })).toBeDisabled();
    await expect(
      reviewed.call("dashboards.page_review", { ...target, version: first.version }, ws),
    ).rejects.toThrow();
    await expect(
      reviewed.call("dashboards.page_review", { ...target, page: "private" }, ws),
    ).rejects.toThrow();
    await expect(reviewed.call("dashboards.versions", { id: current.id }, ws)).rejects.toThrow();
    await expect(
      reviewed.call("dashboards.page_reviewers", { ...target, version: current.version }, ws),
    ).rejects.toThrow();

    await dialog.getByLabel("Close", { exact: true }).click();
    await page.getByRole("button", { name: "Share live dashboard" }).click();
    const url = new URL(await page.getByRole("textbox", { name: "Live dashboard link" }).inputValue());
    expect(url.hash).toBe("");
    expect(Object.fromEntries(url.searchParams)).toEqual({ live: "1", workspace: ws, page: "review" });
    await page.keyboard.press("Escape");
    const live = await recipientContext.newPage();
    await live.goto(url.href);
    const show = live.getByRole("dialog", { name: "Dashboard presentation" });
    await expect(show).toContainText("Reviewed current agenda");
    await draft(app, ws, "Next agenda after sharing", current);
    await expect(show).toContainText("Next agenda after sharing");
    await recipient.getByRole("button", { name: "Latest version" }).click();
    await expect(recipient.getByText("Next agenda after sharing", { exact: true })).toBeVisible();

    await page.getByRole("button", { name: "More", exact: true }).click();
    await page.getByRole("menuitem", { name: "Page reviewers" }).click();
    await dialog.getByRole("button", { name: new RegExp(`Remove page access for .*${reviewed.id}`) }).click();
    await expect(dialog).toContainText("The dashboard stays restricted");
    await dialog.getByRole("button", { name: "Remove page access", exact: true }).click();
    await expect(dialog.getByRole("status")).toHaveText("Page access removed");
    await expect(show).toHaveCount(0);
    await expect(live.getByText("This live dashboard is unavailable")).toBeVisible();
    await expect(recipient.getByText("Next agenda after sharing", { exact: true })).toHaveCount(0);
    await expect(reviewed.call("dashboards.get", { id: current.id }, ws)).rejects.toThrow();
    await expect(reviewed.call("workspaces.list")).resolves.toEqual(
      expect.arrayContaining([expect.objectContaining({ id: ws })]),
    );
    await expect(app.call("dashboards.get", { id: current.id }, ws)).resolves.toMatchObject({
      restricted: true,
      published: false,
    });
  } finally {
    await recipientContext.close();
    await other.close();
  }
});

test("Hindi page sharing recovers from a stale reviewed version", async ({ fresh: app, page, browser }) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const ws = await app.workspace("Sample paper workshop");
  const first = await draft(app, ws, "Earlier paper agenda");
  const target = { id: first.id, page: "review" };
  const recipient = await browser.newPage();
  try {
    const reviewed = await pair(app, recipient, ws);
    await page.addInitScript(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
    let release: (() => void) | undefined;
    let writes = 0;
    await page.routeWebSocket("**/rpc", (socket) => {
      const host = socket.connectToServer();
      socket.onMessage((message) => {
        if (JSON.parse(String(message)).op === "dashboards.set_page_reviewer" && ++writes === 1) {
          release = () => host.send(message);
        } else host.send(message);
      });
    });
    await app.open(page, "/dashboards/" + first.id + "?page=review", ws);
    await page.getByRole("button", { name: "और", exact: true }).click();
    await page.getByRole("menuitem", { name: "पेज की समीक्षा करने वाले" }).click();
    const dialog = page.getByRole("dialog", { name: "पेज की समीक्षा करने वाले" });
    await choose(dialog, page, "समीक्षा करने वाला डिवाइस", new RegExp(reviewed.id));
    const review = dialog.getByRole("button", { name: "दी जाने वाली पहुँच देखें" });
    const grant = dialog.getByRole("button", { name: "पेज की पहुँच दें" });
    await review.click();
    await grant.click();
    await expect.poll(() => !!release).toBe(true);
    const second = await draft(app, ws, "Later paper agenda", first);
    release!();
    await expect(dialog.getByRole("alert").first()).toContainText("डैशबोर्ड");
    const latest = (await app.call(
      "dashboards.page_reviewers",
      { ...target, version: second.version },
      ws,
    )) as {
      restricted: boolean;
    };
    expect(latest.restricted).toBe(false);
    expect(writes).toBe(1);
    await expect(dialog.getByRole("combobox", { name: "पहला दिखने वाला संस्करण" })).toHaveText(
      `संस्करण ${second.version}`,
    );
    await review.click();
    await expect(dialog).toContainText(`संस्करण ${second.version} से आगे`);
    await grant.click();
    await expect(dialog.getByRole("status")).toHaveText("पेज की पहुँच दे दी गई");
    await expect(reviewed.call("dashboards.page_review", target, ws)).resolves.toMatchObject({
      first_version: second.version,
    });
    expect(writes).toBe(2);
  } finally {
    await recipient.close();
  }
});

async function dispatchList(app: Stage) {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const ws = await app.workspace("Sample dispatch workshop");
  await app.call(
    "objects.type_save",
    {
      name: "parcel",
      title: "Parcel",
      plural: "Parcels",
      title_field: "name",
      fields: [
        { key: "name", title: "Name", kind: "text", required: true },
        { key: "step", title: "Step", kind: "select", options: ["Open", "Waiting"] },
        { key: "notes", title: "Notes", kind: "text" },
      ],
    },
    ws,
  );
  const row = (await app.call(
    "objects.create",
    {
      type: "parcel",
      fields: { name: "Blue parcel", step: "Open", notes: "Owner note" },
    },
    ws,
  )) as RecordRow;
  const dashboard = (await app.call(
    "dashboards.save",
    {
      title: "Dispatch review",
      pages: [
        {
          id: "review",
          title: "Review notes",
          widgets: [
            {
              id: "steps",
              kind: "records",
              title: "Delivery steps",
              query: { records: { type: "parcel" } },
              options: { columns: ["step"], change: "step" },
            },
          ],
        },
      ],
    },
    ws,
  )) as Dashboard;
  return { ws, row, dashboard };
}

test("a teammate can update one approved field without joining the source workspace", async ({
  fresh: app,
  page,
  browser,
}) => {
  test.setTimeout(60_000);
  const { ws, row, dashboard } = await dispatchList(app);
  const destination = await app.workspace("Collection desk");
  const recipient = await browser.newPage();
  try {
    const reviewed = await pair(app, recipient, destination);
    await app.open(page, `/dashboards/${dashboard.id}?page=review`, ws);
    await page.getByRole("button", { name: "More", exact: true }).click();
    await page.getByRole("menuitem", { name: "Page reviewers" }).click();
    await page.getByRole("button", { name: "One-time field access" }).click();
    const dialog = page.getByRole("dialog", { name: "One-time field access" });
    await choose(dialog, page, "Reviewer device", new RegExp(reviewed.id));
    await choose(dialog, page, "Record and field", /Blue parcel/);
    await dialog.getByRole("checkbox", { name: "Waiting" }).click();
    await dialog.getByRole("button", { name: "Review one change" }).click();
    await expect(dialog).toContainText("Collection desk");
    await expect(dialog).toContainText("Waiting");
    await dialog.getByRole("button", { name: "Grant one change" }).click();
    await expect(page.getByText("Field access granted", { exact: true })).toBeVisible();
    await recipient.goto(app.url + "/dashboards");
    await recipient.getByRole("button", { name: "Review one change" }).click();
    const edit = recipient.getByRole("dialog", { name: "Review one change" });
    await expect(edit).toContainText("Blue parcel");
    await expect(recipient.locator("body")).not.toContainText("Owner note");
    await expect(reviewed.call("objects.get", { id: row.id }, ws)).rejects.toThrow();
    await choose(edit, recipient, "Step", "Waiting");
    await edit.getByRole("button", { name: "Save change" }).click();
    await expect(recipient.getByText("Change saved", { exact: true })).toBeVisible();
    await expect(recipient.getByRole("button", { name: "Review one change" })).toHaveCount(0);
    await expect(reviewed.call("dashboards.shared_fields", {}, destination)).resolves.toEqual([]);
    await expect(app.call("objects.get", { id: row.id }, ws)).resolves.toMatchObject({
      version: row.version + 1,
      fields: { step: "Waiting", notes: "Owner note" },
    });
  } finally {
    await recipient.close();
  }
});

test("a named reviewer edits the selected list until the owner removes that access", async ({
  fresh: app,
  page,
  browser,
}) => {
  test.setTimeout(60_000);
  const { ws, row, dashboard } = await dispatchList(app);
  const target = { id: dashboard.id, page: "review" };
  const path = `/dashboards/${dashboard.id}?page=review`;
  const recipient = await browser.newPage();
  try {
    const reviewed = await pair(app, recipient, ws);
    await app.open(page, path, ws);
    await page.getByRole("button", { name: "More", exact: true }).click();
    await page.getByRole("menuitem", { name: "Page reviewers" }).click();
    const dialog = page.getByRole("dialog", { name: "Page reviewers" });
    await choose(dialog, page, "Reviewer device", new RegExp(reviewed.id));
    await dialog.getByRole("button", { name: "Review grant" }).click();
    await dialog.getByRole("button", { name: "Grant page access" }).click();
    await expect(dialog.getByRole("status")).toHaveText("Page access granted");

    const access = dialog.getByRole("combobox", { name: new RegExp(`List access for .*${reviewed.id}`) });
    await access.click();
    await page.getByRole("option", { name: "Delivery steps (steps), Step (parcel.step)" }).click();
    await expect(dialog).toContainText("Changes affect the original records");
    await choose(dialog, page, "Values this device can set", "Only “Waiting”");
    await dialog.getByRole("button", { name: "Save list access" }).click();
    await expect(dialog.getByRole("status")).toHaveText("List access updated");
    await expect(access).toContainText("Delivery steps (steps), Step (parcel.step)");

    await recipient.goto(app.url + path);
    const edit = recipient.getByRole("button", { name: "Change Step for Blue parcel" });
    await edit.click();
    const change = recipient.getByRole("dialog", { name: "Change Step for Blue parcel" });
    await choose(change, recipient, "New value", "Waiting");
    await change.getByRole("button", { name: "Save change" }).click();
    await expect(change).toHaveCount(0);
    await expect
      .poll(() => app.call("objects.get", { id: row.id }, ws))
      .toMatchObject({
        version: row.version + 1,
        fields: { step: "Waiting", notes: "Owner note" },
      });
    await recipient.reload();
    await expect(edit).toHaveCount(0);
    await expect(recipient.getByText("Waiting", { exact: true })).toBeVisible();
    const review = (await reviewed.call("dashboards.page_review", target, ws)) as { edit: PageListGrant };
    expect(review.edit).toMatchObject({ widget: "steps", field: "step", edit_value: "Waiting" });
    await expect(
      reviewed.call(
        "dashboards.page_update_record",
        {
          grant: review.edit,
          record_id: row.id,
          record_version: row.version + 1,
          value: "Open",
        },
        ws,
      ),
    ).rejects.toThrow();

    await access.click();
    await page.getByRole("option", { name: "Read only" }).click();
    await expect(dialog).toContainText("The device keeps read access to this page");
    await dialog.getByRole("button", { name: "Save list access" }).click();
    await expect(dialog.getByRole("status")).toHaveText("List access updated");
    await recipient.reload();
    await expect(recipient.getByText("Blue parcel", { exact: true })).toBeVisible();
    await expect(edit).toHaveCount(0);
    await expect(
      reviewed.call(
        "dashboards.page_update_record",
        {
          grant: review.edit,
          record_id: row.id,
          record_version: row.version + 1,
          value: "Open",
        },
        ws,
      ),
    ).rejects.toThrow();

    await dialog.getByRole("button", { name: new RegExp(`Remove page access for .*${reviewed.id}`) }).click();
    await dialog.getByRole("button", { name: "Remove page access", exact: true }).click();
    await expect(dialog.getByRole("status")).toHaveText("Page access removed");
    await expect(reviewed.call("dashboards.page_review", target, ws)).rejects.toThrow();
    await expect(app.call("objects.get", { id: row.id }, ws)).resolves.toMatchObject({
      version: row.version + 1,
      fields: { step: "Waiting", notes: "Owner note" },
    });
  } finally {
    await recipient.close();
  }
});

test("a shared report uses the available reading space with a single page title", async ({
  fresh: app,
  page,
}) => {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const ws = await app.workspace("Tea diary");
  const board = await draft(app, ws, "Not for the reviewer");
  const title = "Supplier quotes";
  const report = (await app.call(
    "dashboards.report_save",
    {
      id: board.id,
      version: board.version,
      format: "markdown",
      title,
      body: "## Tea orders\n\nIndigo Tea offered 15 cartons.",
    },
    ws,
  )) as Dashboard;
  const target = {
    id: report.id,
    page: report.pages.find((p) => p.title === title)!.id!,
    version: report.version,
  };
  const member = await pair(app, page, ws);
  const { revision } = (await app.call("dashboards.page_reviewers", target, ws)) as PageReviewers;
  await app.call(
    "dashboards.set_page_reviewer",
    { ...target, revision, device_id: member.id, first_version: report.version },
    ws,
  );
  await page.goto(app.url + "/dashboards/" + report.id + "?page=" + target.page);
  const frame = page.getByRole("region", { name: "Report page" }).locator("iframe");
  for (const width of [1500, 390]) {
    await page.setViewportSize({ width, height: 844 });
    await expect(frame.contentFrame().getByText("Indigo Tea offered 15 cartons.")).toBeVisible();
    await expect(page.getByRole("heading", { name: title, exact: true })).toHaveCount(1);
    await expect.poll(() => frame.evaluate((f) => f.clientHeight)).toBeGreaterThan(400);
    await expect(frame).toHaveAttribute("sandbox", "");
    await expect(page.getByText("Not for the reviewer")).toHaveCount(0);
  }
});
