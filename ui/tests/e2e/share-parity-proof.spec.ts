import type { Page } from "@playwright/test";
import type {
  Dashboard,
  LinkUpdatePreview,
  Me,
  Object as RecordRow,
  PageReview,
  PageReviewers,
  Published,
  PublishPreview,
  ViewResult,
} from "../../src/contracts";
import { viewer } from "./dashboard-viewer";
import { expect, KEYS, test, type Stage } from "./fixtures";
import { pairMember } from "./pair-member";

async function workshop(app: Stage) {
  await app.call("providers.connect", { id: "openai", key: KEYS.good, base_url: app.ai.url });
  const ws = await app.workspace("Sample print counter");
  await app.call(
    "objects.type_save",
    {
      name: "printjob",
      title: "Print job",
      plural: "Print jobs",
      title_field: "name",
      fields: [
        { key: "name", title: "Name", kind: "text", required: true },
        { key: "step", title: "Step", kind: "select", options: ["Queued", "Packed", "Collected"] },
        { key: "note", title: "Note", kind: "text" },
      ],
    },
    ws,
  );
  const add = async (name: string) =>
    (await app.call(
      "objects.create",
      {
        type: "printjob",
        fields: { name, step: "Queued", note: "Counter note" },
      },
      ws,
    )) as RecordRow;
  const save = async (text: string, prior?: Dashboard) =>
    (await app.call(
      "dashboards.save",
      {
        id: prior?.id,
        version: prior?.version,
        title: "Collection schedule",
        pages: [
          {
            id: "pickup",
            title: "Pickup",
            widgets: [
              { id: "hours", kind: "text", title: "Opening hours", options: { text } },
              {
                id: "jobs",
                kind: "records",
                title: "Orders",
                query: { records: { type: "printjob" } },
                options: { columns: ["step"], change: "step" },
              },
            ],
          },
        ],
      },
      ws,
    )) as Dashboard;
  return { ws, add, save };
}

async function openMember(app: Stage, tab: Page, ws: string, token: string) {
  await tab.addInitScript(
    ([host, id]) => {
      localStorage.setItem("chausar.workspace", JSON.stringify({ [host]: id }));
      sessionStorage.setItem("chausar.window-workspace." + host, id);
    },
    [new URL(app.url).host, ws] as const,
  );
  await tab.goto(app.url + "/#token=" + token);
  await expect(tab.getByRole("main").first()).toBeVisible();
}

