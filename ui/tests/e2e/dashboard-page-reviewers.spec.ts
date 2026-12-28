import type { Locator, Page } from "@playwright/test";
import type { Dashboard, Me, Published, PublishPreview } from "../../src/contracts";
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
