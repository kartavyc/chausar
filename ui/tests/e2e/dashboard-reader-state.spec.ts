import type { Page } from "@playwright/test";
import type { Dashboard, Pairing, Published } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { joinReader, readerTeam } from "./paired-readers";

async function saveBoard(app: Stage, workspace: string) {
  return (await app.call(
    "dashboards.save",
    {
      title: "Handover",
      pages: [
        {
          id: "arrival",
          title: "Arrival",
          widgets: [{ kind: "text", title: "Doors", options: { text: "Use the side entrance." } }],
        },
        {
          id: "followup",
          title: "Follow-up",
          widgets: [{ kind: "text", title: "Calls", options: { text: "Call on Tuesday." } }],
        },
      ],
    },
    workspace,
  )) as Dashboard;
}

async function publish(app: Stage, workspace: string, board: Dashboard, protection?: "day") {
  const input = { id: board.id, protection };
  const preview = (await app.call("dashboards.publish_preview", input, workspace)) as { content: string };
  return (await app.call(
    "dashboards.publish",
    { ...input, content: preview.content },
    workspace,
  )) as Published;
}

async function pair(app: Stage, input: object) {
  const { code } = (await app.call("devices.pair_start", input)) as Pairing;
  const response = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code }),
  });
  expect(response.ok).toBeTruthy();
  const { ok } = (await response.json()) as { ok: { token: string; device_id: string } };
  return ok;
}

async function connect(page: Page, app: Stage, token: string) {
  await page.goto(app.url + "/#token=" + token);
  await expect(page).toHaveURL(app.url + "/");
}

async function choose(page: Page, name: string) {
  const select = page.getByRole("combobox", { name: "Page", exact: true });
  await select.selectOption({ label: name });
  await expect(page.getByRole("textbox", { name: "Private note" })).toBeVisible();
}

const note = (page: Page) => page.getByRole("textbox", { name: "Private note" });
const check = (page: Page) => page.getByRole("checkbox", { name: "Mark as checked" });

test("linked readers sync private notes and checkmarks across devices, edits and renewed links", async ({
  fresh: app,
  browser,
  page: first,
}) => {
  const team = await readerTeam(app);
  const ws = team.shared_id;
  const invite = { name: team.first_name, team_id: team.id, role: "member", workspaces: [ws, team.first_id] };
  const one = await pair(app, invite);
  const two = await pair(app, { ...invite, additional_device_for: one.device_id });
  const viewer = await pair(app, { name: team.first_name, role: "viewer", workspaces: [ws] });
  const d = await saveBoard(app, ws);
  const share = await publish(app, ws, d);
  const path = app.url + share.path;
  const second = await browser.newPage();
  const other = await browser.newPage();
  try {
    await Promise.all([
      connect(first, app, one.token),
      connect(second, app, two.token),
      connect(other, app, viewer.token),
    ]);
    await Promise.all([first.goto(path), second.goto(path), other.goto(path)]);
    await Promise.all([choose(first, "Arrival"), choose(second, "Arrival"), choose(other, "Arrival")]);
    await note(first).fill("Remember the side entrance");
    await first.getByRole("button", { name: "Save note" }).click();
    await expect(first.getByRole("status")).toHaveText("Saved");
    await check(first).check();

    await second.bringToFront();
    await expect(note(second)).toHaveValue("Remember the side entrance");
    await expect(check(second)).toBeChecked();
    await expect(note(other)).toHaveValue("");
    await expect(check(other)).not.toBeChecked();
    await note(other).fill("Viewer's separate note");
    await other.getByRole("button", { name: "Save note" }).click();
    await expect(other.getByRole("status")).toHaveText("Saved");

    await note(second).fill("My unsaved draft");
    await note(first).fill("Edited on the first device");
    await first.getByRole("button", { name: "Save note" }).click();
    await expect(first.getByRole("status")).toHaveText("Saved");
    await second.getByRole("button", { name: "Save note" }).click();
    await expect(second.getByText("Edited on the first device", { exact: true })).toBeVisible();
    await expect(note(second)).toHaveValue("My unsaved draft");
    await second.getByRole("button", { name: "Keep my edit" }).click();
    await expect(second.getByRole("status")).toHaveText("Saved");
    await choose(first, "Follow-up");
    await expect(note(first)).toHaveValue("");
    await expect(check(first)).not.toBeChecked();

    await app.kill();
    await app.restart();
    await second.goto(path);
    await choose(second, "Arrival");
    await expect(note(second)).toHaveValue("My unsaved draft");
    await expect(check(second)).toBeChecked();

    const changed = (await app.call(
      "dashboards.save",
      {
        id: d.id,
        version: d.version,
        title: "Revised handover",
        pages: [d.pages[1], { ...d.pages[0], title: "New arrival title" }],
      },
      ws,
    )) as Dashboard;
    await app.call("dashboards.unpublish", { id: d.id }, ws);
    await second.bringToFront();
    await expect(second.getByRole("status")).toHaveText("This shared link is no longer available.");
    await expect(note(second)).toBeHidden();
    expect((await second.request.get(path)).status()).toBe(404);

    const updated = await publish(app, ws, changed);
    await second.goto(app.url + updated.path);
    await choose(second, "New arrival title");
    await expect(note(second)).toHaveValue("My unsaved draft");
    await expect(check(second)).toBeChecked();
    await other.goto(app.url + updated.path);
    await choose(other, "New arrival title");
    await expect(note(other)).toHaveValue("Viewer's separate note");
    await expect(check(other)).not.toBeChecked();
  } finally {
    await Promise.all([second.close(), other.close()]);
  }
});