test("limiting history clears an open old copy and its pending edit for only the chosen device", async ({
  fresh: app,
  page,
  browser,
}) => {
  const { ws, add, save } = await workshop(app);
  const row = await add("Blue notebooks");
  const early = await save("Early collection");
  const current = await save("Afternoon collection", early);
  const target = { id: current.id, page: "pickup" };
  const path = `/dashboards/${current.id}?page=pickup`;
  const ownerTarget = { ...target, version: current.version };
  const desk = await browser.newContext();
  const history = await desk.newPage();
  const editor = await desk.newPage();
  const second = await browser.newPage();
  try {
    const member = await pairMember(app, ws);
    const read = await viewer(app, second, [ws], "Fictional member's desktop");
    const memberId = ((await member.call("people.me", {}, ws)) as Me).device_id!;
    const viewerId = ((await read("people.me", {}, ws)) as Me).device_id!;
    expect(memberId).not.toBe(viewerId);
    const set = async (device_id: string, first_version: number | null, edit = false) => {
      const { revision } = (await app.call("dashboards.page_reviewers", ownerTarget, ws)) as PageReviewers;
      return app.call(
        "dashboards.set_page_reviewer",
        {
          ...ownerTarget,
          revision,
          device_id,
          first_version,
          ...(edit && { edit_widget: "jobs", edit_value: "Packed" }),
        },
        ws,
      );
    };
    await set(memberId, early.version);
    await set(viewerId, early.version);
    await expect(set(viewerId, early.version, true)).rejects.toThrow(/Page access changed/);
    await set(memberId, early.version, true);
    await openMember(app, history, ws, member.token);
    const previous = (tab: Page) => tab.getByRole("button", { name: "Previous version" });
    for (const tab of [history, second]) {
      await tab.goto(app.url + path);
      await expect(tab.getByText("Blue notebooks", { exact: true })).toBeVisible();
      await previous(tab).click();
      await expect(tab.getByText("Early collection", { exact: true })).toBeVisible();
      await expect(tab.getByText("Blue notebooks", { exact: true })).toHaveCount(0);
    }

    await editor.goto(app.url + path);
    const action = editor.getByRole("button", { name: "Change Step for Blue notebooks" });
    await action.click();
    const change = editor.getByRole("dialog", { name: "Change Step for Blue notebooks" });
    const confirm = change.getByRole("button", { name: "Save change" });
    await expect(confirm).toBeEnabled();
    const grant = async () => ((await member.call("dashboards.page_review", target, ws)) as PageReview).edit;
    const pending = { grant: await grant(), record_id: row.id, record_version: row.version, value: "Packed" };
    expect(pending.grant).toMatchObject({ widget: "jobs", field: "step", edit_value: "Packed" });

    await app.open(page, path, ws);
    await page.getByRole("button", { name: "More", exact: true }).click();
    await page.getByRole("menuitem", { name: "Page reviewers" }).click();
    const panel = page.getByRole("dialog", { name: "Page reviewers" });
    await panel.getByRole("combobox", { name: new RegExp("Limit history for .*" + memberId) }).click();
    await page.getByRole("option", { name: `Version ${current.version} onward` }).click();
    await expect(panel).toContainText("List edits will also stop");
    await panel.getByRole("button", { name: "Limit version access" }).click();
    await expect(panel.getByRole("status")).toHaveText("Version access updated");
    await expect(history.getByText("Afternoon collection", { exact: true })).toBeVisible();
    await expect(history.getByText("Early collection", { exact: true })).toHaveCount(0);
    await expect(previous(history)).toHaveCount(0);
    await expect(second.getByText("Early collection", { exact: true })).toBeVisible();
    const old = { ...target, version: early.version };
    await expect(member.call("dashboards.page_review", old, ws)).rejects.toThrow();
    await expect(read("dashboards.page_review", old, ws)).resolves.toMatchObject({ version: early.version });
    await expect(grant()).resolves.toBeUndefined();
    await expect(action).toHaveCount(0);
    await expect(editor.getByRole("button", { name: "Save change", disabled: false })).toHaveCount(0);
    await expect(member.call("dashboards.page_update_record", pending, ws)).rejects.toThrow(
      /record or table changed/,
    );

    // Reissue the same destination on the same unchanged record. Only a new review can commit it.
    await set(memberId, current.version, true);
    await expect(member.call("dashboards.page_update_record", pending, ws)).rejects.toThrow(
      /record or table changed/,
    );
    await editor.reload();
    await action.click();
    await confirm.click();
    await expect(change).toHaveCount(0);
    await expect(app.call("objects.get", { id: row.id }, ws)).resolves.toMatchObject({
      version: row.version + 1,
      fields: { step: "Packed", note: "Counter note" },
    });
    await set(memberId, null);
    await expect(history.getByText("Afternoon collection", { exact: true })).toHaveCount(0);
    await expect(editor.getByText("Blue notebooks", { exact: true })).toHaveCount(0);
    await expect(member.call("dashboards.data", target, ws)).rejects.toThrow();
    await second.getByRole("button", { name: "Latest version" }).click();
    await expect(second.getByText("Packed", { exact: true })).toBeVisible();
  } finally {
    await desk.close();
    await second.close();
  }
});

