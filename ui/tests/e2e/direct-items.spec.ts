import type { Page } from "@playwright/test";
import type { Conversation, Dashboard, DirectPeople } from "../../src/contracts";
import { expect, test, type Stage } from "./fixtures";
import { caller } from "./seed";

async function pair(app: Stage, ws: string, name: string) {
  const { code } = (await app.call("devices.pair_start", { name, role: "member", workspaces: [ws] })) as {
    code: string;
  };
  const res = await fetch(app.url + "/api/pair", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ code, name }),
  });
  const { ok } = (await res.json()) as { ok: { token: string; device_id: string } };
  return { ...ok, call: caller(app.url, ok.token) };
}
const button = (p: Page, name: string) => p.getByRole("button", { name, exact: true });
async function send(p: Page, recipient: string, note: string) {
  await p.getByRole("menuitem", { name: /Send to teammate/ }).click();
  const dialog = p.getByRole("dialog", { name: "Send to teammate" });
  await expect(dialog.getByRole("button", { name: "Send link" })).toBeDisabled();
  await dialog.getByText(recipient, { exact: true }).click();
  await dialog.getByRole("textbox", { name: /Note for your teammate/ }).fill(note);
  return dialog;
}

test("two teammates can point to one message or dashboard page without copying or publishing it", async ({
  app,
  browser,
}, info) => {
  test.setTimeout(60000);
  const ws = await app.workspace("Northstar Careers");
  const a = await pair(app, ws, "Mina");
  const b = await pair(app, ws, "Hari");
  await pair(app, await app.workspace("Separate work"), "Other clinic");
  const chat = (await app.call(
    "conversations.create",
    { kind: "group", title: "Interview sprint" },
    ws,
  )) as Conversation;
  const original = (await app.call(
    "messages.send",
    { conversation_id: chat.id, text: "Check the April interview dates." },
    ws,
  )) as { message_id: string };
  const board = (await app.call(
    "dashboards.save",
    {
      title: "Weekly review",
      pages: [
        { title: "Overview", widgets: [{ kind: "text", title: "Welcome" }] },
        {
          title: "Interviews",
          widgets: [
            { kind: "text", title: "Confirmed bookings", options: { text: "Schedule calls by Friday." } },
          ],
        },
      ],
    },
    ws,
  )) as Dashboard;
  const pageId = board.pages[1]!.id!;
  const from = await browser.newPage();
  const to = await browser.newPage();
  const inbox = async () => {
    await to.goto(app.url + "/chat/people");
    await to.getByRole("button", { name: /Mina/ }).click();
  };
  try {
    await from.goto(app.url + "/#token=" + a.token);
    await to.goto(app.url + "/#token=" + b.token);
    await from.goto(app.url + "/chat/" + chat.id);
    const article = from.getByRole("article").filter({ hasText: "Check the April interview dates." }).first();
    await expect(article).toBeVisible();
    await article.hover();
    await article.getByRole("button", { name: "More for this message" }).click();
    const selection = await send(from, "Hari", "Which slot works for you?");
    await expect(selection).not.toContainText("Other clinic");
    await expect(selection).toContainText("Check the April interview dates.");
    await from.screenshot({ path: info.outputPath("send-item.png") });
    await selection.getByRole("button", { name: "Send link" }).click();
    await expect(selection).toHaveCount(0);
    await from.goto(app.url + "/dashboards/" + board.id + "?page=" + encodeURIComponent(pageId));
    await from.getByRole("main").getByRole("button", { name: "More", exact: true }).click();
    const another = await send(from, "Hari", "Please double-check the totals.");
    await expect(another).toContainText("Interviews");
    await another.getByRole("button", { name: "Send link" }).click();
    await expect(another).toHaveCount(0);
    await expect(app.call("dashboards.get", { id: board.id }, ws)).resolves.toMatchObject({
      published: false,
    });
    const people = (await a.call("direct.people", {}, ws)) as DirectPeople;
    const peer = people.peers.find((p) => p.name === "Hari")!;
    expect(peer.latest).toBe(2);
    await a.call(
      "direct.send",
      {
        pair: { me: people.me, peer: peer.key },
        client_id: "plain-not-a-pointer",
        text: "https://northstar.test/dashboard",
      },
      ws,
    );
    await inbox();
    const history = to.getByRole("log", { name: "Direct message history" });
    await expect(history).toContainText("Which slot works for you?");
    await expect(history).toContainText("Please double-check the totals.");
    await expect(history).not.toContainText("April interview dates");
    await expect(history).not.toContainText("Confirmed bookings");
    await expect(history.getByRole("link")).toHaveCount(0);
    await to.setViewportSize({ width: 390, height: 844 });
    await to.screenshot({ path: info.outputPath("shared-items-390.png") });
    const draft = to.getByRole("textbox", { name: "Message Mina" });
    await history.getByRole("button", { name: "Reply to this message" }).first().click();
    await draft.fill("I can check Friday.");
    await button(to, "Open shared message").click();
    await expect(to).toHaveURL(app.url + "/chat/" + chat.id + "?message=" + original.message_id);
    await expect(to.locator("#" + original.message_id)).toContainText("Check the April interview dates.");
    await to.goBack();
    await expect(draft).toHaveValue("I can check Friday.");
    await expect(button(to, "Cancel reply")).toBeVisible();
    await button(to, "Open dashboard page").click();
    await expect(to).toHaveURL(app.url + "/dashboards/" + board.id + "?page=" + encodeURIComponent(pageId));
    await expect(to.getByText("Confirmed bookings", { exact: true }).first()).toBeVisible();
    await to.goBack();
    await expect(draft).toHaveValue("I can check Friday.");
    await expect(button(to, "Cancel reply")).toBeVisible();
    expect(await to.evaluate(() => JSON.stringify([localStorage, sessionStorage]))).not.toContain(
      "I can check Friday.",
    );
    await to.reload();
    await to.getByRole("button", { name: /Mina/ }).click();
    await expect(draft).toHaveValue("");
    await expect(button(to, "Cancel reply")).toHaveCount(0);
    await app.call("messages.edit", { id: original.message_id, text: "Changed dates." }, ws);
    await app.call(
      "dashboards.save",
      { id: board.id, version: board.version, title: "Next week", pages: board.pages },
      ws,
    );
    await button(to, "Open shared message").click();
    await expect(history.getByRole("alert")).toHaveCount(1);
    await button(to, "Open dashboard page").click();
    await expect(history.getByRole("alert")).toHaveCount(2);
    await expect(to).toHaveURL(app.url + "/chat/people");
  } finally {
    await from.close();
    await to.close();
  }
});