test("passcode readers still need their own sign-in, and private controls use Hindi", async ({
  fresh: app,
  browser,
  page,
}) => {
  const ws = await app.workspace("Private handover");
  const d = await saveBoard(app, ws);
  const share = await publish(app, ws, d, "day");
  const url = app.url + share.path;
  const anonymous = await browser.newPage();
  const unlock = async (target: Page) => {
    await target.goto(url);
    await target.getByLabel("Passcode", { exact: true }).fill(share.passcode!);
    await target.getByRole("button", { name: "View dashboard" }).click();
    await expect(target.getByText("Use the side entrance.", { exact: true })).toBeVisible();
  };

  try {
    await unlock(anonymous);
    await expect(anonymous.getByRole("link", { name: "Connect this browser to Chausar" })).toBeVisible();
    await expect(note(anonymous)).toBeHidden();
    const unauthenticated = await anonymous.request.post(app.url + "/api/op/dashboards.reader_state", {
      data: { token: share.token, page: "overview" },
    });
    expect(unauthenticated.status()).toBe(401);

    const reader = await pair(app, { name: "Reading browser", role: "viewer", workspaces: [ws] });
    await connect(page, app, reader.token);
    await page.evaluate(() => localStorage.setItem("chausar.prefs", JSON.stringify({ language: "hi" })));
    await unlock(page);
    await expect(page.getByRole("heading", { name: "आपके निजी नोट और सही के निशान" })).toBeVisible();
    await page.getByRole("textbox", { name: "निजी नोट" }).fill("निजी समीक्षा");
    await page.getByRole("button", { name: "नोट सहेजें" }).click();
    await expect(page.getByRole("status")).toHaveText("सहेज दिया");
    await expect(anonymous.getByText("निजी समीक्षा")).toHaveCount(0);
  } finally {
    await anonymous.close();
  }
});

test("linked readers sync in both directions and a revoked login loses only its private controls", async ({
  fresh: app,
  browser,
  page: first,
}) => {
  const team = await readerTeam(app);
  const ws = team.shared_id;
  const board = await saveBoard(app, ws);
  const share = await publish(app, ws, board);
  const url = app.url + share.path;
  const second = await browser.newPage();
  const other = await browser.newPage();
  const saveOp = "dashboards.reader_save";
  const save = async (page: Page, text: string) => {
    await note(page).fill(text);
    const saved = page.waitForResponse(app.url + "/api/op/" + saveOp);
    await page.getByRole("button", { name: "Save note" }).click();
    const response = await saved;
    expect(await response.json()).toMatchObject({ ok: { conflict: false, state: { note: text } } });
    return response.request().postDataJSON();
  };
  const received = async (page: Page, text: string, checked: boolean) => {
    await expect(note(page)).toHaveValue(text);
    await expect(check(page)).toBeChecked({ checked });
  };
  try {
    const member = await joinReader(app, team, first, "member");
    const linked = await joinReader(app, team, second, { linkedTo: member.id });
    const viewer = await joinReader(app, team, other, "viewer");
    await Promise.all(
      [first, second, other].map(async (page) => {
        await page.goto(url);
        await expect(note(page)).toBeVisible();
      }),
    );

    const [edit] = await Promise.all([
      save(first, "Review the side entrance"),
      check(second).check(),
      save(other, "Ask for directions"),
    ]);
    await received(first, "Review the side entrance", true);
    await received(second, "Review the side entrance", true);
    await received(other, "Ask for directions", false);
    // This reader has the same name and share URL, but cannot submit the member's edit.
    expect((await viewer.post(saveOp, edit)).status()).toBe(401);

    await Promise.all([save(second, "Entrance confirmed"), check(first).uncheck(), check(other).check()]);
    await received(first, "Entrance confirmed", false);
    await received(second, "Entrance confirmed", false);
    await received(other, "Ask for directions", true);
    await second.bringToFront();
    await note(second).fill("Unsent directions");
    await app.call("devices.revoke", { id: linked.id });
    const connect = second.getByRole("link", { name: "Connect this browser to Chausar" });
    await expect(connect).toBeVisible();
    await expect(note(second)).toBeHidden();
    await expect(second.locator("#reader-note")).toHaveValue("");
    expect((await linked.post(saveOp, edit)).status()).toBe(401);
    expect((await linked.post("dashboards.reader_state", edit.share)).status()).toBe(401);

    await Promise.all([first, second, other].map((page) => page.reload()));
    await expect(second.getByText("Use the side entrance.", { exact: true })).toBeVisible();
    await expect(connect).toBeVisible();
    await expect(note(second)).toBeHidden();
    await expect(check(second)).toBeHidden();
    await received(first, "Entrance confirmed", false);
    await received(other, "Ask for directions", true);
  } finally {
    await Promise.all([second.close(), other.close()]);
  }
});