test("a public URL follows reviewed replacements while the live screen follows saves and the launcher stays version-bound", async ({
  fresh: app,
  page,
  browser,
}) => {
  const { ws, add, save } = await workshop(app);
  await add("Green notebooks");
  const first = await save("Morning pickup");
  const id = { id: first.id };
  const target = { ...id, page: "pickup", version: first.version };
  const desktop = async (version: number) =>
    (await app.call(
      "dashboards.desktop_page",
      {
        target: { ...target, version },
        render: false,
      },
      ws,
    )) as ViewResult;
  const original = await desktop(first.version);
  const installed = { ...target, scope: original.scope };
  const copy = (await app.call(
    "dashboards.desktop_page",
    { target: installed, render: true },
    ws,
  )) as ViewResult;
  expect(copy.records_omitted).toBe(true);
  expect(copy.html).toContain("Morning pickup");
  expect(copy.html).not.toContain("Green notebooks");

  const publish = async () => {
    const { content } = (await app.call("dashboards.publish_preview", id, ws)) as PublishPreview;
    const link = (await app.call("dashboards.publish", { ...id, content }, ws)) as Published;
    expect(link.passcode).toBeFalsy();
    return app.url + link.path;
  };
  const url = await publish();
  const live = await browser.newPage();
  const anonymous = await browser.newPage();
  try {
    await viewer(app, live, [ws], "Counter display");
    await app.open(page, "/dashboards/" + first.id + "?page=pickup", ws);
    await page.getByRole("button", { name: "Share live dashboard" }).click();
    const liveUrl = await page.getByRole("textbox", { name: "Live dashboard link" }).inputValue();
    await page.keyboard.press("Escape");
    expect(new URL(liveUrl).origin).toBe(new URL(app.url).origin);
    await live.goto(liveUrl);
    const show = live.getByRole("dialog", { name: "Dashboard presentation" });
    await expect(show).toContainText("Green notebooks");
    await anonymous.goto(url);
    const publicPage = anonymous.locator("body");
    await expect(publicPage).toContainText("Morning pickup");
    const next = await save("Evening pickup", first);
    await add("Orange notebooks");
    await expect(show).toContainText("Evening pickup");
    await expect(show).toContainText("Orange notebooks");
    await anonymous.reload();
    await expect(publicPage).toContainText("Morning pickup");
    await expect(publicPage).not.toContainText(/Evening pickup|notebooks|Counter note/);

    const renewed = await desktop(next.version);
    expect(renewed.scope).not.toBe(original.scope);
    const advanced = { ...installed, version: next.version };
    await expect(
      app.call(
        "dashboards.desktop_launcher_access",
        {
          targets: [installed, advanced, { ...advanced, scope: renewed.scope }],
        },
        ws,
      ),
    ).resolves.toMatchObject({ current: [false, false, true] });
    await expect(app.call("dashboards.desktop_page", { target: advanced, render: true }, ws)).rejects.toThrow(
      /no longer available/,
    );

    await page.getByRole("main").getByRole("button", { name: "More", exact: true }).click();
    await page.getByRole("menuitem", { name: "Update shared copy" }).click();
    const dialog = page.getByRole("dialog", { name: "Replace the copy at the same link?" });
    await expect(dialog).toContainText("Anyone with this link");
    await expect(dialog).toContainText("Live tables stay in this workspace");
    await expect(dialog.frameLocator("iframe").getByText("Evening pickup")).toBeVisible();
    await dialog.getByRole("checkbox", { name: "I reviewed every page for these readers" }).click();
    await dialog.getByRole("button", { name: "Update shared copy" }).click();
    await expect(dialog).toHaveCount(0);
    await anonymous.reload();
    await expect(anonymous).toHaveURL(url);
    await expect(publicPage).toContainText("Evening pickup");
    await expect(publicPage).not.toContainText(/Morning pickup|notebooks|Counter note/);

    // The replacement link has identical content, but an earlier confirmation belongs to the old audience.
    const pending = (await app.call("dashboards.update_link_preview", id, ws)) as LinkUpdatePreview;
    await app.call("dashboards.unpublish", id, ws);
    const replacement = await publish();
    expect(replacement).not.toBe(url);
    await expect(app.call("dashboards.update_link", { ...id, content: pending.content }, ws)).rejects.toThrow(
      /changed since/,
    );
    expect((await anonymous.request.get(url)).status()).toBe(404);
    await anonymous.goto(replacement);
    await expect(publicPage).toContainText("Evening pickup");
    await expect(publicPage).not.toContainText(/notebooks|Counter note/);
    await expect(show).toContainText("Orange notebooks");
  } finally {
    await anonymous.close();
    await live.close();
  }
});