test("a changed dashboard and a revoked teammate block an owner's open send dialog", async ({
  app,
  page,
}) => {
  const ws = await app.workspace("Coaching team");
  const person = await pair(app, ws, "Anu");
  const d = (await app.call(
    "dashboards.save",
    { title: "Actions", pages: [{ title: "Today", widgets: [{ kind: "text", title: "New leads" }] }] },
    ws,
  )) as Dashboard;
  await app.open(page, "/dashboards/" + d.id, ws);
  const more = page.getByRole("main").getByRole("button", { name: "More", exact: true });
  await more.click();
  const dialog = await send(page, "Anu", "Can you check this?");
  await app.call(
    "dashboards.save",
    { id: d.id, version: d.version, title: "New actions", pages: d.pages },
    ws,
  );
  await dialog.getByRole("button", { name: "Send link" }).click();
  await expect(dialog).toContainText("This shared item changed or is unavailable");
  expect(((await person.call("direct.people", {}, ws)) as DirectPeople).peers[0]!.latest).toBe(0);
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await page.reload();
  await more.click();
  await send(page, "Anu", "Take another look.");
  await app.call("devices.revoke", { id: person.device_id }, ws);
  await expect(dialog.getByRole("button", { name: "Send link" })).toBeDisabled({ timeout: 12000 });
  await expect(dialog.getByRole("textbox")).toHaveValue("Take another look.");
});
